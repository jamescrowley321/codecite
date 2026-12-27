"""search-speed: time codecite against the tools people reach for, on a fixed plan, and score
each tool's answers in a pass of its own (#335, #427, #496).

    uv run search-speed run [--full] | score [--set work] | compare | prepare | label | validate
        | docs

`run` is the search benchmark: five tools, a fixed plan, inside 5 minutes (30 with `--full`),
on indexes it never builds. `score` is the correctness pass. `compare` sets two codecite
binaries against each other. `prepare` is the index benchmark: it builds and times each index.
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path

import click
from side_by_side import run as side_run

from search_speed import bench, compare, docs, labels, mcp, results, score, work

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
    help='Where results go: one directory per plan, and one for the score pass.')
REPO = click.option('--repo', 'repos', multiple=True, type=click.Choice(bench.REPOS),
                    help='A repository (repeatable; default all).')

# What a command can fail with besides a bug: a reported error (ours or side-by-side's, such
# as a tree that won't settle), a git command, an MCP server or its reply, or the file system
# (a missing or unreadable file, a full disk; the message names the path). Each becomes one
# error line instead of a traceback; a KeyError, a bug, keeps its.
FAILURES = (bench.BenchError, side_run.RunError, subprocess.CalledProcessError, mcp.McpError,
            json.JSONDecodeError, labels.LabelError, docs.DocsError, OSError)


def fail(error):
    raise click.ClickException(str(error)) from error


@click.group(help=__doc__)
def main():
    pass


def do_validate(run_dir, binary, out):
    bench.check_binary(binary)
    failures = bench.validate(run_dir, bench.load_questions(), list(bench.REPOS), binary,
                              out=out)
    for failure in failures:
        bench.eprint(failure)
    if failures:
        raise bench.BenchError(f'{len(failures)} question(s) fail their class rule or label')
    bench.log('every question holds its class rule and its label')


@main.command(help="The index benchmark: work trees and each tool's index, built from scratch, "
              'timed and sized. `run` and `score` use what this builds and build nothing.')
@RUN_DIR
@BINARY
@OUT
@REPO
@click.option('--tool', 'tool_names', multiple=True, type=click.Choice(bench.TOOLS),
              help='A tool to index (repeatable; default all five).')
@click.option('--index/--no-index', default=True, show_default=True,
              help='Index with every tool, or only make the work trees.')
@click.option('--index-timeout', type=click.IntRange(min=1), default=600, show_default=True,
              help='Kill an index build after this many seconds; prepare stops there.')
@click.option('--index-memory', type=click.IntRange(min=1), default=16, show_default=True,
              help='Kill an index build that takes more than this many GB of memory; prepare '
                   'stops there.')
def prepare(run_dir, binary, out, repos, tool_names, index, index_timeout, index_memory):
    try:
        bench.own_run_dir(run_dir)
        programs = bench.resolve_tools(binary) if index else None
        bench.prepare(run_dir, bench.load_questions(), list(repos) or list(bench.REPOS),
                      out=out, programs=programs, index=index,
                      tool_names=list(tool_names) or None, index_timeout=index_timeout,
                      index_memory=index_memory << 30)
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


@main.command(help='Check every question against its class rule and its label in the '
              'prepared trees.')
@RUN_DIR
@BINARY
@OUT
def validate(run_dir, binary, out):
    try:
        do_validate(run_dir, binary, out)
    except FAILURES as error:
        fail(error)


@main.command('score', help='The correctness pass: one call per tool and question, each tool '
              'printing in a fixed order, scored by the rank of the first answer file. '
              'Nothing is timed, and a second run writes the same files.')
@RUN_DIR
@BINARY
@OUT
@click.option('--set', 'which', type=click.Choice(['lookup', 'work']), default='lookup',
              show_default=True,
              help='The questions to score: `lookup`, the symbols and natural-language '
                   'questions of questions.json on eight repositories, or `work`, the 30 '
                   'questions shaped like real work on Keycloak (work/), each scored with its '
                   "job's metric.")
def score_command(run_dir, binary, out, which):
    try:
        if which == 'work':
            path = work.score(run_dir, bench.resolve_tools(binary), out)
        else:
            do_validate(run_dir, binary, out)
            path = score.score(run_dir, bench.load_questions(), list(bench.REPOS),
                               bench.resolve_tools(binary), out=out)
    except FAILURES as error:
        fail(error)
    click.echo(f'wrote {path}')


@main.command('work-label', help="Write each work question's label again from the files its "
              'commit changed, read in a clone that holds the history after the pin. A label '
              'marked `hand` is kept.')
@click.option('--clone', type=click.Path(exists=True, file_okay=False, path_type=Path),
              required=True, help='A clone of the repository with the commits after the pin.')
def work_label(clone):
    try:
        changed = work.write_labels(clone)
    except FAILURES as error:
        fail(error)
    click.echo(f"wrote {work.QUESTIONS}; {len(changed)} label(s) changed"
               + (f": {', '.join(changed)}" if changed else ''))


@main.command(help="Write each committed run's summary.md again from its calls.")
@OUT
def summarize(out):
    try:
        for plan in results.PLANS:
            if (out / plan / 'calls.jsonl').exists():
                click.echo(f'wrote {results.write_summary(out / plan)}')
        if (out / 'score' / 'score.jsonl').exists():
            click.echo(f"wrote {score.write_summary(out / 'score')}")
        if (out / 'work' / 'score.jsonl').exists():
            click.echo(f"wrote {work.write_summary(out / 'work')}")
    except FAILURES as error:
        fail(error)


@main.command('docs', help="Write the performance section of docs/comparison.md from the "
              "results, between its search-speed markers, and the landing page's numbers.")
@OUT
@click.option('--page', type=click.Path(dir_okay=False, path_type=Path),
              default=bench.REPO_ROOT / 'docs' / 'comparison.md',
              show_default='docs/comparison.md', help='The page holding the markers.')
@click.option('--site', type=click.Path(dir_okay=False, path_type=Path),
              default=bench.REPO_ROOT / 'website' / 'src' / 'data' / 'search-speed.json',
              show_default='website/src/data/search-speed.json',
              help="The landing page's numbers: each tool's medians, warm and cold.")
@click.option('--check', is_flag=True, help='Write nothing; fail if either file is out of date.')
def docs_command(out, page, site, check):
    try:
        old = page.read_text()
        files = [(page, old, docs.splice(old, docs.section(out))),
                 (site, site.read_text() if site.is_file() else None, docs.site(out))]
    except FAILURES as error:
        fail(error)
    if check:
        stale = [str(path) for path, was, now in files if was != now]
        if stale:
            raise click.ClickException(f"{', '.join(stale)} out of date; run `uv run "
                                       'search-speed docs`')
        for path, _was, _now in files:
            click.echo(f'{path} is up to date')
        return
    # Both or neither: each is written beside its destination first, so a path that can't be
    # written stops the command before either file changes.
    drafts = [path.with_name(f'.{path.name}.new') for path, _was, _now in files]
    try:
        for draft, (_path, _was, now) in zip(drafts, files, strict=True):
            draft.write_text(now)
        for draft, (path, _was, _now) in zip(drafts, files, strict=True):
            os.replace(draft, path)
    except OSError as error:
        for draft in drafts:
            draft.unlink(missing_ok=True)
        fail(error)
    for path, _was, _now in files:
        click.echo(f'wrote {path}')


EXISTING_BINARY = dict(type=click.Path(exists=True, dir_okay=False, path_type=Path,
                                       resolve_path=True), required=True)


@main.command('compare', help='The quick tier: time two codecite binaries interleaved, call '
              'by call, on codecite\'s own commands, and report what got faster, slower or '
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
    meta = results.read_json(path.parent / 'metadata.json', {})
    problems = []
    if few := meta.get('too_few_pairs'):
        problems.append(f"no verdict on {len(few)} line(s), too few pairs: {', '.join(few)}; "
                        'run more rounds or more repositories')
    if broken := meta.get('no_pairs'):
        problems.append(f'no verdict on {len(broken)} line(s), no call worked with both '
                        f"binaries: {', '.join(broken)}; see each error in "
                        f"{path.parent / 'calls.jsonl'}")
    if left := meta.get('unmeasured'):
        problems.append('over budget, not measured: '
                        + ', '.join(f'{repo} {state}' for repo, state in left))
    if problems:
        raise click.ClickException('\n'.join(problems))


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


@main.command(help='The search benchmark: the 5-minute plan (one small repository, Keycloak '
              'and Kubernetes, warm), or with --full the 30-minute plan (Linux, cold and the '
              'server state too). The plan is fixed. A run that passes its limit stops and '
              'exits 1, naming the step it was in. It builds no index: `prepare` does.')
@RUN_DIR
@BINARY
@OUT
@click.option('--full', is_flag=True, help='The 30-minute plan.')
@click.option('--seed', type=click.IntRange(min=0),
              help="The seed of the tools' starting order [default: drawn fresh and recorded].")
@click.option('--detach', is_flag=True,
              help='Run in the background, in a new session, logging to RUN_DIR/run.log.')
def run(run_dir, binary, out, full, seed, detach):
    plan = bench.FULL if full else bench.QUICK
    # Everything from here on counts against the limit.
    limit = bench.Limit(plan.limit)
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
        bench.log(f'search-speed run: the {plan.name} plan, {plan.limit} s limit')
        path = bench.run_plan(run_dir, bench.load_questions(), plan,
                              bench.resolve_tools(binary), limit, out=out, seed=seed)
        bench.log(f'wrote {path}')
        bench.log(f'search-speed run finished in {limit.used():.0f} s of its {plan.limit} s')
    except FAILURES as error:
        bench.eprint(f'search-speed run failed: {error}')
        raise SystemExit(1) from error
