"""Prepare work trees and every tool's index, then run every question through every tool.

A tool that is not installed, fails to index or crashes on a call is recorded and the run goes
on: one tool never sinks the others. Each repository's calls go to
results/calls-<repo>.jsonl, one line per call; round 0 is untimed and is the one scored, and
it keeps the command, the files it returned and the first lines it printed. Rounds 1..N are
timed warm: a new process per call with the page cache loaded.
"""

import json
import os
import platform
import random
import shlex
import shutil
import signal
import subprocess
import sys
import tempfile
import threading
import time
from datetime import UTC, datetime
from functools import cache
from pathlib import Path

from side_by_side import questions as qs
from side_by_side import quiet, tools

EXPERIMENT = qs.EXPERIMENT
RESULTS = EXPERIMENT / 'results'
DEFAULT_BINARY = qs.REPO_ROOT / 'target' / 'release' / 'codecite'
# Where extra programs live besides PATH: Go's and cargo's install directories.
EXTRA_BIN = (Path.home() / 'go' / 'bin', Path.home() / '.cargo' / 'bin',
             Path.home() / '.local' / 'bin')
HEAD_LINES = 12
HEAD_WIDTH = 240
KEEP_FILES = 50
# No time cap by default: every tool runs to completion, and its cost is the result.
CALL_TIMEOUT = None
INDEX_TIMEOUT = None
# How a process killed by SIGKILL exits: as wait4 reports it, and as a shell passes it on.
KILLED = (-signal.SIGKILL, 128 + signal.SIGKILL)
VERSION_TIMEOUT = 30
# Tools that answer from another tool's index: indexing either builds the base's.
SHARED = {'codecite-def': 'codecite-search', 'codegraph-explore': 'codegraph-query',
          'codecite-codegraph': 'codegraph-query'}


class RunError(Exception):
    """A step that cannot go on: the message says why."""


def log(message):
    print(f'{datetime.now().strftime("%H:%M:%S")} {message}', flush=True)


def default_run_dir():
    cache = os.environ.get('XDG_CACHE_HOME')
    base = Path(cache) if cache and Path(cache).is_absolute() else Path.home() / '.cache'
    return base / 'side-by-side'


def own_run_dir(path):
    """Create the run directory private to this user, or refuse one another user owns."""
    path = Path(path)
    path.mkdir(mode=0o700, parents=True, exist_ok=True)
    if path.stat().st_uid != os.getuid():
        raise RunError(f'{path} belongs to another user; pick another run directory')
    return path


def git(*args, cwd):
    return subprocess.run(['git', *args], cwd=cwd, check=True, capture_output=True,
                          text=True).stdout.strip()


def tree_dir(run, repo):
    return Path(run) / 'trees' / repo


def exclude(tree, entries):
    """Keep every tool's in-tree index out of git's view, and so out of rg's and codecite's."""
    path = Path(tree) / '.git' / 'info' / 'exclude'
    path.parent.mkdir(parents=True, exist_ok=True)
    have = path.read_text(encoding='utf-8').splitlines() if path.exists() else []
    missing = [e for e in entries if e not in have]
    if missing:
        with path.open('a', encoding='utf-8') as stream:
            stream.write(''.join(f'{e}\n' for e in missing))


def make_tree(run, repo):
    """A private work tree detached at the pin, sharing a local clone's objects, or cloned
    from the repository's URL when there is no local clone. Reused when already at the pin."""
    tree = tree_dir(run, repo.name)
    if not tree.exists():
        tree.parent.mkdir(parents=True, exist_ok=True)
        if repo.source.startswith(('http://', 'https://')):
            log(f'{repo.name}: cloning {repo.source}')
            git('clone', '-q', '--no-checkout', '--filter=blob:none', repo.source, str(tree),
                cwd=tree.parent)
        else:
            git('clone', '-q', '--shared', '--no-checkout', repo.source, str(tree),
                cwd=tree.parent)
        git('checkout', '-q', '--detach', repo.commit, cwd=tree)
    head = git('rev-parse', 'HEAD', cwd=tree)
    if head != repo.commit:
        raise RunError(f'{tree} is at {head}, not {repo.commit}; remove it and rerun')
    exclude(tree, sorted({w for a in tools.ADAPTERS.values() for w in a.writes}))
    return tree


def context(run, repo, programs):
    return tools.Context(tree=tree_dir(run, repo), corpus=repo, run=Path(run),
                         programs=programs)


def merge_json(path, key, value):
    path = Path(path)
    data = json.loads(path.read_text(encoding='utf-8')) if path.exists() else {}
    data[key] = value
    path.write_text(json.dumps(data, indent=1, sort_keys=True) + '\n', encoding='utf-8')


class Measured:
    """One finished process: exit code, output, wall ms, CPU ms and peak RSS."""

    def __init__(self, returncode, stdout, stderr, ms, cpu_ms, rss_kb, timed_out):
        self.returncode, self.stdout, self.stderr = returncode, stdout, stderr
        self.ms, self.cpu_ms, self.rss_kb, self.timed_out = ms, cpu_ms, rss_kb, timed_out


def measured(cmd, cwd, env, timeout=None):
    """Run `cmd` with stdin closed (rg with no path reads a piped stdin instead of the tree),
    and take its resource use from wait4: user plus system CPU of it and every descendant it
    waited for, and the peak RSS of the largest single one of them (not their sum). Past
    `timeout` seconds its whole process group is killed."""
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        start = time.monotonic()
        proc = subprocess.Popen(cmd, cwd=cwd, env=env, stdout=out, stderr=err,
                                stdin=subprocess.DEVNULL, start_new_session=True)
        fired = threading.Event()

        def kill():
            fired.set()
            try:
                os.killpg(proc.pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
        timer = threading.Timer(timeout, kill) if timeout else None
        if timer:
            timer.start()
        try:
            _pid, status, usage = os.wait4(proc.pid, 0)
        finally:
            if timer:
                timer.cancel()
        ms = (time.monotonic() - start) * 1000
        proc.returncode = os.waitstatus_to_exitcode(status)
        out.seek(0)
        err.seek(0)
        return Measured(proc.returncode, out.read(), err.read(), round(ms, 3),
                        round((usage.ru_utime + usage.ru_stime) * 1000, 1), usage.ru_maxrss,
                        fired.is_set())


def disk_bytes(paths):
    """Bytes on disk of every file under `paths` (files or directories); None if none exist."""
    total, seen = 0, False
    for path in map(Path, paths):
        if path.is_file():
            total, seen = total + path.stat().st_blocks * 512, True
        elif path.is_dir():
            seen = True
            for root, _dirs, names in os.walk(path):
                for name in names:
                    f = Path(root) / name
                    if f.is_file() and not f.is_symlink():
                        total += f.stat().st_blocks * 512
    return total if seen else None


def remove_index(ctx, adapter):
    """Delete a tool's index so the next build is from scratch. Only paths inside the tree or
    the run directory are ever removed."""
    for path in map(Path, adapter.index_paths(ctx)):
        inside = any(path.resolve().is_relative_to(Path(root).resolve())
                     for root in (ctx.tree, ctx.run))
        if not inside or path.resolve() in (Path(ctx.tree).resolve(), Path(ctx.run).resolve()):
            raise RunError(f'refusing to remove {path}: not inside the tree or run directory')
        if path.is_dir():
            shutil.rmtree(path)
        elif path.exists():
            path.unlink()


# A codecite from before #491 hashes, on every query, each file modified within 2 s of its
# index run's snapshot (`RACY_NS`, crates/codecite-core/src/freshness.rs). A tree indexed
# straight after its checkout pays that on every timed call, which no real checkout does
# (Keycloak: about 130 ms a call instead of 20), so codecite indexes only once the tree's
# newest mtime is this far behind (#461). From #491 on a query reads only HEAD and git's
# index: the closing checksum of git's index file, and the whole file only after git
# changed it (see `settle`).
RACY_SECONDS = 2.5
# The longest settle waits; a longer wait means an mtime in the future, so settle refuses it.
MAX_SETTLE_SECONDS = 2 * RACY_SECONDS


def settle(tree):
    """Make `tree` look like a checkout that has sat a while: wait until nothing outside `.git`
    was modified within RACY_SECONDS, then refresh git's index, so no later refresh moves the
    stat codecite records (which would send every query to read git's index file, or before
    #491 to git's full listing). A tree with no
    `.git` of its own (a test fixture) has no index to refresh; a git failure in one that has
    stops the run, since an unrefreshed index brings back the cost settle removes."""
    tree = Path(tree)
    newest, newest_path = 0.0, tree
    for root, dirs, files in os.walk(tree):
        if Path(root) == tree:
            dirs[:] = [d for d in dirs if d != '.git']
        for name in [*files, *dirs, '.']:
            try:
                mtime = os.lstat(Path(root) / name).st_mtime
            except FileNotFoundError:
                continue
            if mtime > newest:
                newest, newest_path = mtime, Path(root) / name
    wait = newest + RACY_SECONDS - time.time()
    if wait > MAX_SETTLE_SECONDS:
        # Clock skew or a restore that kept timestamps: waiting can't help, as the racy window
        # stays open until the clock passes that mtime.
        raise RunError(f'{newest_path} was modified {wait - RACY_SECONDS:.0f} s in the future; '
                       'touch it or fix the clock')
    if wait > 0:
        log(f'{tree.name}: waiting {wait:.1f} s for the tree to settle')
        time.sleep(wait)
    # After the wait, so git writes its index once every file is RACY_SECONDS old and no
    # entry is racily clean.
    if (tree / '.git').exists():
        # Not `git status`: it skips the write when it can't take index.lock and still exits 0.
        # update-index fails then (128); with -q a modified file doesn't fail it.
        try:
            git = subprocess.run(['git', 'update-index', '-q', '--refresh'], cwd=tree,
                                 capture_output=True)
        except OSError as error:
            raise RunError(f'{tree.name}: could not run git to refresh its index: '
                           f'{error}') from error
        if git.returncode != 0:
            # -q also silences the lock message, so name the lock when it's there.
            lock = tree / '.git' / 'index.lock'
            why = (git.stderr.decode(errors='replace').strip()
                   or (f'{lock} exists' if lock.exists() else f'exit {git.returncode}'))
            raise RunError(f'{tree.name}: git could not refresh its index: {why}')


def index_repo(ctx, names, out, timeout=INDEX_TIMEOUT, fresh=True, memory=None):
    """Build each tool's index (from scratch when `fresh`); returns {tool: None or why it can't
    run}. Wall time, CPU time, peak RSS and the index's size on disk go to out/index.json.
    codecite indexes last, after every other tool has written into the tree, so its freshness
    check sees the tree as it stays, and only once the tree has settled (`settle`). With
    `memory`, each build step runs in its own systemd
    scope holding at most that many bytes (`capped`), and one killed there counts as failed;
    where no user scope starts the builds run without the limit. Either way index.json's
    `memory_limit` says what held each build: the bytes, or null."""
    limit = memory if memory and can_cap() else None
    # Recorded with each build, so a run held to the limit can be told from one that wasn't.
    held = dict(memory_limit=limit) if memory else {}
    status, record = {}, {}
    build = set(names) | {SHARED[n] for n in names if n in SHARED}
    order = sorted(build, key=lambda n: (n.startswith('codecite'), n))
    for name in order:
        adapter = tools.ADAPTERS[name]
        try:
            steps = adapter.index_argv(ctx)
        except KeyError as error:
            status[name] = f'not installed: {error}'
            continue
        if not steps:
            continue
        cost = dict(seconds=0.0, cpu_seconds=0.0, peak_rss_kb=0)
        try:
            # Inside the try, so a tree that won't settle fails codecite's index like any
            # other index failure and keeps the records already measured.
            if name.startswith('codecite'):
                settle(ctx.tree)
            log(f'{ctx.corpus}: index {name}')
            if fresh:
                remove_index(ctx, adapter)
            for step in steps:
                got = measured(capped(step, limit), ctx.tree, adapter.env(ctx), timeout)
                cost['seconds'] += got.ms / 1000
                cost['cpu_seconds'] += got.cpu_ms / 1000
                cost['peak_rss_kb'] = max(cost['peak_rss_kb'], got.rss_kb)
                if got.timed_out:
                    raise RunError(f'did not finish in {timeout} s')
                if limit and got.returncode in KILLED:
                    raise RunError(
                        f'killed (SIGKILL) under the {limit / (1 << 30):g} GB memory limit')
                if got.returncode != 0:
                    tail = got.stderr.decode(errors='replace').strip()[-300:]
                    raise RunError(f'exit {got.returncode}: {tail}')
        except (RunError, OSError) as error:
            status[name] = f'index failed: {error}'
            record[name] = dict(error=str(error)[:300], **rounded(cost), **held)
            log(f'{ctx.corpus}: {name} index failed: {error}')
            continue
        try:
            size = disk_bytes(adapter.index_paths(ctx))
        except OSError as error:
            log(f'{ctx.corpus}: {name} index size unknown: {error}')
            size = None
        record[name] = dict(rounded(cost), bytes=size, fresh=fresh, **held)
        log(f"{ctx.corpus}: {name} indexed in {record[name]['seconds']} s, "
            f"{record[name]['cpu_seconds']} s CPU, peak RSS {cost['peak_rss_kb'] // 1024} MB, "
            f"{record[name]['bytes']} bytes")
    # Tools that share another's index fail with it.
    for name, base in SHARED.items():
        if name in names and base in status:
            status[name] = status[base]
    status = {n: why for n, why in status.items() if n in names}
    if record:
        path = Path(out) / 'index.json'
        data = json.loads(path.read_text(encoding='utf-8')) if path.exists() else {}
        data.setdefault(ctx.corpus, {}).update(record)
        path.write_text(json.dumps(data, indent=1, sort_keys=True) + '\n', encoding='utf-8')
    return status


def rounded(cost):
    return dict(seconds=round(cost['seconds'], 1), cpu_seconds=round(cost['cpu_seconds'], 1),
                peak_rss_kb=cost['peak_rss_kb'])


def query_for(q):
    return tools.Query(text=q.text, keywords=q.keywords,
                       symbol=q.text.strip() if q.symbol else None)


def display(cmd, ctx, program=None):
    """The command as an agent would type it: the program by the name it was looked up by
    (CodeGraph's resolves to an npm shim), the run directory as $RUN."""
    out = []
    for i, arg in enumerate(cmd):
        if i == 0:
            arg = program or Path(arg).name
        arg = arg.replace(str(ctx.run), '$RUN')
        out.append(arg)
    return shlex.join(out)


@cache
def can_cap():
    """Whether a systemd user scope starts here: systemd-run exists and a user manager
    answers (not so over SSH without lingering, or in most containers). Tried once."""
    runner = shutil.which('systemd-run')
    if not runner:
        return False
    try:
        got = subprocess.run([runner, '--user', '--scope', '--quiet', 'true'],
                             capture_output=True, timeout=VERSION_TIMEOUT)
    except (OSError, subprocess.TimeoutExpired):
        return False
    return got.returncode == 0


def uncappable(names):
    """{tool: why} for the tools with a memory cap when no scope can hold it: run uncapped,
    Probe has taken 24 GB and pushed the rest of the machine out, so they are not run."""
    capped_ = [n for n in names if tools.ADAPTERS[n].memory_limit]
    if not capped_ or can_cap():
        return {}
    return {n: 'not run: no systemd user scope to hold its memory cap' for n in capped_}


def capped(cmd, memory):
    """`cmd` run in its own systemd user scope with at most `memory` bytes of RAM and no swap,
    or `cmd` itself when there is no cap or no systemd-run (`uncappable` keeps a capped tool
    from running without one). Probe took 24 GB on one plain-English question and was killed
    by the kernel; in the scope it is killed at the cap and scored as a failure, and nothing
    else on the machine is pushed out."""
    runner = shutil.which('systemd-run')
    if not memory or not runner:
        return cmd
    return [runner, '--user', '--scope', '--quiet', '-p', f'MemoryMax={memory}',
            '-p', 'MemorySwapMax=0', *cmd]


def answer_at(files, answers):
    """Position, from 1, of the first answer anywhere in `files`, or None."""
    answers = set(answers)
    return next((i for i, f in enumerate(files, 1) if f in answers), None)


def local_paths(text, ctx):
    """A tool's output with the local paths out: paths in the tree made relative to it, as
    an agent at the tree's root sees them, and any other path under the run directory shown
    as $RUN, as in the command."""
    return text.replace(f'{ctx.tree}/', '').replace(str(ctx.run), '$RUN')


def call(adapter, q, ctx, timeout=CALL_TIMEOUT, keep=False):
    """One call: wall ms around the whole process, its output's size, and on a kept call the
    files it returned and its first lines."""
    cmd = adapter.argv(query_for(q), ctx)
    row = dict(repo=q.repo, set=q.set, id=q.id, tool=adapter.name)
    try:
        got = measured(capped(cmd, adapter.memory_limit), ctx.tree, adapter.env(ctx), timeout)
    except OSError as error:
        row.update(ms=None, bytes=0, exit=None, error=str(error))
        return row
    out = local_paths(got.stdout.decode(errors='replace'), ctx)
    err = local_paths(got.stderr.decode(errors='replace'), ctx)
    row.update(ms=got.ms, cpu_ms=got.cpu_ms, rss_kb=got.rss_kb, bytes=len(got.stdout),
               exit=got.returncode, error=None)
    if got.timed_out:
        row['error'] = f'timed out after {timeout} s'
        return row
    if not adapter.clean(got.returncode, err):
        row['error'] = f'exit {got.returncode}: {err.strip()[-300:]}'
    if keep:
        try:
            hits = adapter.parse(out, ctx.tree) if row['error'] is None else []
        except Exception as error:  # noqa: BLE001 - any parser error is the tool's failure
            hits = []
            row['error'] = f'unparsable output: {type(error).__name__}: {error}'
        found = tools.files(hits)
        # The first KEEP_FILES files, their count, and where the first answer sits in the
        # whole list, so a grep that lists thousands of Linux files stays a small row.
        row.update(command=display(cmd, ctx, adapter.program), files=found[:KEEP_FILES],
                   files_total=len(found), answer_at=answer_at(found, q.answers),
                   head=[line[:HEAD_WIDTH] for line in out.splitlines()[:HEAD_LINES]],
                   stderr=err.strip().splitlines()[-3:] if row['error'] else [])
    return row


def quick(cmd):
    """A short command's output, or None if it cannot start or does not finish."""
    try:
        return subprocess.run(cmd, capture_output=True, text=True, timeout=VERSION_TIMEOUT)
    except (OSError, subprocess.SubprocessError):
        return None


def models(ctx, names):
    """{tool: its embedding model and weight revisions} for the tools that report one."""
    found = {}
    for name in names:
        try:
            got = tools.ADAPTERS[name].model(ctx)
        except (OSError, ValueError) as error:
            got = dict(error=str(error)[:200])
        if got:
            found[name] = got
    return found


def record_versions(out, programs, tool_names):
    """Merge into out/versions.json the versions of the programs these tools run, keeping
    the others: a partial rerun leaves the other tools' rows, and their versions, alone."""
    path = Path(out) / 'versions.json'
    data = json.loads(path.read_text(encoding='utf-8')) if path.exists() else {}
    only = sorted({tools.ADAPTERS[t].program for t in tool_names})
    data['versions'] = {**data.get('versions', {}), **versions(programs, only=only)}
    path.write_text(json.dumps(data, indent=1, sort_keys=True) + '\n', encoding='utf-8')


def versions(programs, only=None):
    """Each installed program's version line (of `only`, or every program), by its
    adapter's `version_argv`; a program that cannot say is recorded as such and never stops
    the run."""
    ctx = tools.Context(tree=None, corpus='', run=None, programs=programs)
    found = {}
    for name in sorted(set(only or tools.PROGRAMS) - {'zoekt-index'}):
        path = programs.get(name)
        if not path:
            found[name] = None
            continue
        adapter = next((a for a in tools.ADAPTERS.values() if a.program == name), None)
        argv = adapter.version_argv(ctx) if adapter else [path, '--version']
        if argv is None:  # zoekt: no version flag, so its Go module version
            go = shutil.which('go')
            got = quick([go, 'version', '-m', path]) if go else None
            mod = [ln.split() for ln in got.stdout.splitlines()
                   if ln.strip().startswith('mod')] if got else []
            found[name] = f'{name} {mod[0][2]}' if mod else f'{name} (unknown version)'
            continue
        got = quick(argv)
        if got is None:
            found[name] = '(no version: it did not start or did not finish)'
            continue
        lines = (got.stdout or got.stderr).strip().splitlines()
        found[name] = lines[0] if lines else f'(no version output, exit {got.returncode})'
    return found


def machine():
    cpu, memory_gb = platform.processor() or platform.machine(), None
    try:
        for line in Path('/proc/cpuinfo').read_text(encoding='utf-8').splitlines():
            if line.startswith('model name'):
                cpu = line.split(':', 1)[1].strip()
                break
        for line in Path('/proc/meminfo').read_text(encoding='utf-8').splitlines():
            if line.startswith('MemTotal:'):
                memory_gb = round(int(line.split()[1]) / 1024 / 1024)
                break
    except OSError:
        pass
    return dict(cpu=cpu, threads=os.cpu_count(), memory_gb=memory_gb,
                os=f'{platform.system()} {platform.release()}')


def quiet_waiter(max_load, seconds, timeout, allow_busy=False):
    if seconds <= 0:
        return None

    def wait():
        log(f'waiting for a quiet machine: 1-minute load under {max_load} for {seconds} s')
        record = quiet.wait_quiet(max_load=max_load, seconds=seconds, timeout=timeout)
        log(f"quiet: {record['quiet']} after {record['waited_seconds']} s")
        if not record['quiet'] and not allow_busy:
            raise RunError(f"the machine never went quiet in {record['waited_seconds']} s; "
                           'rerun later, or pass --allow-busy')
        return record
    return wait


def timed_subset(questions, per_set):
    """The ids timed: up to `per_set` questions of each set, drawn with a fixed seed. Every
    question is scored; timing a sample keeps slow tools' runs to hours, not a day."""
    if per_set is None:
        return {q.id for q in questions}
    chosen = set()
    for name in sorted({q.set for q in questions}):
        ids = sorted(q.id for q in questions if q.set == name)
        chosen.update(random.Random(f'timed/{name}').sample(ids, min(per_set, len(ids))))
    return chosen


def measure_repo(ctx, questions, names, rounds, status, out, wait=None, timed_questions=None,
                 timeout=CALL_TIMEOUT, models=None):
    """Round 0 (scored, untimed) of every (question, tool), then `rounds` timed warm rounds of
    the timed questions."""
    quiet_record = wait() if wait else None
    load_before = os.getloadavg()
    work = []
    for q in questions:
        for name in names:
            adapter = tools.ADAPTERS[name]
            if status.get(name):
                continue
            if adapter.argv(query_for(q), ctx) is None:
                continue
            work.append((q, adapter))
    timed = timed_subset(questions, timed_questions)
    rows = []
    for rnd in range(rounds + 1):
        order = [w for w in work if rnd == 0 or w[0].id in timed]
        random.Random(f'{ctx.corpus}/{rnd}').shuffle(order)
        log(f'{ctx.corpus}: round {rnd}/{rounds}, {len(order)} calls')
        for i, (q, adapter) in enumerate(order, 1):
            if i % 100 == 0:
                log(f'{ctx.corpus}: round {rnd}, {i}/{len(order)} calls')
            row = call(adapter, q, ctx, timeout=timeout, keep=rnd == 0)
            row['round'] = rnd
            rows.append(row)
    path = Path(out) / f'calls-{ctx.corpus}.jsonl'
    # The tools that ran now replace their own rows for the sets run now, and so does a tool
    # whose index failed now (its old rows came from an index that is gone). A tool skipped
    # before indexing (not installed, no scope for its cap) keeps its rows.
    kept = [json.loads(line) for line in path.read_text(encoding='utf-8').splitlines()
            if line.strip()] if path.exists() else []
    ran = {q.set for q in questions}
    ran_tools = {n for n in names
                 if not status.get(n) or status[n].startswith('index failed')}
    kept = [r for r in kept if not (r['tool'] in ran_tools and r.get('set') in ran)]
    path.write_text(''.join(json.dumps(r, sort_keys=True) + '\n' for r in kept + rows),
                    encoding='utf-8')
    # The top-level fields are the latest run's; `runs` lists every run, the first included,
    # with what it ran and where, so a partial rerun never hides when the rest was measured.
    meta = dict(measured_at=datetime.now(UTC).isoformat(timespec='seconds'),
                load_before=list(load_before), load_after=list(os.getloadavg()),
                rounds=rounds, timed_questions=sorted(timed), quiet=quiet_record,
                machine=machine(),
                tools={n: status.get(n) for n in names})
    this_run = dict(tools=sorted(names), sets=sorted(ran), measured_at=meta['measured_at'],
                    machine=meta['machine'])
    meta_path = Path(out) / 'metadata.json'
    previous = json.loads(meta_path.read_text(encoding='utf-8')).get(ctx.corpus) \
        if meta_path.exists() else None
    previous = previous or {}
    meta['tools'] = {**(previous.get('tools') or {}), **meta['tools']}
    meta['runs'] = previous.get('runs', []) + [this_run]
    if models or previous.get('models'):
        meta['models'] = {**(previous.get('models') or {}), **(models or {})}
    merge_json(Path(out) / 'metadata.json', ctx.corpus, meta)
    return rows


def run(run_dir, repo_names, tool_names, rounds, out=RESULTS, programs=None, wait=None,
        index=True, sets=None, timed_questions=None, index_timeout=INDEX_TIMEOUT,
        call_timeout=CALL_TIMEOUT, fresh=True):
    run_dir = own_run_dir(run_dir)
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    programs = programs or tools.resolve_programs(extra=EXTRA_BIN)
    record_versions(out, programs, tool_names)
    known = qs.repos()
    for name in repo_names:
        repo = known[name]
        make_tree(run_dir, repo)
        ctx = context(run_dir, name, programs)
        status = {}
        for t in tool_names:
            program = tools.ADAPTERS[t].program
            if program not in programs:
                status[t] = f'not installed: {program}'
        status.update(uncappable([t for t in tool_names if not status.get(t)]))
        live = [t for t in tool_names if not status.get(t)]
        if index:
            status.update(index_repo(ctx, live, out, timeout=index_timeout, fresh=fresh))
        else:
            meta_path = out / 'metadata.json'
            previous = json.loads(meta_path.read_text(encoding='utf-8')).get(name, {}) \
                if meta_path.exists() else {}
            status.update({k: v for k, v in previous.get('tools', {}).items() if v})
        questions = qs.load(sets=sets, repos_=[name])
        log(f'{name}: {len(questions)} questions, tools {", ".join(tool_names)}')
        measure_repo(ctx, questions, tool_names, rounds, status, out, wait=wait,
                     timed_questions=timed_questions, timeout=call_timeout,
                     models=models(ctx, [t for t in tool_names if not status.get(t)]))
        log(f'{name}: done')


def eprint(message):
    print(message, file=sys.stderr, flush=True)
