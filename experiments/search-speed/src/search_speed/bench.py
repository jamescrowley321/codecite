"""What one lookup costs with each tool people reach for, timed on a fixed plan (#496).

The pieces `cli.py` strings together: the questions and their class rules, the command line
or server request for each (tool, question) (from experiments/side-by-side's adapters, through
`adapters.py`), page-cache eviction, the two plans, and the prepare, validate and run steps.
Whether an answer is right is `score.py`'s, a pass of its own.
"""

import http.client
import json
import os
import platform
import random
import re
import subprocess
import sys
import time
from dataclasses import dataclass
from datetime import UTC, datetime
from pathlib import Path

from side_by_side import questions as side_questions
from side_by_side import run as side_run
from side_by_side import tools

from search_speed import adapters, labels, mcp, results, webserver

EXPERIMENT = Path(__file__).resolve().parents[2]
REPO_ROOT = EXPERIMENT.parent.parent
QUESTIONS = EXPERIMENT / 'questions.json'
RESULTS = EXPERIMENT / 'results'
DEFAULT_BINARY = REPO_ROOT / 'target' / 'release' / 'codecite'
# Where each source's clone lives: the large repositories' own checkouts, and the history
# benchmark's clones (made by evals/history/run.sh).
CLONE_ROOTS = dict(local=Path.home() / 'repos', history=Path.home() / '.cache/codecite/history')
# Where Go's and cargo's installs put zoekt, besides PATH (as side-by-side).
EXTRA_BIN = side_run.EXTRA_BIN

REPOS = results.REPOS
CLASSES = results.CLASSES
TOOLS = results.TOOLS
STATES = results.STATES
DEF_CLASSES = {'exact-symbol', 'ambiguous-symbol', 'miss'}
SYMBOL_CLASSES = {'exact-symbol', 'ambiguous-symbol'}
NATURAL = 'natural-language'
SERVER_TOOLS = adapters.SERVER_TOOLS
# What `codecite def` prints on stderr, and the MCP error kind, when nothing defines a symbol.
NO_SYMBOL = 'the corpus defines no symbol'
NO_SYMBOL_KIND = 'no_such_symbol'
# A call still running after this many seconds is killed and recorded as failed.
CALL_TIMEOUT = 60


class BenchError(Exception):
    """A step that cannot go on: the message says why."""


@dataclass(frozen=True)
class Plan:
    """A fixed list of (repository, state, timed rounds) steps and the seconds the whole run
    may take. The rounds are chosen from what a round costs on the reference machine, so the
    plan fits its limit with room to spare; a plan that stops fitting gets fewer rounds, not
    a longer limit."""

    name: str
    limit: int
    steps: tuple


ROUNDS = results.ROUNDS
# The 5-minute plan: one small repository, Keycloak and Kubernetes, warm only.
QUICK = Plan('quick', 300, (('codecite', 'warm', 16), ('keycloak', 'warm', 16),
                            ('kubernetes', 'warm', 16)))
# The 30-minute plan: adds Linux, cold, and the server state. A cold call evicts the tree
# first (about 90,000 files on Linux), so cold has fewer rounds.
FULL = Plan('full', 1800, (
    ('codecite', 'warm', 16), ('keycloak', 'warm', 16), ('kubernetes', 'warm', 16),
    ('linux', 'warm', 16),
    ('codecite', 'server', 8), ('keycloak', 'server', 8), ('kubernetes', 'server', 8),
    ('linux', 'server', 8),
    ('codecite', 'cold', 8), ('keycloak', 'cold', 8), ('kubernetes', 'cold', 8),
    ('linux', 'cold', 8)))


class Limit:
    """A run's time limit, counted on a monotonic clock from the moment it is made. Everything
    the run does comes out of it."""

    def __init__(self, seconds, clock=time.monotonic):
        self.seconds, self.clock, self.start = seconds, clock, clock()

    def used(self):
        return self.clock() - self.start

    def left(self, step):
        """The seconds left, to give a process as its timeout. Once none are left the run
        stops here, naming `step`: what it was doing when it passed its limit."""
        seconds = self.seconds - self.used()
        if seconds <= 0:
            raise BenchError(f'passed its {self.seconds} s limit during {step}; no results '
                             'were written')
        return seconds


# Tools.
def default_run_dir():
    """A per-user run directory: $XDG_CACHE_HOME/search-speed, else ~/.cache/search-speed."""
    cache = os.environ.get('XDG_CACHE_HOME')
    base = Path(cache) if cache and Path(cache).is_absolute() else Path.home() / '.cache'
    return base / 'search-speed'


def own_run_dir(path):
    """Create the run directory private to this user, or refuse one another user owns."""
    path = Path(path)
    path.mkdir(mode=0o700, parents=True, exist_ok=True)
    owner = path.stat().st_uid
    if owner != os.getuid():
        raise BenchError(f'{path} belongs to uid {owner}, not to you; pick another run directory')
    return path


def check_binary(binary):
    binary = Path(binary)
    if not os.access(binary, os.X_OK):
        raise BenchError(f'missing {binary}; cargo build --release --locked -p codecite')
    return binary


# Every program the five tools and the two servers run.
PROGRAMS = ('codecite', 'rg', 'git', 'zoekt', 'zoekt-index', 'zoekt-webserver')


def resolve_tools(binary, extra=EXTRA_BIN):
    """{program: absolute path} for every program the benchmark runs, `binary` as codecite.
    The plan is fixed, so a program that isn't installed stops the run."""
    programs = tools.resolve_programs(overrides={'codecite': str(check_binary(binary).resolve())},
                                      extra=extra)
    found = tools.find_program('zoekt-webserver', extra)
    if found:
        programs['zoekt-webserver'] = found
    missing = [name for name in PROGRAMS if name not in programs]
    if missing:
        raise BenchError(f"{', '.join(missing)} not installed (looked in this environment, "
                         f'{extra} and on PATH); see the README\'s Rerun')
    return {name: programs[name] for name in PROGRAMS}


def context(run, repo, programs):
    """Where one repository's calls run, as the adapters take it."""
    return tools.Context(tree=tree_dir(run, repo), corpus=repo, run=Path(run),
                         programs=programs)


def argv(tool, question, ctx):
    """The command line for one call, or None when the tool does not take this question:
    `codecite def` takes only symbol and miss questions."""
    if tool == 'codecite-def' and question['class'] not in DEF_CLASSES:
        return None
    return adapters.ADAPTERS[tool].argv(adapters.query_for(question), ctx)


def server_request(tool, question, ctx):
    """The (server, request name, arguments) for a server call, or None when the tool has no
    server or does not take this question. The arguments mirror `argv`'s command line."""
    if tool not in SERVER_TOOLS or argv(tool, question, ctx) is None:
        return None
    server, name = SERVER_TOOLS[tool]
    return server, name, adapters.server_arguments(tool, adapters.query_for(question), ctx)


def call_error(tool, cls, exit_code, stderr):
    """None when a CLI call answered (a match, or a clean miss); else what went wrong.

    The adapter says which exits are clean (rg and git grep exit 1 on no match). `codecite
    def` exits 1 for every error, so exit 1 is a miss only when it says no symbol is defined
    and the question is a miss: on a symbol question the index has lost a definition."""
    if tool == 'codecite-def' and exit_code == 1 and NO_SYMBOL in stderr:
        if cls == 'miss':
            return None
        return f'codecite def found no definition for a {cls} question: {stderr}'
    if adapters.ADAPTERS[tool].clean(exit_code, stderr):
        return None
    return f'exit {exit_code}: {stderr}'


def server_error(tool, cls, response):
    """None when a server call answered; else what went wrong. The definition tool's
    no-symbol error is a clean miss, on a miss question only, as `call_error`."""
    if not isinstance(response, dict):
        return f'reply is not a JSON object: {response!r:.100}'
    if tool == 'zoekt':
        if 'Error' in response or response.get('status', 200) != 200:
            return f"zoekt-webserver error: {response.get('Error', response.get('status'))}"
        if not isinstance(response.get('Result'), dict):
            return f'reply has no Result object: {response!r:.100}'
        return None
    if 'error' in response:
        return f"JSON-RPC error: {response['error']}"
    result = response.get('result')
    if not isinstance(result, dict):
        return f'reply has no result object: {response!r:.100}'
    if not result.get('isError'):
        return None
    error = (result.get('structuredContent') or {}).get('error', {})
    if tool == 'codecite-def' and error.get('kind') == NO_SYMBOL_KIND and cls == 'miss':
        return None
    text = ' '.join(c.get('text', '') for c in result.get('content', []))
    return f'tool error: {error or text}'


# Questions.
def load_questions(path=QUESTIONS):
    return json.loads(Path(path).read_text())


def validate_question(cls, counts, frozen=False):
    """The class rule on a question's counts, or None when it holds. `lines`/`files` come from
    `git grep -w -F` at the pin; `defs`/`def_files` from `codecite def`, absent for the frozen
    large-repository labels (already source-verified in experiments/fts-tuning/queries.json).
    A frozen rare term keeps the stratum it was drawn from there, 1-200 matches, so `frozen`
    widens the rare-term rule from 1-20 lines to 1-200."""
    lines = counts['lines']
    if cls == 'exact-symbol':
        if 'defs' in counts and counts['defs'] < 1:
            return 'no definition'
        return None if lines >= 1 else 'no matching line'
    if cls == 'ambiguous-symbol':
        if 'def_files' in counts and counts['def_files'] < 2:
            return f"defined in {counts['def_files']} file(s), not 2 or more"
        return None if lines >= 1 else 'no matching line'
    if cls == 'rare-term':
        top = 200 if frozen else 20
        return None if 1 <= lines <= top else f'{lines} lines, not 1-{top}'
    if cls == 'broad-term':
        return None if lines >= 200 else f'{lines} lines, fewer than 200'
    if cls == 'miss':
        return None if lines == 0 else f'{lines} lines, not 0'
    return f'unknown class {cls}'


def natural_questions(entry, repo, load=side_questions.load):
    """The repository's natural-language questions: the ids questions.json names, from the
    labelled set side-by-side loads (evals/describe or retrieval-generalization's plain-English
    cases), each with that set's answers and its committed keywords (side-by-side's
    keywords.json). No label is written here."""
    chosen = entry.get(NATURAL)
    if not chosen:
        return []
    try:
        found = {q.id: q for q in load(sets=[chosen['set']], repos_=[repo])}
    except KeyError as error:  # a question with no committed keywords
        raise BenchError(f'{repo}: {error.args[0] if error.args else error}') from error
    missing = [i for i in chosen['ids'] if i not in found]
    if missing:
        raise BenchError(f"{repo}: no {chosen['set']} question {', '.join(missing)}")
    return [dict(id=i, text=found[i].text, keywords=list(found[i].keywords),
                 answers=list(found[i].answers), rule='answer', **{'class': NATURAL})
            for i in chosen['ids']]


def repo_questions(data, repo, table=None, load=side_questions.load):
    """Every question of one repository with its label: the one-token ones from labels.json,
    the natural-language ones from their own set."""
    table = labels.read() if table is None else table
    out = []
    for q in data['repos'][repo]['questions']:
        label = table.get(q['id'])
        if label is None:
            raise BenchError(f"{q['id']} has no label; run `search-speed label`")
        out.append(dict(q, rule=label['rule'], answers=label.get('answers'),
                        answer_files=label.get('files')))
    return out + natural_questions(data['repos'][repo], repo, load)


# Run directory layout, shared by prepare, validate, run and score.
def tree_dir(run, repo):
    return Path(run) / 'trees' / repo


def data_dir(run):
    return Path(run) / 'data'


def db_path(run, repo):
    return data_dir(run) / 'codecite' / f'{repo}.db'


def codecite_env(run):
    run = Path(run)
    if not run.is_absolute():
        # The directories crate ignores a relative XDG_DATA_HOME and would read the user's own
        # corpora instead of the run's.
        raise BenchError(f'run directory {run} must be absolute')
    return dict(os.environ, XDG_DATA_HOME=str(data_dir(run)))


def git(*args, cwd, timeout=None):
    return subprocess.run(['git', *args], cwd=cwd, check=True, capture_output=True,
                          text=True, timeout=timeout).stdout.strip()


def clone_for(repo, entry, roots=CLONE_ROOTS):
    return Path(roots[entry['source']]) / repo


def make_tree(clone, run, repo, commit):
    """A private work tree detached at `commit`, shared with `clone`'s objects, so the tools'
    indexes and the cold runs' evictions never touch a primary checkout. Reused if present."""
    tree = tree_dir(run, repo)
    if tree.exists():
        head = subprocess.run(['git', 'rev-parse', '--verify', '-q', 'HEAD'], cwd=tree,
                              capture_output=True, text=True).stdout.strip()
        if not head or tree.resolve() != Path(git('rev-parse', '--show-toplevel', cwd=tree)):
            raise BenchError(f'{tree} is not a finished work tree; remove it and rerun')
        if head != commit:
            raise BenchError(f'{tree} is at {head}, not {commit}; remove it and rerun')
        return tree
    if not Path(clone).is_dir():
        raise BenchError(f'{clone} is missing; clone it first')
    probe = subprocess.run(['git', 'cat-file', '-e', f'{commit}^{{commit}}'], cwd=clone,
                           capture_output=True)
    if probe.returncode != 0:
        raise BenchError(f'{clone} lacks commit {commit}; fetch it first')
    tree.parent.mkdir(parents=True, exist_ok=True)
    git('clone', '-q', '--shared', '--no-checkout', str(clone), str(tree), cwd=tree.parent)
    git('checkout', '-q', '--detach', commit, cwd=tree)
    return tree


def log(message):
    print(message, flush=True)


def prepare(run, data, repos, out=RESULTS, programs=None, index=True, roots=CLONE_ROOTS,
            tool_names=None, index_timeout=None, index_memory=None):
    """The index benchmark. Work trees for `repos`; with `index`, each tool's index too, built
    from scratch by side-by-side's `index_repo`, which records each one's wall and CPU time,
    peak RSS and size on disk in `out`/index.json. An index that fails stops it. One that
    takes longer than `index_timeout` seconds, or more than `index_memory` bytes, is killed
    and counts as failed. Left unset, side-by-side's own limits apply."""
    limits = {k: v for k, v in dict(timeout=index_timeout, memory=index_memory).items() if v}
    for repo in repos:
        entry = data['repos'][repo]
        tree = make_tree(clone_for(repo, entry, roots), run, repo, entry['commit'])
        if not index:
            continue
        status = side_run.index_repo(context(run, repo, programs), list(tool_names or TOOLS),
                                     out, **limits)
        for tool, why in status.items():
            if why:
                raise BenchError(f'{repo}: {tool}: {why}')
        if git('status', '--porcelain', cwd=tree):
            raise BenchError(f'{tree} is dirty after indexing')


# `run` and `score` never index: they stop at an index that is missing or unreadable.
PROBE = dict(text='schema', **{'class': 'rare-term'})
PROBE_TIMEOUT = 60


def check_ready(run, data, repo, programs, timeout=PROBE_TIMEOUT):
    """Stop unless `repo` is ready to measure: its work tree at the pin, and each index there
    and answering one cheap search with the programs under test. The message names the
    `prepare` command to run. Nothing is built here."""
    tree = tree_dir(run, repo)
    fix = f'uv run search-speed prepare --repo {repo}'
    if not tree.is_dir():
        raise BenchError(f'{repo}: no work tree at {tree}; run `{fix}`')
    commit = data['repos'][repo]['commit']
    head = subprocess.run(['git', 'rev-parse', '--verify', '-q', 'HEAD'], cwd=tree,
                          capture_output=True, text=True).stdout.strip()
    if head != commit:
        raise BenchError(f'{repo}: {tree} is at {head or "no commit"}, not {commit}; remove '
                         f'it and run `{fix}`')
    ctx = context(run, repo, programs)
    for tool in adapters.INDEXED:
        adapter = adapters.ADAPTERS[tool]
        fix_tool = f'run `{fix} --tool {tool}`'
        if not any(Path(p).exists() for p in adapter.index_paths(ctx)):
            raise BenchError(f'{repo}: {tool} has no index; {fix_tool}')
        try:
            got = subprocess.run(argv(tool, PROBE, ctx), cwd=tree, env=adapter.env(ctx),
                                 capture_output=True, text=True, timeout=timeout)
        except subprocess.TimeoutExpired as error:
            raise BenchError(f'{repo}: {tool} did not answer a probe of its index in '
                             f'{timeout:g} s; {fix_tool}') from error
        if not adapter.clean(got.returncode, got.stderr):
            lines = [line for line in got.stderr.splitlines() if line.strip()]
            why = (lines or [f'exit {got.returncode}'])[-1][:300]
            raise BenchError(f'{repo}: {tool} cannot read its index ({why}); {fix_tool}')


def grep_counts(tree, text, git_path='git'):
    """Matching lines and files for `git grep -w -F` in the work tree."""
    result = subprocess.run([git_path, 'grep', '-c', '-w', '-F', '--', text], cwd=tree,
                            capture_output=True, text=True)
    if result.returncode not in (0, 1):
        raise BenchError(f'git grep failed in {tree}: {result.stderr.strip()}')
    per_file = [int(line.rsplit(':', 1)[1]) for line in result.stdout.splitlines()]
    return {'lines': sum(per_file), 'files': len(per_file)}


def def_counts(run, binary, repo, text):
    """Definitions and the files they sit in, from `codecite def --json`."""
    result = subprocess.run([str(binary), 'def', repo, text, '--json'], env=codecite_env(run),
                            capture_output=True, text=True)
    if result.returncode == 1 and NO_SYMBOL in result.stderr:
        return {'defs': 0, 'def_files': 0}
    if result.returncode != 0:
        raise BenchError(f'codecite def failed for {repo} {text}: {result.stderr.strip()}')
    defs = json.loads(result.stdout)['results']
    files = {re.sub(r'#.*$', '', d['citation']) for d in defs}
    return {'defs': len(defs), 'def_files': len(files)}


def check_labels(run, data, repos, table, load=side_questions.load):
    """Where the labels and the prepared trees disagree, as lines: labels.json derived again
    from each tree, each label's own rule, and every natural-language answer a file there."""
    failures = []
    derived = labels.derive_all(data, repos, {r: tree_dir(run, r) for r in repos})
    failures += labels.differences(table, derived)
    for qid, label in derived.items():
        why = labels.check(label, label)
        if why:
            failures.append(f'{qid} ({label["class"]}, {label["text"]}): {why}')
    for repo in repos:
        for q in natural_questions(data['repos'][repo], repo, load):
            for path in q['answers']:
                if not (tree_dir(run, repo) / path).is_file():
                    failures.append(f"{q['id']}: answer {path} is not a file at the pin")
    return failures


def validate(run, data, repos, binary, out=RESULTS, table=None, load=side_questions.load):
    """Check every question against its class rule and its label in the prepared trees, and
    write the counts to `out`/questions-check.json. Returns the failures."""
    checks, failures = [], []
    for repo in repos:
        entry = data['repos'][repo]
        tree = tree_dir(run, repo)
        if not tree.is_dir():
            raise BenchError(f'{tree} is missing; run prepare first')
        needs_def = entry['source'] == 'history' and any(
            q['class'] in SYMBOL_CLASSES for q in entry['questions'])
        if needs_def and not db_path(run, repo).is_file():
            raise BenchError(f'no codecite index for {repo}: validate reads `codecite def`; run '
                             'prepare')
        for q in entry['questions']:
            counts = grep_counts(tree, q['text'])
            if entry['source'] == 'history' and q['class'] in SYMBOL_CLASSES:
                counts.update(def_counts(run, binary, repo, q['text']))
            error = validate_question(q['class'], counts, frozen=entry['source'] == 'local')
            checks.append(dict(repo=repo, id=q['id'], text=q['text'], error=error,
                               **{'class': q['class']}, **counts))
            if error:
                failures.append(f"{repo} {q['id']} ({q['class']}, {q['text']}): {error}")
    failures += check_labels(run, data, repos, labels.read() if table is None else table, load)
    Path(out).mkdir(parents=True, exist_ok=True)
    (Path(out) / 'questions-check.json').write_text(json.dumps(checks, indent=2) + '\n')
    return failures


# Measuring.
def probe_context():
    """A context with every program present, to ask which (question, tool) calls exist."""
    return tools.Context(tree=Path('/t'), corpus='c', run=Path('/r'),
                         programs={n: n for n in PROGRAMS})


def pins(data, repos):
    """Each repository's pinned commit, as a list: a JSON key that is a repository's name
    beside a 40-hex value reads as a credential to a secret scanner."""
    return [dict(repo=repo, commit=data['repos'][repo]['commit']) for repo in repos]


def tool_order(seed):
    """The tools in the order drawn from `seed`: the labels `sequences` is built on."""
    order = list(TOOLS)
    random.Random(seed).shuffle(order)
    return order


def sequences(order):
    """A Williams design over `order`: sequences in which each item takes each position
    equally often and directly follows each other item equally often, so what a call leaves
    behind (cache, CPU frequency, a load swing) lands on every item alike. An even number of
    items needs as many sequences as items; an odd number needs each one's mirror too."""
    n = len(order)
    base, low, high = [0], 1, n - 1
    while len(base) < n:
        base.append(low)
        low += 1
        if len(base) < n:
            base.append(high)
            high -= 1
    rows = [[order[(at + shift) % n] for at in base] for shift in range(n)]
    return rows + [row[::-1] for row in rows] if n % 2 else rows


def program_of(tool):
    """The program a tool runs: `codecite search` and `codecite def` are both codecite."""
    return adapters.ADAPTERS[tool].program


def round_calls(questions, order, rnd, state):
    """Every (question, tool) call of one round, in the order it is made: each question in
    turn, through every tool that takes it, back to back.

    The order is balanced over programs, not commands, because the questions differ in which
    commands take them and no number of rounds this short balances four tools and five at
    once. The programs a question's tools run (codecite, rg, git and zoekt, or codecite and
    zoekt as servers) are put in one sequence of their Williams design (`sequences`), the
    next one for every round and every question. codecite's commands run back to back in
    codecite's place, `search` and `def` taking turns to go first, the turn changing each
    time the design has gone round. So over any `ROUNDS` rounds in a row, on every question:
    each program runs in each position equally often, each program directly follows each
    other program equally often, and each codecite command goes first equally often."""
    probe = probe_context()
    build = server_request if state == 'server' else argv
    calls = []
    for i, q in enumerate(questions):
        places = {}
        for tool in order:
            if build(tool, q, probe) is not None:
                places.setdefault(program_of(tool), []).append(tool)
        if not places:
            continue
        design = sequences(list(places))
        turn = rnd + i
        flip = (turn // len(design)) % 2
        for program in design[turn % len(design)]:
            calls += [(q, tool) for tool in places[program][::-1 if flip else 1]]
    return calls


def tree_files(tree):
    """Every regular file in the work tree, .git/ included; symlinks skipped."""
    for root, _dirs, files in os.walk(tree):
        for name in sorted(files):
            path = Path(root) / name
            if not path.is_symlink() and path.is_file():
                yield path


def db_files(db):
    """The corpus database and whichever of its -wal and -shm exist now. Listed per call: the
    first codecite call may create them after a round starts."""
    db = Path(db)
    return [p for p in (db, db.with_name(db.name + '-wal'), db.with_name(db.name + '-shm'))
            if p.is_file()]


def index_files(tool, ctx):
    """Every file of the index a tool reads (its own, or the one it shares), listed per call:
    a tool may add files (a WAL) after a round starts."""
    names = dict.fromkeys([tool, adapters.SHARED_INDEX.get(tool, tool)])
    found = []
    for name in names:
        for path in map(Path, adapters.ADAPTERS[name].index_paths(ctx)):
            if path.is_dir():
                found += list(tree_files(path))
            elif path.is_file():
                found.append(path)
    return found


def binary(tool, ctx):
    """The executable a cold start of `tool` loads: each of the five tools is one binary."""
    return Path(ctx.program(adapters.ADAPTERS[tool].program)).resolve()


def evict_files(paths):
    """Drop each file's pages from the page cache; returns how many files it reached."""
    reached = 0
    for path in paths:
        try:
            fd = os.open(path, os.O_RDONLY)
        except FileNotFoundError:
            continue
        try:
            os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
            reached += 1
        finally:
            os.close(fd)
    return reached


def run_call(cmd, cwd, env, evict, timeout=None):
    """One timed call: wall milliseconds around the whole process, start included, and its CPU
    time and peak RSS from wait4 (side-by-side's `measured`). `evict`, if given, runs first
    and is not timed. A call still running after `timeout` seconds is killed, with
    `timed_out` set."""
    if evict is not None:
        evict()
    got = side_run.measured(cmd, cwd, env, timeout)
    return dict(ms=got.ms, cpu_ms=got.cpu_ms, rss_kb=got.rss_kb, bytes=len(got.stdout),
                exit=got.returncode, timed_out=got.timed_out,
                stderr=got.stderr.decode(errors='replace').strip(),
                stdout=got.stdout.decode(errors='replace'))


def versions(programs):
    """The version of codecite and of each tool it is set against (side-by-side's `versions`),
    zoekt's from its Go module."""
    return side_run.versions(programs, only=('codecite', 'rg', 'git', 'zoekt'))


def machine():
    """What the numbers were measured on: CPU, hardware threads, memory and OS."""
    cpu = platform.processor() or platform.machine()
    memory_gb = None
    # Each file on its own, so a missing one doesn't skip the other; what stays None is left
    # out of the published sentence.
    try:
        for line in Path('/proc/cpuinfo').read_text().splitlines():
            if line.startswith('model name'):
                cpu = line.split(':', 1)[1].strip()
                break
    except OSError:
        pass
    try:
        for line in Path('/proc/meminfo').read_text().splitlines():
            if line.startswith('MemTotal:'):
                memory_gb = round(int(line.split()[1]) / 1024 / 1024)
                break
    except OSError:
        pass
    return dict(cpu=cpu, threads=os.cpu_count(), memory_gb=memory_gb,
                os=f'{platform.system()} {platform.release()}')


def peak_rss_kb(pid):
    """A live process's peak resident memory (VmHWM) in kB, or None once it is gone."""
    try:
        for line in Path(f'/proc/{pid}/status').read_text().splitlines():
            if line.startswith('VmHWM:'):
                return int(line.split()[1])
    except OSError:
        return None
    return None


def resolve_answers(questions, tree):
    """{question id: answer files}. A broad term's files (thousands on Linux) are listed now,
    from the tree, and must number what labels.json counted."""
    out = {}
    for q in questions:
        if q['rule'] == 'mentions' and q.get('answers') is None:
            files = labels.mention_files(tree, None, q['text'], worktree=True)
            if len(files) != q['answer_files']:
                raise BenchError(f"{q['id']}: {len(files)} files hold {q['text']!r}, labels.json "
                                 f"counts {q['answer_files']}; run validate")
            out[q['id']] = set(files)
        else:
            out[q['id']] = set(q.get('answers') or [])
    return out


# What a server call can fail with: the server's own error, the wire, or a reply that isn't
# JSON. And what reading a reply of an unexpected shape can fail with.
SERVER_FAILURES = (mcp.McpError, OSError, http.client.HTTPException, ValueError)
SHAPE_FAILURES = (KeyError, TypeError, AttributeError)
# A server's allowance to start, apart from any call's: a slow start is not a slow search.
START_TIMEOUT = 120


def start_server(server, ctx, run, repo, timeout=CALL_TIMEOUT, start_timeout=START_TIMEOUT):
    """A server for `repo`, ready to answer. A call it hasn't answered after `timeout`
    seconds raises."""
    env = adapters.server_env(server, ctx)
    stderr = Path(run) / 'logs' / f'{repo}-{server}-server.log'
    if server == 'zoekt':
        return webserver.Session(lambda port: adapters.server_argv('zoekt', ctx, port),
                                 cwd=ctx.tree, env=env, stderr=stderr, timeout=timeout,
                                 start_timeout=start_timeout)
    return mcp.Session(adapters.server_argv(server, ctx), cwd=ctx.tree, env=env, stderr=stderr,
                       timeout=timeout, start_timeout=start_timeout)


def process_call(tool, q, ctx, evict, timeout):
    """One warm or cold call's measurements, with `error` saying what went wrong, if anything:
    a failed call is recorded as a failure and has no time to report. `evict`, if given, runs
    first; `timeout` may be a function, asked for the seconds only once the eviction is done,
    so a slow eviction comes out of the run's limit and not on top of it."""
    adapter = adapters.ADAPTERS[tool]
    if evict is not None:
        evict()
    if callable(timeout):
        timeout = timeout()
    try:
        got = run_call(argv(tool, q, ctx), ctx.tree, adapter.env(ctx), None, timeout)
    except OSError as failure:  # the tool could not be started at all
        return dict(ms=None, cpu_ms=None, rss_kb=None, bytes=None, exit=None,
                    error=f'could not run: {failure}'[:300])
    got.pop('stdout')
    stderr = got.pop('stderr')
    if got.pop('timed_out'):
        error = f'timed out after {timeout:g} s'
    else:
        error = call_error(tool, q['class'], got['exit'], stderr)
    return dict(got, error=error and error[:300])


def server_call(session, tool, q, ctx, timeout):
    """One server call's measurements: the wall ms of the round trip and the reply's bytes. A
    reply that is an error, or has a shape nobody expects, is recorded as a failure. A call
    that raises (no reply in time, a dropped connection) raises here too: a late reply would
    land in the next call's time, so the caller restarts the server."""
    _server, name, arguments = server_request(tool, q, ctx)
    response, size, ms = session.call_tool(name, arguments, timeout=timeout)
    try:
        error = server_error(tool, q['class'], response)
    except SHAPE_FAILURES as failure:
        error = f'reply has an unexpected shape: {failure!r}'
    return dict(ms=round(ms, 3), bytes=size, error=error and error[:300])


def measure_step(repo, state, rounds, questions, ctx, run, order, emit, limit,
                 call_timeout=CALL_TIMEOUT):
    """One (repository, state) step: `rounds` timed rounds of `round_calls`; `emit` takes each
    row. Warm and server start with an untimed round 0, which loads the page cache or the
    server; cold has none, since every cold call evicts what it reads first. Returns each
    server's peak RSS in kB.

    Each call gets the time `limit` has left as its timeout when that is less than
    `call_timeout`, and the run stops, naming this step, once none is left: a call cut off
    there is the run's end, not a failed call. A server call that raises is a failed call
    too: its server is restarted, and only a server that won't start stops the run."""
    tree = Path(ctx.tree)
    sessions = {}
    # The tree's own files once; each tool's index per call.
    files = list(tree_files(tree)) if state == 'cold' else []

    def allowed(where):
        return min(call_timeout, limit.left(where))

    peaks = {}

    def start(server):
        where = f"{repo} {state}, starting {server}'s server"
        seconds = min(START_TIMEOUT, limit.left(where))
        try:
            sessions[server] = start_server(server, ctx, run, repo, call_timeout, seconds)
        except SERVER_FAILURES as failure:
            limit.left(where)
            raise BenchError(f'{where}: {failure}') from failure

    def stop(server):
        """Close a server, keeping its peak memory: a restarted server's is the larger."""
        session = sessions.pop(server)
        kb = peak_rss_kb(session.proc.pid)
        if kb is not None:
            peaks[server] = max(kb, peaks.get(server, 0))
        session.close()

    def restart(server):
        """A new server in a failed one's place, with one untimed search before anything is
        timed: the first request opens the corpus or loads the shards, as round 0 did for the
        server it replaces. A new server that can't answer that stops the run."""
        stop(server)
        start(server)
        where = f"{repo} {state}, warming {server}'s restarted server"
        tool = next(tool for tool, (owner, _name) in SERVER_TOOLS.items() if owner == server
                    and server_request(tool, PROBE, ctx) is not None)
        try:
            error = server_call(sessions[server], tool, PROBE, ctx, allowed(where))['error']
        except SERVER_FAILURES as failure:
            limit.left(where)
            raise BenchError(f'{where}: {failure!r}') from failure
        if error:
            raise BenchError(f'{where}: {error}')

    try:
        if state == 'server':
            for server in adapters.SERVERS:
                start(server)
        if state == 'cold':
            # posix_fadvise can't drop a page not yet written back, and the warm and server
            # steps before this one may have left some. Write everything back first.
            os.sync()
        for rnd in range(1 if state == 'cold' else 0, rounds + 1):
            log(f'{repo}: {state} round {rnd}/{rounds}')
            where = f'{repo} {state}, round {rnd} of {rounds}'
            for q, tool in round_calls(questions, order, rnd, state):
                row = dict(repo=repo, id=q['id'], tool=tool, state=state, round=rnd,
                           **{'class': q['class']})
                if state == 'server':
                    server = SERVER_TOOLS[tool][0]
                    try:
                        row.update(server_call(sessions[server], tool, q, ctx, allowed(where)))
                    except SERVER_FAILURES as failure:
                        limit.left(where)
                        error = f'the {server} server failed and was restarted: {failure!r}'
                        row.update(ms=None, bytes=None, error=error[:300])
                        restart(server)
                else:
                    evict = None
                    if state == 'cold':
                        evict = lambda tool=tool: evict_files(  # noqa: E731
                            files + index_files(tool, ctx) + [binary(tool, ctx)])
                    row.update(process_call(tool, q, ctx, evict,
                                            lambda where=where: allowed(where)))
                limit.left(where)
                emit(row)
        for server in list(sessions):
            stop(server)
        return peaks
    finally:
        for session in sessions.values():
            session.close()


def run_plan(run, data, plan, programs, limit, out=RESULTS, seed=None,
             call_timeout=CALL_TIMEOUT, load=side_questions.load):
    """Run `plan`, every step in turn, and write `out`/<plan name>/ whole: calls.jsonl,
    metadata.json and summary.md. Returns the summary's path.

    Nothing is built: a repository whose work tree or index is missing or unreadable stops
    the run before anything is timed (`check_ready`). The run does not wait for a quiet
    machine; the load is recorded, at the start, at the end and around every step. A run
    that passes `limit` (a `Limit`, made when the command started) stops there, naming the
    step, and writes nothing."""
    seed = random.SystemRandom().randrange(2 ** 32) if seed is None else seed
    order = tool_order(seed)
    load_start = os.getloadavg()
    repos = list(dict.fromkeys(repo for repo, _state, _rounds in plan.steps))
    for repo in repos:
        where = f"checking {repo}'s work tree and indexes"
        check_ready(run, data, repo, programs, min(PROBE_TIMEOUT, limit.left(where)))
        limit.left(where)
    table = labels.read()
    questions = {repo: repo_questions(data, repo, table, load) for repo in repos}
    seen = versions(programs)
    rows, steps, servers = [], [], {}
    for repo, state, rounds in plan.steps:
        limit.left(f'{repo} {state}')
        began, before = limit.used(), os.getloadavg()
        memory = measure_step(repo, state, rounds, questions[repo], context(run, repo, programs),
                              run, order, rows.append, limit, call_timeout)
        steps.append(dict(repo=repo, state=state, rounds=rounds,
                          seconds=round(limit.used() - began, 1), load_before=before,
                          load_after=os.getloadavg()))
        if memory:
            servers[repo] = memory
    limit.left('the last step')
    meta = dict(plan=plan.name, limit_seconds=plan.limit, seconds=round(limit.used(), 1),
                measured_at=datetime.now(UTC).isoformat(timespec='seconds'), seed=seed,
                order=order, steps=steps, load_start=load_start, load_end=os.getloadavg(),
                pins=pins(data, repos),
                versions=seen, machine=machine(), server_peak_rss_kb=servers)
    return results.write_run(Path(out) / plan.name, rows, meta)


def eprint(message):
    print(message, file=sys.stderr, flush=True)
