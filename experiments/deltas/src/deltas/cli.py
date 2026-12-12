"""deltas: how each code-search tool handles a repository changing under it (#444).

    uv run deltas derive | run | score | docs
"""

import os
import subprocess
import tomllib
from pathlib import Path

import click
from side_by_side import run as sbs
from side_by_side import tools
from side_by_side.cli import detach_process

from deltas import docs, labels, score
from deltas import run as rn

SMALL = ('blind-peer-review', 'codecite', 'identity-model', 'identity-stack',
         'terraform-provider-descope')
LARGE = tuple(rn.LARGE)
PINS = {'keycloak': 'd0284ffeb094f3b1e8b2c5a528d2d1c6314a33b1'}
OUT = click.option(
    '--results', 'out', type=click.Path(file_okay=False, path_type=Path, resolve_path=True),
    default=rn.RESULTS, show_default='experiments/deltas/results',
    help='Where results are written.')


def pin_of(repo):
    if repo in PINS:
        return PINS[repo]
    manifest = labels.REPO_ROOT / 'evals' / 'history' / repo / 'manifest.toml'
    return tomllib.loads(manifest.read_text())['source'][0]['commit']


@click.group(help=__doc__)
def main():
    pass


@main.command(help='Derive each repository\'s deltas and the questions each changed, and '
              'write labels.json.')
@click.option('--repo', 'repos', multiple=True, type=click.Choice(SMALL + LARGE),
              help='A repository (repeatable). Default: the five small ones.')
@click.option('--run-dir', type=click.Path(file_okay=False, path_type=Path, resolve_path=True),
              default=rn.default_run_dir, show_default='$XDG_CACHE_HOME/deltas',
              help='Where the scratch clones live (labels/<repo>).')
@click.option('--commits', default=labels.COMMITS, show_default=True)
@click.option('--check', is_flag=True,
              help='Write nothing; fail if labels.json differs from a fresh derivation.')
def derive(repos, run_dir, commits, check):
    repos = list(repos) or list(SMALL)
    committed = labels.read()
    derived = {}
    for repo in repos:
        scratch = sbs.own_run_dir(run_dir) / 'labels' / repo
        pin = pin_of(repo)
        if not scratch.exists():
            scratch.parent.mkdir(parents=True, exist_ok=True)
            source = rn.source_of(repo)
            labels.git(scratch.parent, 'clone', '-q', '--no-checkout', '--filter=blob:none',
                       source, str(scratch))
        # The tip is fixed once recorded, so a later push upstream changes nothing.
        tip = committed.get(repo, {}).get('tip') or \
            labels.git(scratch, 'rev-parse', 'origin/HEAD').strip()
        derived[repo] = labels.derive_repo(scratch, repo, pin, tip, commits=commits)
        n = len(labels.questions(derived[repo]))
        click.echo(f'{repo}: {len(derived[repo]["deltas"])} deltas, {n} questions')
        if not check:
            labels.write({repo: derived[repo]})
    if check:
        stale = [r for r in repos if committed.get(r) != derived[r]]
        if stale:
            raise click.ClickException(f'labels.json is stale for {", ".join(stale)}')
        click.echo('labels.json is up to date')
        return
    click.echo(f'wrote {labels.LABELS}')


@main.command('run', help='Index each tool at the pin, replay every delta (ask, update, ask '
              'again), then time searches on the updated index and on a fresh one.')
@click.option('--run-dir', type=click.Path(file_okay=False, path_type=Path, resolve_path=True),
              default=rn.default_run_dir, show_default='$XDG_CACHE_HOME/deltas')
@click.option('--binary', type=click.Path(dir_okay=False, path_type=Path, resolve_path=True),
              default=sbs.DEFAULT_BINARY, show_default='target/release/codecite',
              help='The codecite binary.')
@OUT
@click.option('--repo', 'repos', multiple=True, type=click.Choice(SMALL + LARGE),
              help='A repository (repeatable). Default: the five small ones.')
@click.option('--tool', 'tool_names', multiple=True, type=click.Choice(list(tools.ADAPTERS)),
              help='A tool (repeatable; default all).')
@click.option('--rounds', default=2, show_default=True,
              help='Timed warm rounds of the search-speed questions; 0 skips search speed '
              '(a correctness-only run).')
@click.option('--index-budget', default=rn.INDEX_BUDGET, show_default=True,
              help='Seconds a first index may take before the tool is not practical here.')
@click.option('--update-budget', default=rn.UPDATE_BUDGET, show_default=True,
              help='Seconds an update may take before the tool is not practical here.')
@click.option('--call-timeout', default=rn.CALL_TIMEOUT, show_default=True)
@click.option('--after-unit', default=None,
              help='A systemd user unit (another timed run) to wait out before each '
              'repository.')
@click.option('--quiet-load', default=3.0, show_default=True)
@click.option('--quiet-seconds', default=180, show_default=True,
              help='How long the machine must stay quiet before each repository; 0 skips.')
@click.option('--quiet-timeout', default=4 * 3600, show_default=True)
@click.option('--allow-busy', is_flag=True, help='Measure anyway when the wait times out.')
@click.option('--detach', is_flag=True,
              help='Run in the background in a new session, logging to RUN_DIR/run.log.')
def run_command(run_dir, binary, out, repos, tool_names, rounds, index_budget, update_budget,
                call_timeout, after_unit, quiet_load, quiet_seconds, quiet_timeout, allow_busy,
                detach):
    repos = list(repos) or list(SMALL)
    tool_names = list(tool_names) or list(tools.ADAPTERS)
    if not os.access(binary, os.X_OK):
        raise click.ClickException(f'missing {binary}; cargo build --release --locked '
                                   '-p codecite, or pass --binary')
    try:
        sbs.own_run_dir(run_dir)
    except sbs.RunError as error:
        raise click.ClickException(str(error)) from error
    if detach:
        log_path = run_dir / 'run.log'
        pid = detach_process(log_path)
        if pid == 0:
            raise click.ClickException(f'the detached run did not start; see {log_path}')
        if pid is not None:
            click.echo(f'deltas run detached: pid {pid}, log {log_path}')
            return
    programs = tools.resolve_programs(overrides=dict(codecite=str(binary)), extra=sbs.EXTRA_BIN)
    wait = sbs.quiet_waiter(quiet_load, quiet_seconds, quiet_timeout, allow_busy)
    try:
        rn.run(run_dir, repos, tool_names, rounds, out=out, programs=programs, wait=wait,
               index_budget=index_budget, update_budget=update_budget, timeout=call_timeout,
               after_unit=after_unit)
        rn.log(f'wrote {score.write(out)}')
        rn.log('deltas run finished')
    except (sbs.RunError, labels.LabelError, subprocess.CalledProcessError, KeyError) as error:
        sbs.eprint(f'deltas run failed: {error}')
        raise SystemExit(1) from error


@main.command('score', help='Write results/summary.md from the rows.')
@OUT
def score_command(out):
    click.echo(f'wrote {score.write(out)}')


@main.command('docs', help='Write the deltas section of docs/how-it-works.md between its '
              'deltas markers.')
@OUT
@click.option('--page', type=click.Path(dir_okay=False, path_type=Path),
              default=labels.REPO_ROOT / 'docs' / 'how-it-works.md',
              show_default='docs/how-it-works.md')
@click.option('--check', is_flag=True, help='Write nothing; fail if the page is out of date.')
def docs_command(out, page, check):
    try:
        old = page.read_text()
        new = docs.splice(old, docs.section(out))
    except (docs.DocsError, OSError) as error:
        raise click.ClickException(str(error)) from error
    if check:
        if new != old:
            raise click.ClickException(f'{page} is out of date; run `uv run deltas docs`')
        click.echo(f'{page} is up to date')
        return
    page.write_text(new)
    click.echo(f'wrote {page}')
