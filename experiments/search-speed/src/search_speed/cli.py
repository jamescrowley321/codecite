"""search-speed: time codecite and the code-search tools an agent might reach for instead, and
check each call for the labelled answer (#335, #427).

    uv run search-speed prepare | label | validate | measure | summarize | run | compare

`run` is the search benchmark: lookups only, inside a time limit, on indexes it reuses.
`prepare` is the index benchmark: it builds and times every index.
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path

import click
from side_by_side import run as side_run

from search_speed import bench, compare, docs, labels, mcp, results

RUN_DIR = click.option(
    '--run-dir', type=click.Path(file_okay=False, path_type=Path, resolve_path=True),
    default=bench.default_run_dir, show_default='$XDG_CACHE_HOME/search-speed',
    help='Work trees, manifests and indexes.')
BINARY = click.option(
    '--binary', type=click.Path(dir_okay=False, path_type=Path, resolve_path=True),
    default=bench.DEFAULT_BINARY, show_default='target/release/codecite',
    help='The codecite binary.')
OUT = click.option(
    '--results', 'out', type=click.Path(file_okay=False, path_type=Path, resolve_path=True),
    default=bench.RESULTS, show_default='experiments/search-speed/results',
    help='Where results merge, per repository.')
REPO = click.option('--repo', 'repos', multiple=True, type=click.Choice(bench.REPOS),
                    help='A repository to run (repeatable; default all).')
TOOL = click.option('--tool', 'tool_names', multiple=True, type=click.Choice(bench.TOOLS),
                    help='A tool to index and time (repeatable; default every installed one). '
                         "Results keep the other tools' rows.")
ROUNDS = [
    click.option('--time-limit', type=click.IntRange(min=1), default=1800, show_default=True,
                 help='Seconds the whole command may take, the quiet check and any index '
                      'rebuild counted. The time left is shared equally among the '
                      'repository-and-state steps still to run; a step stops when its share '
                      'is spent.'),
    click.option('--rounds', default=5, show_default=True,
                 help='The most timed warm rounds.'),
    click.option('--hot-rounds', default=5, show_default=True,
                 help='The most timed hot rounds.'),
    click.option('--cold-rounds', default=3, show_default=True,
                 help='The most timed cold rounds.'),
    click.option('--linux-cold-rounds', default=1, show_default=True,
                 help="The most timed cold rounds on Linux (each call evicts ~90k files)."),
    click.option('--state', 'states', multiple=True, type=click.Choice(bench.STATES),
                 help='A state to measure (repeatable; default all).'),
    click.option('--quiet-load', default=3.0, show_default=True,
                 help='Wait, once, for a 1-minute load under this before anything is timed.'),
    click.option('--quiet-seconds', default=30, show_default=True,
                 help='How long the machine must stay quiet; 0 skips the check.'),
    click.option('--quiet-timeout', default=300, show_default=True,
                 help='Give up waiting after this many seconds (or when the time limit is '
                      'spent, if sooner): the run stops.'),
    click.option('--allow-busy', is_flag=True,
                 help='Measure anyway when the wait times out (recorded as not quiet).'),
    click.option('--call-timeout', type=click.IntRange(min=1), default=60, show_default=True,
                 help='Kill a call after this many seconds; that tool stops for the state.'),
    click.option('--budget', type=click.IntRange(min=1), default=600, show_default=True,
                 help="The most seconds a tool's calls may take per repository and state "
                      "before it stops; under the time limit it stops sooner, at twice an "
                      "equal split of the step's time among its tools (codecite, rg and git "
                      'grep never stop on either).'),
]
INDEX_TIMEOUT = click.option(
    '--index-timeout', type=click.IntRange(min=1), default=600, show_default=True,
    help="Kill an index build after this many seconds; that tool's calls are skipped.")
INDEX_MEMORY = click.option(
    '--index-memory', type=click.IntRange(min=1), default=16, show_default=True,
    help="Kill an index build that takes more than this many GB of memory; that tool's "
         'calls are skipped.')


def rounds_options(func):
    for option in reversed(ROUNDS):
        func = option(func)
    return func


# What a run can fail with besides a bug: a reported error (ours or side-by-side's, such as a
# tree that won't settle), a git command, an MCP server or its reply, or the file system (a
# missing or unreadable file, a full disk; the message names the path). Each becomes one error
# line instead of a traceback; a KeyError, a bug, keeps its.
FAILURES = (bench.BenchError, side_run.RunError, subprocess.CalledProcessError, mcp.McpError,
            json.JSONDecodeError, labels.LabelError, OSError)


def fail(error):
    raise click.ClickException(str(error)) from error


@click.group(help=__doc__)
def main():
    pass


def do_prepare(run_dir, binary, out, repos, index, tool_names=(), index_timeout=None,
               index_memory=None):
    bench.own_run_dir(run_dir)
    programs = bench.resolve_tools(binary) if index else None
    bench.prepare(run_dir, bench.load_questions(), repos, out=out, programs=programs,
                  index=index, tool_names=list(tool_names) or None,
                  index_timeout=index_timeout,
                  index_memory=index_memory and index_memory << 30)


def do_validate(run_dir, binary, out, repos, limit=None):
    bench.check_binary(binary)
    failures = bench.validate(run_dir, bench.load_questions(), repos, binary, out=out,
                              limit=limit)
    for failure in failures:
        bench.eprint(failure)
    if failures:
        raise bench.BenchError(f'{len(failures)} question(s) fail their class rule')
    bench.log(f'every question of {", ".join(repos)} holds its class rule')


def do_quiet(limit, quiet_load, quiet_seconds, quiet_timeout, allow_busy):
    """The run's one quiet-machine check: its record, or None when it is off. It waits no
    longer than the time limit has left."""
    wait = bench.quiet_waiter(quiet_load, quiet_seconds, min(quiet_timeout, limit.left()),
                              allow_busy)
    return wait() if wait else None


def do_indexes(run_dir, binary, out, repos, limit, tool_names=(), index_timeout=None,
               index_memory=None):
    """Work trees and indexes for a measuring run: reused where they fit, rebuilt where they
    don't. Returns {repository: {tool: why its calls are skipped}}."""
    programs = bench.resolve_tools(binary)
    return bench.ensure_indexes(run_dir, bench.load_questions(), repos, programs, out=out,
                                tool_names=list(tool_names) or None, limit=limit,
                                index_timeout=index_timeout,
                                index_memory=index_memory and index_memory << 30)


def do_measure(run_dir, binary, out, repos, limit, rounds, hot_rounds, cold_rounds,
               linux_cold_rounds, states, tool_names=(), call_timeout=None, budget=None,
               quiet=None, index_skips=None):
    """Measure inside `limit`; returns the repositories it had no time left for."""
    programs = bench.resolve_tools(binary)
    per_repo = {r: bench.rounds_for(r, rounds, hot_rounds, cold_rounds, linux_cold_rounds)
                for r in repos}
    return bench.measure(run_dir, bench.load_questions(), repos, programs, per_repo,
                         list(states) or list(bench.STATES), out=out, quiet=quiet,
                         tool_names=list(tool_names) or None, call_timeout=call_timeout,
                         budget=budget, limit=limit, index_skips=index_skips)


def unmeasured_error(unmeasured, limit):
    return bench.BenchError(
        f"the {limit.seconds} s time limit was spent before {', '.join(unmeasured)}: not "
        'measured, earlier results kept')


@main.command(help="The index benchmark: work trees and every installed tool's index, built "
              'from scratch, timed and sized. `run` reuses what this builds.')
@RUN_DIR
@BINARY
@OUT
@REPO
@TOOL
@click.option('--index/--no-index', default=True, show_default=True,
              help='Index with every tool, or only make the work trees.')
@INDEX_TIMEOUT
@INDEX_MEMORY
def prepare(run_dir, binary, out, repos, tool_names, index, index_timeout, index_memory):
    try:
        do_prepare(run_dir, binary, out, list(repos) or list(bench.REPOS), index, tool_names,
                   index_timeout, index_memory)
    except FAILURES as error:
        fail(error)


@main.command(help="Derive each one-token question's labelled answer from its pinned commit "
              'with git grep, and write labels.json.')
@REPO
@click.option('--clone-root', 'roots', multiple=True, type=(str, click.Path(file_okay=False,
              path_type=Path)), help='SOURCE DIR: where a source\'s clones are (repeatable).')
def label(repos, roots):
    repos = list(repos) or list(bench.REPOS)
    data = bench.load_questions()
    where = dict(bench.CLONE_ROOTS, **dict(roots))
    try:
        derived = labels.derive_all(data, repos, {r: bench.clone_for(r, data['repos'][r], where)
                                                  for r in repos})
    except FAILURES as error:
        fail(error)
    bad = [f'{qid}: {why}' for qid, lab in derived.items() if (why := labels.check(lab, lab))]
    for line in bad:
        bench.eprint(line)
    if bad:
        fail(bench.BenchError(f'{len(bad)} label(s) cannot be scored; labels.json not written'))
    click.echo(f'wrote {labels.write(derived, repos)}')


@main.command(help="Check every question against its class rule in the prepared trees.")
@RUN_DIR
@BINARY
@OUT
@REPO
def validate(run_dir, binary, out, repos):
    try:
        do_validate(run_dir, binary, out, list(repos) or list(bench.REPOS))
    except FAILURES as error:
        fail(error)


@main.command(help='Time and score every tool on every question, warm, hot and cold, inside '
              '--time-limit, on the indexes already in the run directory.')
@RUN_DIR
@BINARY
@OUT
@REPO
@TOOL
@rounds_options
def measure(run_dir, binary, out, repos, time_limit, quiet_load, quiet_seconds, quiet_timeout,
            allow_busy, **kwargs):
    limit = bench.Limit(time_limit)
    try:
        quiet = do_quiet(limit, quiet_load, quiet_seconds, quiet_timeout, allow_busy)
        unmeasured = do_measure(run_dir, binary, out, list(repos) or list(bench.REPOS), limit,
                                quiet=quiet, **kwargs)
        if unmeasured:
            raise unmeasured_error(unmeasured, limit)
    except FAILURES as error:
        fail(error)


@main.command(help='Write summary.md from the merged calls.')
@OUT
def summarize(out):
    click.echo(f'wrote {results.write_summary(out)}')


@main.command('docs', help="Write the performance section of docs/comparison.md from the "
              "results, between its search-speed markers.")
@OUT
@click.option('--page', type=click.Path(dir_okay=False, path_type=Path),
              default=bench.REPO_ROOT / 'docs' / 'comparison.md',
              show_default='docs/comparison.md', help='The page holding the markers.')
@click.option('--check', is_flag=True, help='Write nothing; fail if the page is out of date.')
def docs_command(out, page, check):
    try:
        old = page.read_text()
        new = docs.splice(old, docs.section(results.read_calls(out), docs.read_meta(out),
                                            results.read_index(out)))
    except (docs.DocsError, OSError) as error:
        fail(error)
    if check:
        if new != old:
            raise click.ClickException(f'{page} is out of date; run `uv run search-speed docs`')
        click.echo(f'{page} is up to date')
        return
    page.write_text(new)
    click.echo(f'wrote {page}')


EXISTING_BINARY = dict(type=click.Path(exists=True, dir_okay=False, path_type=Path,
                                       resolve_path=True), required=True)


@main.command('compare', help='The quick tier: time two codecite binaries interleaved, call '
              'by call, on codecite\'s own tools, and report what got faster, slower or '
              'changed its answer. Needs no quiet machine.')
@RUN_DIR
@click.option('--base', **EXISTING_BINARY, help='The binary to compare against.')
@click.option('--head', **EXISTING_BINARY, help='The binary under test.')
@click.option('--out', type=click.Path(file_okay=False, path_type=Path, resolve_path=True),
              help='Where calls, metadata and report.md go [default: RUN_DIR/compare/'
                   'results/<time>].')
@click.option('--repo', 'repos', multiple=True, type=click.Choice(bench.REPOS),
              help='A repository to run (repeatable). Default: the five small ones, Keycloak '
                   'and Kubernetes, cold on the small ones only.')
@click.option('--state', 'states', multiple=True, type=click.Choice(compare.STATES),
              help='A state to measure (repeatable; default warm and cold).')
@click.option('--rounds', default=5, show_default=True, type=click.IntRange(min=1),
              help='Timed warm rounds.')
@click.option('--cold-rounds', default=5, show_default=True, type=click.IntRange(min=1),
              help='Timed cold rounds.')
@click.option('--budget', default=900, show_default=True, type=click.IntRange(min=1),
              help='Seconds the whole comparison may take; what is left when it runs out is '
                   'named in the report, not measured.')
@click.option('--call-timeout', type=click.IntRange(min=1), default=60, show_default=True,
              help='Kill a call after this many seconds; it is recorded as failed.')
def compare_command(run_dir, base, head, out, repos, states, rounds, cold_rounds, budget,
                    call_timeout):
    out = out or run_dir / 'compare' / 'results' / time.strftime('%Y%m%d-%H%M%S')
    try:
        bench.own_run_dir(run_dir)
        path = compare.compare(run_dir, base, head, out, repos=list(repos) or None,
                               states=list(states) or None, rounds=rounds,
                               cold_rounds=cold_rounds, budget=budget,
                               call_timeout=call_timeout)
    except FAILURES as error:
        fail(error)
    click.echo(path.read_text())
    click.echo(f'wrote {path.parent}')


def detach_process(log_path):
    """Double-fork into a new session with stdout and stderr appended to `log_path`. Returns
    the detached process's pid in the caller, None in the detached process."""
    log_path.parent.mkdir(parents=True, exist_ok=True)
    read_end, write_end = os.pipe()
    if os.fork() > 0:
        os.close(write_end)
        pid = int(os.read(read_end, 32) or 0)
        os.close(read_end)
        return pid
    os.close(read_end)
    os.setsid()
    if os.fork() > 0:
        os._exit(0)
    os.write(write_end, str(os.getpid()).encode())
    os.close(write_end)
    log_fd = os.open(log_path, os.O_WRONLY | os.O_CREAT | os.O_APPEND, 0o600)
    null_fd = os.open(os.devnull, os.O_RDONLY)
    os.dup2(null_fd, 0)
    os.dup2(log_fd, 1)
    os.dup2(log_fd, 2)
    sys.stdout.reconfigure(line_buffering=True)
    sys.stderr.reconfigure(line_buffering=True)
    return None


@main.command(help='The search benchmark: time lookups on every repository, then summarize, '
              'all inside --time-limit. Reuses the run directory\'s indexes and rebuilds one '
              'only when it is missing or no longer fits its tool; `prepare` is the index '
              'benchmark.')
@RUN_DIR
@BINARY
@OUT
@REPO
@TOOL
@click.option('--index/--no-index', default=False, hidden=True,
              help='Gone: `run` reuses indexes (what --no-index asked for). To build and time '
                   'every index, use `prepare`.')
@INDEX_TIMEOUT
@INDEX_MEMORY
@rounds_options
@click.option('--detach', is_flag=True,
              help='Run in the background, in a new session, logging to RUN_DIR/run.log.')
def run(run_dir, binary, out, repos, tool_names, index, index_timeout, index_memory, detach,
        time_limit, quiet_load, quiet_seconds, quiet_timeout, allow_busy, **kwargs):
    if index:
        raise click.UsageError('`run` no longer builds every index: it reuses the run '
                               "directory's and rebuilds only one that is missing or no "
                               'longer fits. Build and time them all with `uv run search-speed '
                               'prepare`.')
    # Everything from here on counts against the limit.
    limit = bench.Limit(time_limit)
    repos = list(repos) or list(bench.REPOS)
    try:
        bench.own_run_dir(run_dir)
    except FAILURES as error:
        fail(error)
    if detach:
        log_path = run_dir / 'run.log'
        pid = detach_process(log_path)
        if pid == 0:
            fail(bench.BenchError(f'the detached run did not start; see {log_path}'))
        if pid is not None:
            click.echo(f'search-speed run detached: pid {pid}, log {log_path}')
            return
    try:
        bench.log(f'search-speed run: {time_limit} s time limit')
        quiet = do_quiet(limit, quiet_load, quiet_seconds, quiet_timeout, allow_busy)
        skips = do_indexes(run_dir, binary, out, repos, limit, tool_names, index_timeout,
                           index_memory)
        do_validate(run_dir, binary, out, repos, limit)
        unmeasured = do_measure(run_dir, binary, out, repos, limit, tool_names=tool_names,
                                quiet=quiet, index_skips=skips, **kwargs)
        bench.log(f'wrote {results.write_summary(out)}')
        if unmeasured:
            raise unmeasured_error(unmeasured, limit)
        bench.log(f'search-speed run finished in {limit.used():.0f} s of its {time_limit} s')
    except FAILURES as error:
        bench.eprint(f'search-speed run failed: {error}')
        raise SystemExit(1) from error
