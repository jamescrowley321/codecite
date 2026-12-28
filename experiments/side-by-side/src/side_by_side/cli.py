"""side-by-side: the same question to codecite and other code-search tools, scored (#440).

    uv run side-by-side keywords | run | score | transcripts | docs
"""

import json
import os
import subprocess
import sys
from pathlib import Path

import click

from side_by_side import docs, run, score, tools, transcripts
from side_by_side import questions as qs

OUT = click.option(
    '--results', 'out', type=click.Path(file_okay=False, path_type=Path, resolve_path=True),
    default=run.RESULTS, show_default='experiments/side-by-side/results',
    help='Where results are written, per repository.')


@click.group(help=__doc__)
def main():
    pass


@main.command(help='Extract every question\'s grep keywords by the rule in keywords.py and '
              'write keywords.json.')
@click.option('--check', is_flag=True, help='Write nothing; fail if keywords.json is stale.')
def keywords(check):
    table = qs.extract_keywords(qs.raw_questions())
    text = json.dumps(table, indent=1, ensure_ascii=False) + '\n'
    if check:
        if not qs.KEYWORDS.exists() or qs.KEYWORDS.read_text(encoding='utf-8') != text:
            raise click.ClickException('keywords.json is stale; run `side-by-side keywords`')
        click.echo('keywords.json is up to date')
        return
    qs.KEYWORDS.write_text(text, encoding='utf-8')
    click.echo(f'wrote {qs.KEYWORDS} ({len(table)} questions)')


def detach_process(log_path):
    """Double-fork into a new session with output appended to `log_path`. Returns the
    detached pid in the caller and None in the detached process."""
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


@main.command('run', help='Prepare trees and indexes, then run every question through every '
              'tool: a scored round 0 and timed warm rounds. Writes calls, index times, '
              'metadata and the scorecard.')
@click.option('--run-dir', type=click.Path(file_okay=False, path_type=Path, resolve_path=True),
              default=run.default_run_dir, show_default='$XDG_CACHE_HOME/side-by-side',
              help='Work trees and every tool\'s state.')
@click.option('--binary', type=click.Path(dir_okay=False, path_type=Path, resolve_path=True),
              default=run.DEFAULT_BINARY, show_default='target/release/codecite',
              help='The codecite binary.')
@OUT
@click.option('--repo', 'repos', multiple=True, type=click.Choice(qs.REPOS),
              help='A repository (repeatable). Default: the five small ones.')
@click.option('--large', is_flag=True, help='The five generic repositories instead.')
@click.option('--tool', 'tool_names', multiple=True, type=click.Choice(list(tools.ADAPTERS)),
              help='A tool (repeatable; default all).')
@click.option('--set', 'sets', multiple=True, type=click.Choice(qs.SETS),
              help='A question set (repeatable; default all).')
@click.option('--rounds', type=click.IntRange(min=0), default=2, show_default=True,
              help='Timed warm rounds.')
@click.option('--timed-questions', type=click.IntRange(min=0), default=20,
              show_default=True,
              help='Questions per set and repository that are timed; 0 times all.')
@click.option('--index-timeout', type=click.IntRange(min=1), default=None,
              help='Seconds one tool may take to index one repository; past it the tool is '
              'recorded as not run there. Default: no cap, every tool runs to completion.')
@click.option('--call-timeout', type=click.IntRange(min=1), default=None,
              help='Seconds one call may take before it is killed and scored as a failure. '
              'Default: no cap.')
@click.option('--fresh/--reuse', default=True, show_default=True,
              help='Delete each tool\'s index before building it, so index time, CPU and '
              'memory are a full build\'s; or let tools update what is there.')
@click.option('--index/--no-index', default=True, show_default=True,
              help='Build every tool\'s index first, or reuse the run directory\'s.')
@click.option('--quiet-load', default=3.0, show_default=True)
@click.option('--quiet-seconds', default=180, show_default=True,
              help='How long the machine must stay quiet before each repository; 0 skips.')
@click.option('--quiet-timeout', default=4 * 3600, show_default=True)
@click.option('--allow-busy', is_flag=True, help='Measure anyway when the wait times out.')
@click.option('--detach', is_flag=True,
              help='Run in the background in a new session, logging to RUN_DIR/run.log.')
def run_command(run_dir, binary, out, repos, large, tool_names, sets, rounds, timed_questions,
                index_timeout, call_timeout, fresh, index,
                quiet_load, quiet_seconds, quiet_timeout, allow_busy, detach):
    repos = list(repos) or list(qs.LARGE if large else qs.SMALL)
    tool_names = list(tool_names) or list(tools.ADAPTERS)
    if not os.access(binary, os.X_OK):
        raise click.ClickException(f'missing {binary}; cargo build --release --locked '
                                   '-p codecite')
    try:
        run.own_run_dir(run_dir)
    except run.RunError as error:
        raise click.ClickException(str(error)) from error
    if detach:
        log_path = run_dir / 'run.log'
        pid = detach_process(log_path)
        if pid == 0:
            raise click.ClickException(f'the detached run did not start; see {log_path}')
        if pid is not None:
            click.echo(f'side-by-side run detached: pid {pid}, log {log_path}')
            return
    programs = tools.resolve_programs(overrides=dict(codecite=str(binary)), extra=run.EXTRA_BIN)
    wait = run.quiet_waiter(quiet_load, quiet_seconds, quiet_timeout, allow_busy)
    try:
        run.run(run_dir, repos, tool_names, rounds, out=out, programs=programs, wait=wait,
                index=index, sets=list(sets) or None,
                timed_questions=timed_questions or None, index_timeout=index_timeout,
                call_timeout=call_timeout, fresh=fresh)
        run.log(f'wrote {score.write(out)}')
        run.log('side-by-side run finished')
    except (run.RunError, subprocess.CalledProcessError, KeyError) as error:
        run.eprint(f'side-by-side run failed: {error}')
        raise SystemExit(1) from error


@main.command('score', help='Write results/scorecard.md from the calls.')
@OUT
def score_command(out):
    click.echo(f'wrote {score.write(out)}')


@main.command('transcripts', help='Write results/transcripts.md: each tool\'s exact command '
              'and first lines on a few representative questions.')
@OUT
@click.option('--id', 'ids', multiple=True, help='A question id to show (repeatable); '
              'default: picked by the rule in transcripts.py.')
def transcripts_command(out, ids):
    click.echo(f'wrote {transcripts.write(out, list(ids) or None)}')


@main.command('docs', help='Write the side-by-side section of docs/comparison.md from the '
              'results, between its side-by-side markers; with --readme, the README\'s '
              'comparison table instead.')
@OUT
@click.option('--readme', is_flag=True, help='Write the README\'s comparison table instead.')
@click.option('--page', type=click.Path(dir_okay=False, path_type=Path), default=None,
              show_default='docs/comparison.md, or README.md with --readme')
@click.option('--check', is_flag=True, help='Write nothing; fail if the page is out of date.')
def docs_command(out, readme, page, check):
    page = page or qs.REPO_ROOT / ('README.md' if readme else 'docs/comparison.md')
    try:
        old = page.read_text(encoding='utf-8')
        new = docs.splice(old, docs.readme(out), docs.README_BEGIN, docs.README_END) \
            if readme else docs.splice(old, docs.section(out))
    except (docs.DocsError, OSError) as error:
        raise click.ClickException(str(error)) from error
    if check:
        if new != old:
            command = 'uv run side-by-side docs' + (' --readme' if readme else '')
            raise click.ClickException(f'{page} is out of date; run `{command}`')
        click.echo(f'{page} is up to date')
        return
    page.write_text(new, encoding='utf-8')
    click.echo(f'wrote {page}')
