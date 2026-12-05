"""What a one-token lookup costs an agent with each tool it might reach for (#335).

The pieces `cli.py` strings together: the questions and their class rules, the
command line or MCP request for each (tool, question), how a call's outcome is
classified, page-cache eviction, and the prepare, validate and measure steps.
"""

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
import tomllib
from datetime import UTC, datetime
from pathlib import Path

from cli_vs_rg import mcp, quiet, results

EXPERIMENT = Path(__file__).resolve().parents[2]
REPO_ROOT = EXPERIMENT.parent.parent
QUESTIONS = EXPERIMENT / 'questions.json'
RESULTS = EXPERIMENT / 'results'
DEFAULT_BINARY = REPO_ROOT / 'target' / 'release' / 'codecite'
# Where each source's clone lives: the large repositories' own checkouts, and the history
# benchmark's clones (made by evals/history/run.sh).
CLONE_ROOTS = dict(local=Path.home() / 'repos', history=Path.home() / '.cache/codecite/history')

REPOS = results.REPOS
CLASSES = results.CLASSES
TOOLS = results.TOOLS
STATES = results.STATES
DEF_CLASSES = {'exact-symbol', 'ambiguous-symbol', 'miss'}
SYMBOL_CLASSES = {'exact-symbol', 'ambiguous-symbol'}
# The tools a long-lived MCP server answers, as (server, MCP tool name). rg, git grep and
# `codegraph query` have no server, so they have no hot state.
HOT_TOOLS = {
    'codecite-search': ('codecite', 'search'),
    'codecite-grep': ('codecite', 'grep'),
    'codecite-def': ('codecite', 'definition'),
    'codegraph-explore': ('codegraph', 'codegraph_explore'),
}
# What `codecite def` prints on stderr, and the MCP error kind, when nothing defines a symbol.
NO_SYMBOL = 'the corpus defines no symbol'
NO_SYMBOL_KIND = 'no_such_symbol'


class BenchError(Exception):
    """A step that cannot go on: the message says why."""


# Tools.
def default_run_dir():
    """A per-user run directory: $XDG_CACHE_HOME/cli-vs-rg, else ~/.cache/cli-vs-rg."""
    cache = os.environ.get('XDG_CACHE_HOME')
    base = Path(cache) if cache and Path(cache).is_absolute() else Path.home() / '.cache'
    return base / 'cli-vs-rg'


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


def resolve_tools(binary):
    """Absolute paths of every executable the benchmark runs."""
    return dict(binary=str(check_binary(binary).resolve()), rg=find_tool('rg'),
                git=find_tool('git'),
                codegraph=find_tool('codegraph'))


def argv(tool, question, ctx):
    """The command line for one call, or None when the tool does not take this class."""
    text = question['text']
    if tool == 'codecite-def' and question['class'] not in DEF_CLASSES:
        return None
    builders = {
        'rg-n': lambda: [ctx['rg'], '-n', '-w', '-F', '--', text],
        'rg-l': lambda: [ctx['rg'], '-l', '-w', '-F', '--', text],
        'git-grep': lambda: [ctx['git'], 'grep', '-n', '-w', '-F', '--', text],
        'codecite-search': lambda: [ctx['binary'], 'search', ctx['corpus'], text],
        'codecite-grep': lambda: [ctx['binary'], 'grep', ctx['corpus'], '-F', text],
        'codecite-def': lambda: [ctx['binary'], 'def', ctx['corpus'], text],
        'codegraph-query': lambda: [ctx['codegraph'], 'query', text, '-p', str(ctx['tree'])],
        'codegraph-explore': lambda: [ctx['codegraph'], 'explore', text, '-p', str(ctx['tree'])],
    }
    return builders[tool]()


def hot_request(tool, question, ctx):
    """The (server, MCP tool, arguments) for a hot call, or None when the tool has no server
    or does not take this class. The arguments mirror `argv`'s command line."""
    if tool not in HOT_TOOLS or argv(tool, question, ctx) is None:
        return None
    server, name = HOT_TOOLS[tool]
    text = question['text']
    arguments = {
        'codecite-search': lambda: dict(query=text, corpus=ctx['corpus']),
        'codecite-grep': lambda: dict(pattern=text, corpus=ctx['corpus'], fixed=True),
        'codecite-def': lambda: dict(symbol=text, corpus=ctx['corpus']),
        'codegraph-explore': lambda: dict(query=text, projectPath=str(ctx['tree'])),
    }[tool]()
    return server, name, arguments


def server_argv(server, ctx):
    """The long-lived MCP server a hot state starts once per repository."""
    if server == 'codecite':
        return [ctx['binary'], 'mcp']
    if server == 'codegraph':
        return [ctx['codegraph'], 'serve', '--mcp', '-p', str(ctx['tree']), '--no-watch']
    raise KeyError(server)


def call_error(tool, cls, exit_code, stderr):
    """None when a CLI call answered (a match, or a clean miss); else why the run must stop.

    rg and git grep exit 1 on no match. `codecite def` exits 1 for every error, so exit 1 is
    a miss only when it says no symbol is defined and the question is a miss: on a symbol
    question the index has lost a definition. Everything else must exit 0."""
    if exit_code == 0:
        return None
    if tool in ('rg-n', 'rg-l', 'git-grep') and exit_code == 1:
        return None
    if tool == 'codecite-def' and exit_code == 1 and NO_SYMBOL in stderr:
        if cls == 'miss':
            return None
        return f'codecite def found no definition for a {cls} question: {stderr}'
    return f'exit {exit_code}: {stderr}'


def hot_error(tool, cls, response):
    """None when an MCP tools/call answered; else why the run must stop. The definition tool's
    no-symbol error is a clean miss, on a miss question only, as `call_error`."""
    if 'error' in response:
        return f"JSON-RPC error: {response['error']}"
    result = response.get('result', {})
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


def codegraph_env(run):
    """CodeGraph under the run's own HOME, quiet and offline. Its MCP server runs without the
    shared daemon, so a server is one process and nothing outlives the hot state, and without
    explore's per-session dedup, so a repeated question is answered in full every round."""
    return dict(os.environ, HOME=str(Path(run) / 'home'), DO_NOT_TRACK='1',
                CODEGRAPH_NO_UPDATE_CHECK='1', CODEGRAPH_TELEMETRY='0', NO_COLOR='1',
                CODEGRAPH_NO_DAEMON='1', CODEGRAPH_EXPLORE_DEDUP='0')


def env_for(tool, run):
    if tool.startswith('codecite'):
        return codecite_env(run)
    if tool.startswith('codegraph'):
        return codegraph_env(run)
    return dict(os.environ)


def git(*args, cwd):
    return subprocess.run(['git', *args], cwd=cwd, check=True, capture_output=True,
                          text=True).stdout.strip()


def clone_for(repo, entry, roots=CLONE_ROOTS):
    return Path(roots[entry['source']]) / repo


def make_tree(clone, run, repo, commit):
    """A private work tree detached at `commit`, shared with `clone`'s objects, so CodeGraph's
    .codegraph/ and the cold runs' evictions never touch a primary checkout. Reused if present."""
    tree = tree_dir(run, repo)
    if tree.exists():
        head = subprocess.run(['git', 'rev-parse', '--verify', '-q', 'HEAD'], cwd=tree,
                              capture_output=True, text=True).stdout.strip()
        if not head or tree.resolve() != Path(git('rev-parse', '--show-toplevel', cwd=tree)):
            raise BenchError(f'{tree} is not a finished work tree; remove it and rerun')
        if head != commit:
            raise BenchError(f'{tree} is at {head}, not {commit}; remove it and rerun')
        exclude_codegraph(tree)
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
    exclude_codegraph(tree)
    return tree


def exclude_codegraph(tree):
    """CodeGraph writes .codegraph/ into the tree; keep it out of git's view (and codecite's).
    Checked on reuse too, so a tree interrupted before this line still gets it."""
    exclude = tree / '.git' / 'info' / 'exclude'
    exclude.parent.mkdir(parents=True, exist_ok=True)
    if '.codegraph/' not in (exclude.read_text().splitlines() if exclude.exists() else []):
        with exclude.open('a') as stream:
            stream.write('.codegraph/\n')


def write_manifest(run, repo, tree, use):
    """A one-source local manifest; the corpus is named for the repository."""
    path = Path(run) / 'manifests' / f'{repo}.toml'
    path.parent.mkdir(parents=True, exist_ok=True)
    source = dict(kind='local', name=repo, path=str(tree), use=use)
    path.write_text(f'name = "{repo}"\n\n[[source]]\n' + ''.join(
        f'{key} = {json.dumps(value)}\n' for key, value in source.items()))
    return path


def local_uses():
    """The `use` of each large repository, from experiments/fts-tuning/corpora.toml."""
    corpora = tomllib.loads((REPO_ROOT / 'experiments/fts-tuning/corpora.toml').read_text())
    return {c['name']: c['use'] for c in corpora['corpus']}


def timed(cmd, **kwargs):
    start = time.monotonic()
    result = subprocess.run(cmd, capture_output=True, text=True, **kwargs)
    return result, round(time.monotonic() - start, 3)


def log(message):
    print(message, flush=True)


def prepare(run, data, repos, out=RESULTS, tools=None, index=True, roots=CLONE_ROOTS):
    """Work trees and manifests for `repos`; with `index`, both indexes too, recording each
    repository's index timings in `out`/index.jsonl (its row only)."""
    uses = local_uses()
    for repo in repos:
        entry = data['repos'][repo]
        tree = make_tree(clone_for(repo, entry, roots), run, repo, entry['commit'])
        manifest = write_manifest(run, repo, tree, uses.get(repo, 'adapt'))
        if not index:
            continue
        env = dict(codecite_env(run), XDG_CACHE_HOME=str(Path(run) / 'cache'))
        fresh = not db_path(run, repo).exists()
        log(f'{repo}: codecite index')
        cc, cc_s = timed([tools['binary'], 'index', repo, '--manifest', str(manifest)], env=env)
        if cc.returncode != 0:
            raise BenchError(f'{repo}: codecite index failed: {cc.stderr.strip()}')
        # `codegraph index` rebuilds from scratch, the same result as a fresh init.
        verb = 'index' if (tree / '.codegraph').exists() else 'init'
        log(f'{repo}: codegraph {verb}')
        cg, cg_s = timed([tools['codegraph'], verb, *(['--yes'] if verb == 'init' else []),
                          str(tree)], env=codegraph_env(run))
        if cg.returncode != 0:
            raise BenchError(f'{repo}: codegraph {verb} failed: {cg.stderr.strip()}')
        if git('status', '--porcelain', cwd=tree):
            raise BenchError(f'{tree} is dirty after indexing')
        record = dict(repo=repo, commit=entry['commit'], codecite_seconds=cc_s,
                      codegraph_seconds=cg_s, database_bytes=db_path(run, repo).stat().st_size,
                      fresh=fresh)
        results.merge_jsonl(Path(out) / 'index.jsonl', [repo], [record])
        log(f'{repo}: codecite {cc_s} s, codegraph {cg_s} s')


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


def validate(run, data, repos, binary, out=RESULTS):
    """Check every question against its class rule in the prepared trees; record the counts in
    `out`/questions-check.json (these repositories' rows only). Returns the failures."""
    checks, failures = [], []
    for repo in repos:
        entry = data['repos'][repo]
        tree = tree_dir(run, repo)
        if not tree.is_dir():
            raise BenchError(f'{tree} is missing; run prepare first')
        for q in entry['questions']:
            counts = grep_counts(tree, q['text'])
            if entry['source'] == 'history' and q['class'] in SYMBOL_CLASSES:
                counts.update(def_counts(run, binary, repo, q['text']))
            error = validate_question(q['class'], counts, frozen=entry['source'] == 'local')
            checks.append(dict(repo=repo, id=q['id'], text=q['text'], error=error,
                               **{'class': q['class']}, **counts))
            if error:
                failures.append(f"{repo} {q['id']} ({q['class']}, {q['text']}): {error}")
    results.merge_json_list(Path(out) / 'questions-check.json', repos, checks)
    return failures


# Measuring.
def pairs(questions, state):
    """Every (question, tool) call one round of `state` makes, in question then tool order."""
    probe = dict(rg='rg', git='git', binary='codecite', codegraph='codegraph', corpus='c',
                 tree='t')
    build = hot_request if state == 'hot' else argv
    return [(q, tool) for q in questions for tool in TOOLS if build(tool, q, probe) is not None]


def round_order(calls, repo, state, rnd):
    """The round's calls shuffled with a fixed seed, so a load swing doesn't land on one tool."""
    shuffled = list(calls)
    random.Random(f'{repo}/{state}/{rnd}').shuffle(shuffled)
    return shuffled


def tree_files(tree):
    """Every regular file in the work tree, .git/ and .codegraph/ included; symlinks skipped."""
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


def run_call(cmd, cwd, env, evict):
    """One timed call: wall milliseconds around the whole process, start included."""
    if evict is not None:
        evict()
    start = time.monotonic()
    result = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True)
    ms = (time.monotonic() - start) * 1000
    return dict(ms=round(ms, 3), bytes=len(result.stdout), lines=result.stdout.count(b'\n'),
                exit=result.returncode, stderr=result.stderr.decode(errors='replace').strip())


def versions(tools):
    def first_line(cmd):
        result = subprocess.run(cmd, capture_output=True, text=True)
        lines = (result.stdout or result.stderr).strip().splitlines()
        return lines[0] if lines else f'(no version output, exit {result.returncode})'
    return dict(rg=first_line([tools['rg'], '--version']),
                git=first_line([tools['git'], '--version']),
                codecite=first_line([tools['binary'], '--version']),
                codegraph=first_line([tools['codegraph'], '--version']))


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


def measure_state(repo, state, rounds, work, ctx, run, emit):
    """One state's untimed round 0 and `rounds` timed rounds; `emit` takes each row."""
    tree = ctx['tree']
    sessions = {}
    runtimes = {}
    # The tree's own files once; .codegraph/ per call, since CodeGraph may add files (its WAL)
    # after a round starts.
    files = [p for p in tree_files(tree) if '.codegraph' not in p.relative_to(tree).parts[:1]] \
        if state == 'cold' else []
    try:
        if state == 'hot':
            for server in sorted({HOT_TOOLS[tool][0] for _q, tool in work}):
                env = codecite_env(run) if server == 'codecite' else codegraph_env(run)
                stderr = Path(run) / 'logs' / f'{repo}-{server}-mcp.log'
                sessions[server] = mcp.Session(server_argv(server, ctx), cwd=tree, env=env,
                                               stderr=stderr)
        for rnd in range(rounds + 1):
            log(f'{repo}: {state} round {rnd}/{rounds}')
            for q, tool in round_order(work, repo, state, rnd):
                row = dict(repo=repo, id=q['id'], tool=tool, state=state, round=rnd,
                           **{'class': q['class']})
                if state == 'hot':
                    server, name, arguments = hot_request(tool, q, ctx)
                    response, size, ms = sessions[server].call_tool(name, arguments)
                    error = hot_error(tool, q['class'], response)
                    is_error = bool(response.get('result', {}).get('isError'))
                    row.update(ms=round(ms, 3), bytes=size, lines=None, exit=None,
                               is_error=is_error)
                else:
                    evict = None
                    if state == 'cold':
                        if tool not in runtimes:
                            runtimes[tool] = runtime_files(argv(tool, q, ctx)[0])
                        evict = lambda tool=tool: evict_files(  # noqa: E731
                            files + list(tree_files(tree / '.codegraph'))
                            + db_files(db_path(run, repo)) + runtimes[tool])
                    got = run_call(argv(tool, q, ctx), tree, env_for(tool, run), evict)
                    error = call_error(tool, q['class'], got['exit'], got.pop('stderr'))
                    row.update(got)
                if error:
                    raise BenchError(f"{repo} {q['id']} {tool} {state}: {error}")
                emit(row)
    finally:
        for session in sessions.values():
            session.close()


def measure(run, data, repos, tools, rounds, states, out=RESULTS, wait=None):
    """Time every tool on every question for each repository, then merge that repository's
    calls and metadata into `out`. A repository's calls file is replaced only after all its
    states finish, keeping the states not measured now."""
    for repo in repos:
        entry = data['repos'][repo]
        tree = tree_dir(run, repo)
        if not tree.is_dir():
            raise BenchError(f'{tree} is missing; run prepare first')
        ctx = dict(tools, corpus=repo, tree=tree)
        quiet_record = wait() if wait else None
        load_before = os.getloadavg()
        rows = []
        for state in states:
            work = pairs(entry['questions'], state)
            measure_state(repo, state, rounds[repo][state], work, ctx, run, rows.append)
        results.replace_calls(Path(out), repo, states, rows)
        meta = dict(commit=entry['commit'], measured_at=datetime.now(UTC).isoformat(
            timespec='seconds'), load_before=load_before, load_after=os.getloadavg(),
            rounds={s: rounds[repo][s] for s in states}, versions=versions(tools),
            machine=machine(), quiet=quiet_record)
        results.merge_metadata(Path(out) / 'metadata.json', repo, meta, states)


def rounds_for(repo, warm, hot, cold, linux_cold):
    """Timed rounds per state. Linux's cold rounds evict ~90k files per call: fewer of them."""
    return dict(warm=warm, hot=hot, cold=linux_cold if repo == 'linux' else cold)


def quiet_waiter(max_load, seconds, timeout, allow_busy=False):
    """A wait() for `measure`, or None when waiting is off. A machine that never goes quiet
    stops the run, so busy numbers never reach the results, unless `allow_busy`."""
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
