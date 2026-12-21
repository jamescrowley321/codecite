"""What one lookup costs an agent with each tool it might reach for, and whether it is right
(#335, #427).

The pieces `cli.py` strings together: the questions and their class rules, the command line
or server request for each (tool, question) (from experiments/side-by-side's adapters, through
`adapters.py`), how a call's outcome is classified and scored, page-cache eviction, and the
prepare, validate and measure steps.
"""

import http.client
import json
import os
import platform
import random
import re
import shutil
import subprocess
import sys
import sysconfig
import time
from datetime import UTC, datetime
from pathlib import Path

from side_by_side import questions as side_questions
from side_by_side import run as side_run
from side_by_side import tools

from search_speed import adapters, labels, mcp, quiet, results, webserver

EXPERIMENT = Path(__file__).resolve().parents[2]
REPO_ROOT = EXPERIMENT.parent.parent
QUESTIONS = EXPERIMENT / 'questions.json'
RESULTS = EXPERIMENT / 'results'
DEFAULT_BINARY = REPO_ROOT / 'target' / 'release' / 'codecite'
# Where each source's clone lives: the large repositories' own checkouts, and the history
# benchmark's clones (made by evals/history/run.sh).
CLONE_ROOTS = dict(local=Path.home() / 'repos', history=Path.home() / '.cache/codecite/history')
# Where Go's and cargo's installs put zoekt, Probe and the rest, besides PATH (as side-by-side).
EXTRA_BIN = side_run.EXTRA_BIN

REPOS = results.REPOS
CLASSES = results.CLASSES
TOOLS = results.TOOLS
STATES = results.STATES
DEF_CLASSES = {'exact-symbol', 'ambiguous-symbol', 'miss'}
SYMBOL_CLASSES = {'exact-symbol', 'ambiguous-symbol'}
NATURAL = 'natural-language'
# The tools a long-lived server answers, as (server, request name): codecite's and CodeGraph's
# MCP servers, and zoekt-webserver's JSON API. The others have no server, so no hot state.
HOT_TOOLS = adapters.HOT_TOOLS
# What `codecite def` prints on stderr, and the MCP error kind, when nothing defines a symbol.
NO_SYMBOL = 'the corpus defines no symbol'
NO_SYMBOL_KIND = 'no_such_symbol'


class BenchError(Exception):
    """A step that cannot go on: the message says why."""


# Seconds of a run's time limit kept back from the measuring steps, for writing the last
# repository's results and the summary.
TAIL_SECONDS = 15
# The share of the time left that index rebuilds may take before measuring starts.
REBUILD_SHARE = 0.5
# The part of the rebuild time kept for codecite's own rebuilds while any is needed: the other
# tools' builds stop being started, or are killed, before they reach it.
CODECITE_RESERVE = 0.5
# How many equal splits of a step's time one non-strict tool may take before it stops for the
# step: the fast tools use far less than an equal split, so a slow one may use twice its own.
TOOL_SHARE = 2


class Limit:
    """A run's time limit, counted on a monotonic clock from the moment it is made. Everything
    the run does comes out of it: the quiet check, index rebuilds, validate and measure."""

    def __init__(self, seconds, clock=time.monotonic):
        self.seconds, self.clock, self.start = seconds, clock, clock()

    def used(self):
        return self.clock() - self.start

    def left(self):
        return max(0.0, self.seconds - self.used())

    def for_steps(self):
        """What the measuring steps may still use: the time left, less the tail."""
        return max(0.0, self.left() - TAIL_SECONDS)


def time_left(limit, step):
    """A left() for one step of a run held to `limit`: the seconds remaining, to pass a
    process as its timeout, raising once none remain so the run stops there, named. None
    with no limit."""
    if limit is None:
        return None

    def left():
        seconds = limit.left()
        if seconds <= 0:
            raise spent(limit, step)
        return seconds
    return left


def spent(limit, step):
    return BenchError(f'the {limit.seconds} s time limit was spent during {step}; nothing '
                      'more was measured')


def tool_share(seconds, tool_count, budget=None):
    """The seconds one non-strict tool's calls may take in a step before it stops there:
    TOOL_SHARE equal splits of the step's `seconds` among its `tool_count` tools, never above
    `budget`; `budget` alone when the step has no share (no time limit), None when neither."""
    if seconds is None or not tool_count:
        return budget
    share = TOOL_SHARE * seconds / tool_count
    return min(share, budget) if budget else share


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


def find_tool(name, scripts=None):
    """An executable by name: this environment's scripts directory first (where the ripgrep
    wheel puts rg), then PATH. Python resolves it, so no shell function or alias can stand in."""
    scripts = scripts or sysconfig.get_path('scripts')
    for path in (shutil.which(name, path=scripts), shutil.which(name)):
        if path:
            return str(Path(path).resolve())
    raise BenchError(f'{name} is not installed (looked in {scripts} and on PATH)')


def check_binary(binary):
    binary = Path(binary)
    if not os.access(binary, os.X_OK):
        raise BenchError(f'missing {binary}; cargo build --release --locked -p codecite')
    return binary


# Every program a tool or server runs that side-by-side's adapters don't list.
SERVER_PROGRAMS = ('zoekt-webserver',)
# Programs the run cannot go without: codecite and the greps it is set against.
REQUIRED = ('codecite', 'rg', 'git')


def resolve_tools(binary, extra=EXTRA_BIN):
    """{program: absolute path} for every installed program the benchmark runs, `binary` as
    codecite. A missing codecite, rg or git stops the run; any other tool that isn't installed
    is left out and its calls skipped."""
    programs = tools.resolve_programs(overrides={'codecite': str(check_binary(binary).resolve())},
                                      extra=extra)
    for name in SERVER_PROGRAMS:
        found = tools.find_program(name, extra)
        if found:
            programs[name] = found
    for name in REQUIRED:
        if name not in programs:
            raise BenchError(f'{name} is not installed (looked in this environment, {extra} '
                             'and on PATH)')
    return programs


def context(run, repo, programs):
    """Where one repository's calls run, as the adapters take it."""
    return tools.Context(tree=tree_dir(run, repo), corpus=repo, run=Path(run),
                         programs=programs)


def installed(tool, programs):
    return adapters.ADAPTERS[tool].program in programs


def argv(tool, question, ctx):
    """The command line for one call, or None when the tool does not take this question:
    `codecite def` takes only symbol and miss questions, as it always has here."""
    if tool == 'codecite-def' and question['class'] not in DEF_CLASSES:
        return None
    return adapters.ADAPTERS[tool].argv(adapters.query_for(question), ctx)


def hot_request(tool, question, ctx):
    """The (server, request name, arguments) for a hot call, or None when the tool has no
    server or does not take this question. The arguments mirror `argv`'s command line."""
    if tool not in HOT_TOOLS or argv(tool, question, ctx) is None:
        return None
    server, name = HOT_TOOLS[tool]
    return server, name, adapters.hot_arguments(tool, adapters.query_for(question), ctx)


def server_argv(server, ctx, port=None):
    return adapters.server_argv(server, ctx, port)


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


def hot_error(tool, cls, response):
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


# Run directory layout, shared by prepare, validate and measure.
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


# What every tool writes into the work tree (.codegraph/, .codanna/ ...), kept out of
# git's view and so out of rg's, git grep's and codecite's.
WRITES = sorted({w for a in adapters.ADAPTERS.values() for w in a.writes})


def make_tree(clone, run, repo, commit, left=None):
    """A private work tree detached at `commit`, shared with `clone`'s objects, so the tools'
    in-tree indexes and the cold runs' evictions never touch a primary checkout. Reused if
    present. `left` (`time_left`) holds the clone and the checkout of a missing tree to a
    run's time limit: one cut off there is removed, so no half-made tree is left, and the
    run stops."""
    tree = tree_dir(run, repo)
    if tree.exists():
        head = subprocess.run(['git', 'rev-parse', '--verify', '-q', 'HEAD'], cwd=tree,
                              capture_output=True, text=True).stdout.strip()
        if not head or tree.resolve() != Path(git('rev-parse', '--show-toplevel', cwd=tree)):
            raise BenchError(f'{tree} is not a finished work tree; remove it and rerun')
        if head != commit:
            raise BenchError(f'{tree} is at {head}, not {commit}; remove it and rerun')
        side_run.exclude(tree, WRITES)
        return tree
    if not Path(clone).is_dir():
        raise BenchError(f'{clone} is missing; clone it first')
    probe = subprocess.run(['git', 'cat-file', '-e', f'{commit}^{{commit}}'], cwd=clone,
                           capture_output=True)
    if probe.returncode != 0:
        raise BenchError(f'{clone} lacks commit {commit}; fetch it first')
    tree.parent.mkdir(parents=True, exist_ok=True)
    try:
        git('clone', '-q', '--shared', '--no-checkout', str(clone), str(tree), cwd=tree.parent,
            timeout=left() if left else None)
        git('checkout', '-q', '--detach', commit, cwd=tree, timeout=left() if left else None)
    except (subprocess.TimeoutExpired, BenchError) as error:
        shutil.rmtree(tree, ignore_errors=True)
        if isinstance(error, BenchError):
            raise
        raise BenchError(f'{repo}: the time limit was spent making its work tree, which was '
                         'removed; run prepare first') from error
    side_run.exclude(tree, WRITES)
    return tree


def log(message):
    print(message, flush=True)


def prepare(run, data, repos, out=RESULTS, programs=None, index=True, roots=CLONE_ROOTS,
            tool_names=None, index_timeout=None, index_memory=None):
    """Work trees for `repos`; with `index`, every installed tool's index too, built from
    scratch by side-by-side's `index_repo`, which records each one's wall and CPU time, peak
    RSS and size on disk in `out`/index.json. A codecite index that fails stops the run;
    another tool's is recorded there and its calls are skipped. An index that takes longer
    than `index_timeout` seconds, or more than `index_memory` bytes, is killed and counts as
    failed: not practical at that size. Left unset, side-by-side's own limits apply."""
    limits = {k: v for k, v in dict(timeout=index_timeout, memory=index_memory).items() if v}
    current = versions(programs) if index else {}
    for repo in repos:
        entry = data['repos'][repo]
        tree = make_tree(clone_for(repo, entry, roots), run, repo, entry['commit'])
        if not index:
            continue
        ctx = context(run, repo, programs)
        # side-by-side indexes the tools it knows; the line-printing ones have no index of
        # their own (codecite grep reads codecite search's).
        names = [t for t in index_names(tool_names, run, repo) if installed(t, programs)
                 and t in tools.ADAPTERS]
        status = side_run.index_repo(ctx, names, out, **limits)
        for tool, why in status.items():
            if why and tool in adapters.STRICT:
                raise BenchError(f'{repo}: {tool}: {why}')
        built = [t for t in names if not status.get(t) and has_index(t, ctx)]
        record_index_versions(run, repo, {t: tool_version(t, current) for t in built})
        clear_rebuild_failures(run, repo, built)
        if git('status', '--porcelain', cwd=tree):
            raise BenchError(f'{tree} is dirty after indexing')


# Index reuse: `run` measures lookups on the indexes the run directory already holds.
def index_versions_path(run):
    """Where the run directory says which version of each tool built each index."""
    return Path(run) / 'index-versions.json'


def read_index_versions(run):
    path = index_versions_path(run)
    return json.loads(path.read_text()) if path.exists() else {}


def record_index_versions(run, repo, found):
    """Note the version of the tool that built (or, for an index older than this record, was
    first seen reading) each of `repo`'s indexes."""
    found = {tool: version for tool, version in found.items() if known_version(version)}
    if not found:
        return
    data = read_index_versions(run)
    data.setdefault(repo, {}).update(found)
    path = index_versions_path(run)
    path.write_text(json.dumps(data, indent=1, sort_keys=True) + '\n')


def forget_index_version(run, repo, tool):
    """Drop a tool's recorded version: its index is gone."""
    data = read_index_versions(run)
    if tool in data.get(repo, {}):
        del data[repo][tool]
        index_versions_path(run).write_text(json.dumps(data, indent=1, sort_keys=True) + '\n')


def clear_rebuild_failures(run, repo, built):
    """Drop, from the run directory's index.json, the failures of tools `prepare` has now
    built: they no longer describe what is on disk."""
    path = Path(run) / 'index.json'
    if not path.exists():
        return
    data = json.loads(path.read_text())
    entry = data.get(repo, {})
    stale = [t for t in built if (entry.get(t) or {}).get('error')]
    if stale:
        for tool in stale:
            del entry[tool]
        path.write_text(json.dumps(data, indent=1, sort_keys=True) + '\n')


def known_version(version):
    """Whether a version line names a version: `versions` puts a note in brackets where a
    program could not say."""
    return bool(version) and '(' not in version


def tool_version(tool, current):
    """A tool's version line among `current`, `versions`' {program: line}."""
    return current.get(adapters.ADAPTERS[tool].program)


def index_steps(tool, ctx):
    """The commands that build a tool's own index: [] when it has none or shares another's,
    None when the program that builds it isn't installed (zoekt-index, beside zoekt)."""
    if tool not in tools.ADAPTERS:
        return []
    try:
        return adapters.ADAPTERS[tool].index_argv(ctx)
    except KeyError:
        return None


def has_index(tool, ctx):
    """Whether a tool builds an index of its own (not none, and not one it shares)."""
    return bool(index_steps(tool, ctx))


# What codecite prints when its corpus has a schema this binary can't read: newer than it
# supports, or older and not read-compatible (crates/codecite-core's `Store::open_read_only`).
SCHEMA_ERROR = 'schema version'
# What it prints when the corpus is past its manifest's `max_age_days` (`Error::StaleIndex`).
# The run's corpora are local sources, which the age rule leaves alone; a corpus it does
# refuse is rebuilt, never a reason to stop.
STALE_ERROR = 'allow a stale index'
PROBE_TIMEOUT = 60


def probe_codecite(ctx, timeout=PROBE_TIMEOUT):
    """(exit code, stderr) of one cheap `codecite search` of the run's corpus with the binary
    under test: what says whether that binary reads the corpus. The command is the one the
    timed calls run, with no `--allow-stale`, so the probe is refused exactly when they would
    be."""
    adapter = adapters.ADAPTERS['codecite-search']
    cmd = adapter.argv(adapters.query_for({'class': 'rare-term', 'text': 'schema'}), ctx)
    try:
        got = subprocess.run(cmd, cwd=ctx.tree, env=adapter.env(ctx), capture_output=True,
                             text=True, timeout=timeout)
    except subprocess.TimeoutExpired as error:
        raise BenchError(f'{ctx.corpus}: codecite did not answer a probe of its corpus in '
                         f'{timeout:g} s') from error
    return got.returncode, got.stderr.strip()


def error_line(stderr, code):
    """The line of codecite's stderr that is its error (`Error: ...`), not a warning before
    it; the last line when none is marked, `exit N` when it printed nothing."""
    lines = [line for line in stderr.splitlines() if line.strip()]
    marked = [line for line in lines if line.lower().startswith('error:')]
    return (marked or lines or [f'exit {code}'])[-1]


def codecite_fit(ctx, probe=None, timeout=PROBE_TIMEOUT):
    """None when the binary under test reads the run's corpus, else why it must be rebuilt:
    there is none, its schema is one this binary can't read, or codecite refuses it as past
    its age limit. An older schema the binary still reads (it warns and answers) fits; only
    the error line decides, so that warning before another error is not read as a schema
    error. Any other failure stops the run: rebuilding would not fix it."""
    if not db_path(ctx.run, ctx.corpus).is_file():
        return 'no corpus'
    code, stderr = (probe or probe_codecite)(ctx, timeout)
    if code == 0:
        return None
    error = error_line(stderr, code)
    if SCHEMA_ERROR in error:
        return f"the binary can't read its schema: {error[:200]}"
    if STALE_ERROR in error:
        return f'codecite refuses it as too old: {error[:200]}'
    raise BenchError(f'{ctx.corpus}: codecite cannot search its corpus: {error[:300]}')


def index_fit(tool, ctx, recorded, current):
    """None when another tool's index can be reused, else why not: it is missing, or the
    tool's version is not the one recorded when the index was built. With no version on
    record, or a tool that can't say its own, a present index is reused."""
    paths = [Path(p) for p in adapters.ADAPTERS[tool].index_paths(ctx)]
    if not any(p.exists() for p in paths):
        return 'no index'
    if known_version(recorded) and known_version(current) and recorded != current:
        return f'built with {recorded}, the tool is now {current}'
    return None


def ensure_indexes(run, data, repos, programs, out=RESULTS, tool_names=None, limit=None,
                   index_timeout=None, index_memory=None, roots=CLONE_ROOTS):
    """Work trees for `repos`, and an index for every installed tool, reusing what the run
    directory holds. An index is rebuilt (from scratch, by side-by-side's `index_repo`) only
    when it is missing or no longer fits: codecite's when the binary under test can't read the
    corpus's schema or codecite refuses it as too old (`codecite_fit`), another tool's when
    its version changed since the index was built (`index_fit`). The log says which were
    reused and which rebuilt, and why.

    Rebuilds are held to `limit`: together they may take REBUILD_SHARE of the time left when
    this starts, and each build step is killed at what is left of that (or at
    `index_timeout`, if sooner). A tool whose index can't be built in that time is skipped
    and named; codecite's stops the run. So that an optional tool's slow build can only get
    itself skipped, every repository's codecite index is checked first, and while any needs
    rebuilding the other tools' builds may use only the part of that time not kept for
    codecite (CODECITE_RESERVE). Within a repository codecite still builds last, after every
    other tool has written into the tree, as a full build orders them. A tool whose last
    build `prepare` recorded as failed is skipped without another try. A rebuild's cost goes
    to the run directory's index.json, not to `out`: `out`/index.json is `prepare`'s, the
    index benchmark.

    Returns {repository: {tool: why its calls are skipped}}."""
    current = versions(programs)
    clock = limit.clock if limit else time.monotonic
    began = clock()
    window = limit.left() * REBUILD_SHARE if limit else None
    deadline = None if window is None else began + window
    # Every repository's codecite index first: cheap, and it says whether to keep time back.
    trees, fits = {}, {}
    for repo in repos:
        entry = data['repos'][repo]
        trees[repo] = make_tree(clone_for(repo, entry, roots), run, repo, entry['commit'],
                                time_left(limit, f"making {repo}'s work tree"))
        probe_timeout = min(PROBE_TIMEOUT, limit.left()) if limit else PROBE_TIMEOUT
        if limit and probe_timeout <= 0:
            raise BenchError(f'{repo}: the {limit.seconds} s time limit was spent before its '
                             'codecite index could be checked')
        fits[repo] = codecite_fit(context(run, repo, programs), timeout=probe_timeout)
    optional_deadline = deadline
    if deadline is not None and any(fits.values()):
        optional_deadline = began + window * (1 - CODECITE_RESERVE)
    skips = {}
    for repo in repos:
        tree = trees[repo]
        ctx = context(run, repo, programs)
        recorded = read_index_versions(run).get(repo, {})
        failed = index_failures(out, repo)
        # What an earlier run's own rebuild failed on (the run directory's index.json).
        cut_short = index_failures(run, repo)
        # codecite's always: validate reads it, whichever tools are timed.
        names = [t for t in dict.fromkeys([*index_names(tool_names, run, repo),
                                           'codecite-search'])
                 if installed(t, programs) and index_steps(t, ctx) != []]
        skip, rebuilt = {}, False
        for tool in sorted(names, key=lambda n: (n.startswith('codecite'), n)):
            strict = tool in adapters.STRICT
            version = tool_version(tool, current)
            if strict:
                why = fits[repo]
            elif tool in failed:
                skip[tool] = f'its last index build failed ({failed[tool]}); run prepare'
                log(f'{repo}: {tool}: skipped: {skip[tool]}')
                continue
            else:
                why = index_fit(tool, ctx, recorded.get(tool), version)
                if why is None and tool in cut_short:
                    # Its last rebuild here failed and something is on disk all the same:
                    # not an index to trust.
                    why = f'its last rebuild failed ({cut_short[tool]})'
            if why is None:
                log(f'{repo}: {tool}: index reused')
                if not strict and tool not in recorded:
                    # An index from before versions were recorded: take it as this version's,
                    # so a later upgrade is seen.
                    record_index_versions(run, repo, {tool: version})
                continue
            steps = index_steps(tool, ctx)
            if steps is None:
                skip[tool] = f'{why}, and the program that builds one is not installed'
                log(f'{repo}: {tool}: skipped: {skip[tool]}')
                continue
            until = deadline if strict else optional_deadline
            allowed = None if until is None else (until - clock()) / len(steps)
            if allowed is not None and allowed < 1:
                message = (f'{why}, and no time left inside the time limit to build one; run '
                           'prepare')
                if strict:
                    raise BenchError(f'{repo}: {tool}: {message}')
                skip[tool] = message
                log(f'{repo}: {tool}: skipped: {message}')
                continue
            timeout = min(t for t in (index_timeout, allowed) if t) if (
                index_timeout or allowed) else None
            log(f'{repo}: {tool}: rebuilding its index: {why}')
            given = {k: v for k, v in dict(timeout=timeout, memory=index_memory).items() if v}
            status = side_run.index_repo(ctx, [tool], Path(run), **given)
            rebuilt = True
            if status.get(tool):
                # What a failed or killed build left is not an index: take it away, and its
                # version with it, so the next run finds none and builds again (or skips).
                side_run.remove_index(ctx, adapters.ADAPTERS[tool])
                forget_index_version(run, repo, tool)
                if strict:
                    raise BenchError(f'{repo}: {tool}: {status[tool]}')
                skip[tool] = f'{why}, and rebuilding it failed: {status[tool]}'
                log(f'{repo}: {tool}: skipped: {skip[tool]}')
                continue
            record_index_versions(run, repo, {tool: version})
        if rebuilt and git('status', '--porcelain', cwd=tree):
            raise BenchError(f'{tree} is dirty after indexing')
        for tool, base in adapters.SHARED_INDEX.items():
            if base in skip and (tool_names is None or tool in tool_names):
                skip.setdefault(tool, skip[base])
        skips[repo] = skip
    return skips


def index_names(tool_names, run, repo):
    """The tools whose index `prepare` builds for `tool_names` (None: every tool): each one,
    the tool whose index it shares, and codecite search's while the run has none, since
    validate reads it."""
    if tool_names is None:
        return list(TOOLS)
    names = dict.fromkeys(adapters.SHARED_INDEX.get(t, t) for t in tool_names)
    if not db_path(run, repo).is_file():
        names['codecite-search'] = None
    return list(names)


def index_failures(out, repo):
    """{tool: why} for each tool whose last index of `repo` failed, from `out`/index.json.
    A tool that shares another's index fails with it."""
    path = Path(out) / 'index.json'
    entry = (json.loads(path.read_text()) if path.exists() else {}).get(repo, {})
    failed = {t: r['error'] for t, r in entry.items() if r.get('error')}
    for tool, base in adapters.SHARED_INDEX.items():
        if base in failed:
            failed.setdefault(tool, failed[base])
    return failed


def grep_counts(tree, text, git_path='git', timeout=None):
    """Matching lines and files for `git grep -w -F` in the work tree."""
    result = subprocess.run([git_path, 'grep', '-c', '-w', '-F', '--', text], cwd=tree,
                            capture_output=True, text=True, timeout=timeout)
    if result.returncode not in (0, 1):
        raise BenchError(f'git grep failed in {tree}: {result.stderr.strip()}')
    per_file = [int(line.rsplit(':', 1)[1]) for line in result.stdout.splitlines()]
    return {'lines': sum(per_file), 'files': len(per_file)}


def def_counts(run, binary, repo, text, timeout=None):
    """Definitions and the files they sit in, from `codecite def --json`."""
    result = subprocess.run([str(binary), 'def', repo, text, '--json'], env=codecite_env(run),
                            capture_output=True, text=True, timeout=timeout)
    if result.returncode == 1 and NO_SYMBOL in result.stderr:
        return {'defs': 0, 'def_files': 0}
    if result.returncode != 0:
        raise BenchError(f'codecite def failed for {repo} {text}: {result.stderr.strip()}')
    defs = json.loads(result.stdout)['results']
    files = {re.sub(r'#.*$', '', d['citation']) for d in defs}
    return {'defs': len(defs), 'def_files': len(files)}


def check_labels(run, data, repos, table, load=side_questions.load, left=None):
    """Where the labels and the prepared trees disagree, as lines: labels.json derived again
    from each tree, each label's own rule, and every natural-language answer a file there."""
    failures = []
    derived = labels.derive_all(data, repos, {r: tree_dir(run, r) for r in repos}, left=left)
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


def validate(run, data, repos, binary, out=RESULTS, table=None, load=side_questions.load,
             limit=None):
    """Check every question against its class rule and its label in the prepared trees;
    record the counts in `out`/questions-check.json (these repositories' rows only). Returns
    the failures. With `limit`, every git and codecite call here gets the time the limit has
    left as its timeout, and the run stops, saying so, when it is spent: nothing is measured
    on questions that were not checked."""
    try:
        return checked(run, data, repos, binary, out, table, load, time_left(limit, 'validate'))
    except subprocess.TimeoutExpired as error:
        raise spent(limit, 'validate') from error


def checked(run, data, repos, binary, out, table, load, left):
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
                             'prepare with --tool codecite-search, or with no --tool')
        for q in entry['questions']:
            counts = grep_counts(tree, q['text'], timeout=left() if left else None)
            if entry['source'] == 'history' and q['class'] in SYMBOL_CLASSES:
                counts.update(def_counts(run, binary, repo, q['text'],
                                         timeout=left() if left else None))
            error = validate_question(q['class'], counts, frozen=entry['source'] == 'local')
            checks.append(dict(repo=repo, id=q['id'], text=q['text'], error=error,
                               **{'class': q['class']}, **counts))
            if error:
                failures.append(f"{repo} {q['id']} ({q['class']}, {q['text']}): {error}")
    failures += check_labels(run, data, repos, labels.read() if table is None else table, load,
                             left)
    results.merge_json_list(Path(out) / 'questions-check.json', repos, checks)
    return failures


# Measuring.
def probe_context():
    """A context with every program present, to ask which (question, tool) calls exist."""
    names = {a.program for a in adapters.ADAPTERS.values()} | set(SERVER_PROGRAMS)
    return tools.Context(tree=Path('/t'), corpus='c', run=Path('/r'),
                         programs={n: n for n in names})


def pairs(questions, state, tool_names=None):
    """Every (question, tool) call one round of `state` makes, in question then tool order."""
    probe = probe_context()
    build = hot_request if state == 'hot' else argv
    names = TOOLS if tool_names is None else tool_names
    return [(q, tool) for q in questions for tool in names
            if build(tool, q, probe) is not None]


def round_order(calls, repo, state, rnd):
    """The round's calls shuffled with a fixed seed, so a load swing doesn't land on one tool."""
    shuffled = list(calls)
    random.Random(f'{repo}/{state}/{rnd}').shuffle(shuffled)
    return shuffled


def tree_files(tree, skip=()):
    """Every regular file in the work tree, .git/ included; symlinks skipped, and so is every
    top-level directory in `skip` (the tools' own indexes, listed per call instead)."""
    tree = Path(tree)
    for root, dirs, files in os.walk(tree):
        if Path(root) == tree:
            dirs[:] = [d for d in dirs if d not in skip]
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


def runtime_files(executable):
    """The files a cold start of `executable` loads besides the work tree: the executable, and
    for a script its interpreter and, when it sits in a package (a package.json beside it, as
    CodeGraph's npm launcher does), every file in that package, its vendored Node runtime and
    modules included."""
    path = Path(executable).resolve()
    found = [path]
    with path.open('rb') as stream:
        head = stream.readline(256)
    if head.startswith(b'#!'):
        words = head[2:].decode(errors='replace').split()
        if words and Path(words[0]).name == 'env' and len(words) > 1:
            interpreter = shutil.which(words[1])
        else:
            interpreter = words[0] if words else None
        if interpreter:
            found.append(Path(interpreter).resolve())
        if (path.parent / 'package.json').is_file():
            found += [p for p in tree_files(path.parent) if p != path]
    return found


# How many files an eviction drops between looks at its step's clock.
EVICT_CHECK = 512


def evict_files(paths, expired=None):
    """Drop each file's pages from the page cache; returns how many files it reached. With
    `expired`, it asks every EVICT_CHECK files whether its step's time is up and stops if so:
    the call that follows is then not made, so a half-evicted tree is never timed."""
    reached = 0
    for n, path in enumerate(paths):
        if expired and n and n % EVICT_CHECK == 0 and expired():
            break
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


def run_call(cmd, cwd, env, evict, memory=None, timeout=None, deadline=None,
             clock=time.monotonic):
    """One timed call: wall milliseconds around the whole process, start included, and its CPU
    time and peak RSS from wait4 (side-by-side's `measured`). A tool with a memory cap runs
    in its own systemd scope (side-by-side's `capped`). A call still running after `timeout`
    seconds is killed, with `timed_out` set.

    With `deadline` (on `clock`, its step's end), the call never runs past it: what is left is
    read after the eviction, which can take seconds on a large tree, and is the timeout when
    it is under `timeout`; the result then says `cut`, so a timeout is known to be the step's
    end and not the tool's. If the eviction alone reaches the deadline the call is not made,
    and None comes back."""
    if evict is not None:
        evict()
    cut = False
    if deadline is not None:
        left = deadline - clock()
        if left <= 0:
            return None
        cut = not timeout or left < timeout
        timeout = left if cut else timeout
    got = side_run.measured(side_run.capped(cmd, memory), cwd, env, timeout)
    # `cut` only for a caller that gave a deadline: every other row keeps its keys.
    return dict({} if deadline is None else dict(cut=cut), ms=got.ms, cpu_ms=got.cpu_ms,
                rss_kb=got.rss_kb, bytes=len(got.stdout),
                lines=got.stdout.count(b'\n'), exit=got.returncode, timed_out=got.timed_out,
                stderr=got.stderr.decode(errors='replace').strip(),
                stdout=got.stdout.decode(errors='replace'))


def versions(programs):
    """Every program's version (side-by-side's `versions`), zoekt's from its Go module."""
    return side_run.versions(programs)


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


def resolve_answers(questions, tree, left=None):
    """{question id: answer files}. A broad term's files (thousands on Linux) are listed now,
    from the tree, and must number what labels.json counted. `left` (`time_left`) holds each
    listing to a run's time limit."""
    out = {}
    for q in questions:
        if q['rule'] == 'mentions' and q.get('answers') is None:
            files = labels.mention_files(tree, None, q['text'], worktree=True, left=left)
            if len(files) != q['answer_files']:
                raise BenchError(f"{q['id']}: {len(files)} files hold {q['text']!r}, labels.json "
                                 f"counts {q['answer_files']}; run validate")
            out[q['id']] = set(files)
        else:
            out[q['id']] = set(q.get('answers') or [])
    return out


def score(row, q, tool, hits, answers, error):
    """Put the call's score on its row: `right` when one of its first ten files is an answer
    (a miss: when it returns none), `answer_at` the answer's rank, `files` how many it listed.
    A call that failed is wrong."""
    found = tools.files(hits)
    right, at = labels.judge(found, q['rule'], answers) if error is None else (False, None)
    row.update(right=right, answer_at=at, files=len(found), error=error and error[:300])


def start_server(server, ctx, run, repo, timeout=None, start_timeout=None):
    """A hot server for `repo`; a call it hasn't answered after `timeout` seconds (default
    600) raises, which retires the server. Starting up keeps its own, longer allowance (the
    sessions' `start_timeout`): a slow start is not a slow search. `start_timeout` shortens
    that allowance, to what a step has left, and never lengthens it."""
    env = adapters.server_env(server, ctx)
    stderr = Path(run) / 'logs' / f'{repo}-{server}-server.log'
    wait = dict(timeout=timeout) if timeout else {}
    if start_timeout is not None:
        wait['start_timeout'] = max(1, min(START_TIMEOUTS.get(server, START_TIMEOUT),
                                           start_timeout))
    if server == 'zoekt':
        return webserver.Session(lambda port: server_argv('zoekt', ctx, port), cwd=ctx.tree,
                                 env=env, stderr=stderr, **wait)
    return mcp.Session(server_argv(server, ctx), cwd=ctx.tree, env=env, stderr=stderr, **wait)


# The sessions' own start allowances (`mcp.Session`, `webserver.Session`).
START_TIMEOUT = 600
START_TIMEOUTS = dict(zoekt=120)


def strict_or_record(tool, where, error):
    """A strict tool's failure stops the run; any other's is returned to go on its row."""
    if error and tool in adapters.STRICT:
        raise BenchError(f'{where}: {error}')
    return error


# What a hot call or its reply can fail with: the server's own error, the wire, a reply that
# isn't JSON, or one whose shape the parser doesn't expect.
HOT_FAILURES = (mcp.McpError, OSError, http.client.HTTPException, ValueError, KeyError,
                TypeError, AttributeError)


def start_servers(work, ctx, run, repo, sessions, skipped, timeout=None, left=None):
    """Start each server the hot work needs into `sessions`. A strict server that fails stops
    the run; any other's tools go into `skipped`. Returns the work whose server is up.
    `left()` is the seconds the step has left: starting counts against them, and a server
    still starting when they run out is the step's end, not a failure, so no work comes
    back."""
    for server in sorted({HOT_TOOLS[tool][0] for _q, tool in work}):
        allowed = left() if left else None
        if allowed is not None and allowed <= 0:
            return []
        start = {} if allowed is None else dict(start_timeout=allowed)
        try:
            sessions[server] = start_server(server, ctx, run, repo, timeout, **start)
        except HOT_FAILURES as failure:
            if left and left() <= 0:
                return []
            if server in adapters.STRICT_SERVERS:
                raise
            why = f'{server} server failed to start: {failure}'
            log(f'{repo}: {why}')
            for tool in sorted({t for _q, t in work if HOT_TOOLS[t][0] == server}):
                skipped[f'{tool} (hot)'] = why
    return [(q, tool) for q, tool in work if HOT_TOOLS[tool][0] in sessions]


def hot_call(session, tool, q, name, arguments, tree, timeout=None):
    """One hot call: (reply, reply bytes, wall ms, hits, error, broken). A call that fails
    anywhere, on the wire or in its reply, comes back with its error and no timing; `broken`
    says the call itself raised (a timeout, a dropped connection, a reply that isn't JSON), so
    the session can no longer be trusted: a late reply would land in the next call's time.
    `timeout` shortens this one call's wait for a reply (to what its step has left)."""
    try:
        if timeout is None:
            response, size, ms = session.call_tool(name, arguments)
        else:
            response, size, ms = session.call_tool(name, arguments, timeout=timeout)
    except HOT_FAILURES as failure:
        return {}, None, None, [], f'server call failed: {failure!r}', True
    try:
        error = hot_error(tool, q['class'], response)
        hits = [] if error else adapters.hot_hits(tool, response, tree)
    except HOT_FAILURES as failure:
        error, hits = f'unparsable reply: {failure!r}', []
    return response if isinstance(response, dict) else {}, size, ms, hits, error, False


def measure_state(repo, state, rounds, work, ctx, run, emit, answers=None, skipped=None,
                  call_timeout=None, budget=None, seconds=None, clock=time.monotonic,
                  step=None):
    """One state's rounds, up to `rounds` timed ones; `emit` takes each row. Warm and hot
    start with an untimed round 0, which loads the page cache or the server; cold has none,
    since every cold call evicts what it reads first. Returns each hot server's peak RSS in
    kB. A non-strict server that fails to start has its tools put in `skipped`; one whose
    call raises (no reply within `call_timeout`, a dropped connection) or that exits is
    closed, so a hung server can't stall the run, and its tools stop for the state.

    The step's time: with `seconds`, the step ends once that many have gone on `clock`,
    wherever in a round that falls, servers' starts and cold evictions counted. A call is
    never left running past the end: it gets what is left as its timeout, and one cut off
    there is dropped, not recorded as a failure. `rounds` is then a cap, not a promise.
    `step`, if given, is filled with what happened: `rounds` (the cap), `completed` (timed
    rounds every live tool finished), `timed_calls`, `seconds` used, `share_seconds` and,
    when the time ran out, `stopped` saying where.

    Practical budgets: a call still running after `call_timeout` seconds is killed and
    recorded as failed, and a non-strict tool whose calls in this state add up past its share
    (`tool_share`: twice an equal split of the step's seconds among its tools, never above
    `budget` seconds) stops there, round 0's untimed calls and cold evictions counted,
    wherever in a round that falls. Either way its remaining calls in this state are not
    made, and `skipped` says why under "<tool> (<state>)". Strict tools never stop on their
    share; the step's end stops every tool."""
    tree = Path(ctx.tree)
    answers = answers or {}
    skipped = {} if skipped is None else skipped
    sessions, memory = {}, {}
    runtimes, spent, stopped = {}, {}, set()
    skip = {w.rstrip('/') for w in WRITES}
    began = clock()
    deadline = None if seconds is None else began + seconds

    def left():
        return None if deadline is None else deadline - clock()

    first = 1 if state == 'cold' else 0
    completed, timed_calls, ended = 0, 0, None
    # The tree's own files once; each tool's index per call.
    files = list(tree_files(tree, skip)) if state == 'cold' else []
    try:
        if state == 'hot':
            work = start_servers(work, ctx, run, repo, sessions, skipped, call_timeout,
                                 left if deadline is not None else None)
        share = tool_share(seconds, len({tool for _q, tool in work}), budget)
        for rnd in range(first, rounds + 1):
            if deadline is not None and left() <= 0:
                ended = rnd
                break
            log(f'{repo}: {state} round {rnd}/{rounds}')
            for q, tool in round_order(work, repo, state, rnd):
                if tool in stopped:
                    continue
                remaining = left()
                if remaining is not None and remaining <= 0:
                    ended = rnd
                    break
                # What a hot call may take: the call timeout, or the step's time left if
                # that is less; `cut` says a timeout would be the step's end, not the tool's.
                # A process call gets the deadline itself (`run_call`).
                cut = remaining is not None and (not call_timeout or remaining < call_timeout)
                timeout = remaining if cut else call_timeout
                within = {} if deadline is None else dict(deadline=deadline, clock=clock)
                expiry = {} if deadline is None else dict(expired=lambda: left() <= 0)
                call_began = clock()
                row = dict(repo=repo, id=q['id'], tool=tool, state=state, round=rnd,
                           **{'class': q['class']})
                where = f"{repo} {q['id']} {tool} {state}"
                adapter = adapters.ADAPTERS[tool]
                if state == 'hot':
                    server, name, arguments = hot_request(tool, q, ctx)
                    response, size, ms, hits, error, broken = hot_call(
                        sessions[server], tool, q, name, arguments, tree,
                        timeout if cut else None)
                    if broken and cut and left() <= 0:
                        ended = rnd
                        break
                    exited = sessions[server].proc.poll() is not None
                    if (broken or exited) and tool not in adapters.STRICT:
                        if exited:
                            code = sessions[server].proc.returncode
                            why = f'{server} server exited {code}' + (
                                f': {error}' if error else '')
                        else:
                            why = f'{server} server retired: {error}'
                        memory[server] = peak_rss_kb(sessions[server].proc.pid)
                        sessions.pop(server).close()
                        for other in sorted({t for _q, t in work if HOT_TOOLS[t][0] == server}):
                            stopped.add(other)
                            skipped[f'{other} (hot)'] = f'stopped at round {rnd}: {why}'
                            log(f'{repo}: {other} hot: {skipped[f"{other} (hot)"]}')
                    error = strict_or_record(tool, where, error)
                    result = response.get('result')
                    is_error = isinstance(result, dict) and bool(result.get('isError'))
                    row.update(ms=None if ms is None else round(ms, 3), bytes=size, lines=None,
                               exit=None, is_error=is_error)
                else:
                    evict = None
                    try:
                        if state == 'cold':
                            if tool not in runtimes:
                                runtimes[tool] = runtime_files(ctx.program(adapter.program))
                            evict = lambda tool=tool, expiry=expiry: evict_files(  # noqa: E731
                                files + index_files(tool, ctx) + runtimes[tool], **expiry)
                        got = run_call(argv(tool, q, ctx), tree, adapter.env(ctx), evict,
                                       adapter.memory_limit, timeout=call_timeout, **within)
                    except OSError as failure:  # the tool could not be started at all
                        error = strict_or_record(tool, where, f'could not run: {failure}')
                        row.update(ms=None, cpu_ms=None, rss_kb=None, bytes=None, lines=None,
                                   exit=None)
                        score(row, q, tool, [], answers.get(q['id'], set()), error)
                        emit(row)
                        timed_calls += rnd > 0
                        continue
                    if got is None:  # the eviction used up the step: no call was made
                        ended = rnd
                        break
                    stdout = got.pop('stdout')
                    timed_out = got.pop('timed_out', False)
                    if got.pop('cut', False) and timed_out:
                        ended = rnd
                        break
                    why = (f'timed out after {call_timeout} s' if timed_out else
                           call_error(tool, q['class'], got['exit'], got.pop('stderr')))
                    got.pop('stderr', None)
                    error = strict_or_record(tool, where, why)
                    row.update(got)
                    hits = []
                    if timed_out:
                        stopped.add(tool)
                        skipped[f'{tool} ({state})'] = (f'stopped at round {rnd}: a call timed '
                                                        f'out after {call_timeout} s')
                        log(f'{repo}: {tool} {state}: {skipped[f"{tool} ({state})"]}')
                    elif error is None:
                        try:
                            hits = adapter.parse(stdout, tree)
                        except (ValueError, KeyError) as parse_error:
                            error = strict_or_record(tool, where,
                                                     f'unparsable output: {parse_error}')
                score(row, q, tool, hits, answers.get(q['id'], set()), error)
                emit(row)
                timed_calls += rnd > 0
                spent[tool] = spent.get(tool, 0.0) + clock() - call_began
                if (share and tool not in stopped and tool not in adapters.STRICT
                        and spent[tool] > share):
                    stopped.add(tool)
                    over = (f'its {budget} s budget' if share == budget else
                            f'its {share:.1f} s share of the step')
                    skipped[f'{tool} ({state})'] = f'stopped at round {rnd}: over {over}'
                    log(f'{repo}: {tool} {state}: {skipped[f"{tool} ({state})"]}')
            if ended is not None:
                break
            completed = rnd
        if step is not None:
            step.update(rounds=rounds, completed=completed, timed_calls=timed_calls,
                        seconds=round(clock() - began, 1))
            if seconds is not None:
                step['share_seconds'] = round(seconds, 1)
            if ended is not None:
                step['stopped'] = (f'stopped in round {ended} of {rounds}: its '
                                   f'{seconds:.0f} s share of the time limit was spent')
                log(f"{repo}: {state}: {step['stopped']}")
        for server, session in sessions.items():
            memory[server] = peak_rss_kb(session.proc.pid)
        # A retired server's peak is unknown once it is gone: leave it out.
        memory = {k: v for k, v in memory.items() if v is not None}
    finally:
        for session in sessions.values():
            session.close()
    return memory


def round_conflicts(out, repo, rounds, states):
    """Lines saying where a run of a few tools would merge rows measured under another cap on
    rounds than the repository's other tools were. Rounds are caps now (a step may end
    before it reaches one), so this compares the caps: what each run was allowed, not what
    it reached."""
    path = Path(out) / 'metadata.json'
    meta = json.loads(path.read_text()) if path.exists() else {}
    old = ((meta.get('repos') or {}).get(repo) or {}).get('rounds') or {}
    return [f'{repo}: {s} was measured with {old[s]} rounds, not {rounds[s]}'
            for s in states if s in old and old[s] != rounds[s]]


def measure(run, data, repos, programs, rounds, states, out=RESULTS, quiet=None,
            tool_names=None, table=None, load=side_questions.load, call_timeout=None,
            budget=None, limit=None, index_skips=None):
    """Time and score every installed tool on every question for each repository, then merge
    that repository's calls and metadata into `out`. A repository's calls file is replaced
    only after all its states finish, keeping the states and tools not measured now.

    With `limit` (a `Limit`), the run ends inside it. Each (repository, state) is a step.
    Before each one, the time left (less TAIL_SECONDS for the last writes) is split equally
    among the steps still to run, this one included, and that is the step's share; a step
    that ends early leaves its time to the ones after it. Each repository's metadata says,
    per state under `steps`, the cap on rounds, the rounds completed, the timed calls made
    and where the step stopped. A repository reached with no time left is not measured and
    keeps its earlier results, and so does a state whose step ended before its first timed
    call; both are returned, the state as "<repository> (<state>)".

    `quiet` is the run's one quiet-machine record, kept on every repository. `index_skips`
    ({repository: {tool: why}}, from `ensure_indexes`) names the tools with no usable index;
    without it, the failures `prepare` recorded in `out`/index.json are skipped."""
    table = labels.read() if table is None else table
    names = list(tool_names or TOOLS)
    subset = tool_names is not None and set(names) != set(TOOLS)
    if subset:
        conflicts = [c for r in repos for c in round_conflicts(out, r, rounds[r], states)]
        if conflicts:
            raise BenchError('; '.join(conflicts) + ": a run of a few tools keeps the others' "
                             'rows, so it takes their rounds (or measure every tool)')
    clock = limit.clock if limit else time.monotonic
    steps_left = len(repos) * len(states)
    seen, unmeasured = None, []
    for repo in repos:
        tree = tree_dir(run, repo)
        if not tree.is_dir():
            raise BenchError(f'{tree} is missing; run prepare first')
        if limit and limit.for_steps() <= 0:
            unmeasured.append(repo)
            steps_left -= len(states)
            log(f'{repo}: not measured: the {limit.seconds} s time limit is spent; its '
                'earlier results are kept')
            continue
        ctx = context(run, repo, programs)
        skipped = {t: f'not installed: {adapters.ADAPTERS[t].program}' for t in names
                   if not installed(t, programs)}
        if index_skips is None:
            failed = index_failures(out, repo)
        else:
            failed = index_skips.get(repo) or {}
        failed = {t: why for t, why in failed.items() if t in names}
        strict = sorted(set(failed) & set(adapters.STRICT))
        if strict:
            raise BenchError(f"{repo}: {', '.join(strict)} index failed: {failed[strict[0]]}; "
                             'run prepare again')
        skipped.update(failed)
        if 'hot' in states and 'zoekt' in names and 'zoekt-webserver' not in programs:
            skipped['zoekt (hot)'] = 'not installed: zoekt-webserver'
        # A tool with a memory cap is not run without a scope to hold it (side-by-side's
        # `uncappable`): uncapped, Probe has taken 24 GB.
        skipped.update(side_run.uncappable([t for t in names if t not in skipped
                                            and t in tools.ADAPTERS]))
        live = [t for t in names if t not in skipped]
        questions = repo_questions(data, repo, table, load)
        if limit:
            listing = f"listing {repo}'s answers"
            try:
                answers = resolve_answers(questions, tree, time_left(limit, listing))
            except subprocess.TimeoutExpired as error:
                raise spent(limit, listing) from error
        else:
            answers = resolve_answers(questions, tree)
        seen = versions(programs) if seen is None else seen
        load_before = os.getloadavg()
        rows, servers, steps = [], {}, {}
        for state in states:
            state_tools = [t for t in live
                           if not (state == 'hot' and f'{t} (hot)' in skipped)]
            work = pairs(questions, state, state_tools)
            seconds = limit.for_steps() / steps_left if limit else None
            steps_left -= 1
            if seconds is not None:
                log(f'{repo}: {state}: {seconds:.0f} s for this step, {limit.left():.0f} s of '
                    f'the time limit left')
            step = dict(tools=names) if subset else {}
            memory = measure_state(repo, state, rounds[repo][state], work, ctx, run,
                                   rows.append, answers, skipped=skipped,
                                   call_timeout=call_timeout, budget=budget, seconds=seconds,
                                   clock=clock, step=step)
            steps[state] = step
            if memory:
                servers[state] = memory
        # A step the time limit ended before its first timed call measured nothing: that
        # state keeps its earlier rows and metadata, and is named as unmeasured.
        empty = [s for s in states if steps[s].get('stopped') and not steps[s]['timed_calls']]
        for state in empty:
            unmeasured.append(f'{repo} ({state})')
            log(f'{repo}: {state}: not measured: its step ended before a timed call; its '
                'earlier results are kept')
        done = [s for s in states if s not in empty]
        if not done:
            continue
        rows = [r for r in rows if r['state'] in done]
        gone = tuple(f' ({s})' for s in empty)
        skipped = {k: v for k, v in skipped.items() if not (gone and k.endswith(gone))}
        results.replace_calls(Path(out), repo, done, rows, names)
        meta = dict(commit=data['repos'][repo]['commit'], measured_at=datetime.now(UTC).isoformat(
            timespec='seconds'), load_before=load_before, load_after=os.getloadavg(),
            rounds={s: rounds[repo][s] for s in done}, steps={s: steps[s] for s in done},
            versions=seen, machine=machine(), quiet=quiet, skipped=skipped,
            server_peak_rss_kb=servers.get('hot', {}))
        if limit:
            meta['time_limit'] = limit.seconds
        results.merge_metadata(Path(out) / 'metadata.json', repo, meta, done,
                               tools=names if subset else None)
    return unmeasured


def rounds_for(repo, warm, hot, cold, linux_cold):
    """The cap on timed rounds per state. Linux's cold rounds evict ~90k files per call: fewer
    of them."""
    return dict(warm=warm, hot=hot, cold=linux_cold if repo == 'linux' else cold)


def quiet_waiter(max_load, seconds, timeout, allow_busy=False):
    """A wait() for the run's one quiet-machine check, or None when it is off. A machine that
    never goes quiet stops the run, so busy numbers never reach the results, unless
    `allow_busy`."""
    if seconds <= 0:
        return None

    def wait():
        log(f'waiting for a quiet machine: no {", ".join(quiet.BUSY)} and 1-minute load '
            f'under {max_load} for {seconds} s')
        record = quiet.wait_quiet(max_load=max_load, seconds=seconds, timeout=timeout)
        log(f"quiet: {record['quiet']} after {record['waited_seconds']} s, "
            f"load {record['load_at_start']}")
        if not record['quiet'] and not allow_busy:
            raise BenchError(f"the machine never went quiet in {record['waited_seconds']} s; "
                             'rerun later, or pass --allow-busy to measure anyway')
        return record
    return wait


def eprint(message):
    print(message, file=sys.stderr, flush=True)
