"""replay-searches: score codecite on the searches eval agents really made (#424).

    uv run replay-searches fetch LOG_DIR      # the CI eval logs of the replay tasks
    uv run replay-searches extract LOG_DIR... [--out intents.jsonl]
    uv run replay-searches score [--intents intents.jsonl] [--results results]
"""

import functools
import io
import json
import os
import re
import shutil
import subprocess
import tempfile
import zipfile
from collections import Counter, defaultdict
from pathlib import Path

import click

from replay_searches import extract, report, score

HERE = Path(__file__).resolve().parents[2]
# A replay task's id, as evals/tasks/ names them; anything else never reaches a path.
TASK_ID = re.compile(r'replay-[A-Za-z0-9_-]+')
# The workflow whose artifacts hold the eval logs.
WORKFLOW = '.github/workflows/evals.yml'
# Seconds one codecite-bench run over a task's queries may take.
BENCH_TIMEOUT = 1800
REPO = HERE.parents[1]


@click.group()
def main():
    """Replay eval agents' searches through codecite, rg and a grep ranking."""


@main.command('fetch')
@click.argument('dest', type=click.Path(file_okay=False, path_type=Path))
@click.option('--repo', default='jamescrowley321/codecite', show_default=True)
@click.option('--match', default='replay', show_default=True,
              help='Download eval-logs-* artifacts whose name holds this.')
def fetch_cmd(dest, repo, match):
    """Download the CI eval workflow's log artifacts into DEST, one directory each
    (needs `gh`, logged in)."""
    jq = ('.artifacts[] | select(.expired | not) | '
          '[.id, .name, .workflow_run.id, .workflow_run.head_repository_id, '
          '.workflow_run.repository_id] | @tsv')
    listing = subprocess.run(
        ['gh', 'api', '--paginate', f'repos/{repo}/actions/artifacts?per_page=100', '--jq', jq],
        check=True, capture_output=True, text=True).stdout
    dest.mkdir(parents=True, exist_ok=True)
    got, skipped = 0, 0
    for line in listing.splitlines():
        aid, name, run_id, head_repo, base_repo = line.split('\t')
        if not name.startswith('eval-logs-') or match not in name:
            continue
        target = dest / f'{aid}-{name}'
        if target.exists():
            continue
        # Only the eval workflow's runs from this repository's own branches:
        # a fork's run could upload an artifact of the same name.
        run = json.loads(subprocess.run(
            ['gh', 'api', f'repos/{repo}/actions/runs/{run_id}'],
            check=True, capture_output=True, text=True).stdout)
        if head_repo != base_repo or not run.get('path', '').startswith(WORKFLOW):
            skipped += 1
            continue
        data = subprocess.run(['gh', 'api', f'repos/{repo}/actions/artifacts/{aid}/zip'],
                              check=True, capture_output=True).stdout
        # Extracted beside the target and renamed only once whole, so a failed
        # download leaves nothing a later run would skip as done.
        part = dest / f'.{aid}-{name}.part'
        shutil.rmtree(part, ignore_errors=True)
        part.mkdir()
        try:
            unzip(data, part, name)
        except BaseException:
            shutil.rmtree(part, ignore_errors=True)
            raise
        part.rename(target)
        got += 1
    if skipped:
        click.echo(f'{skipped} artifacts skipped: not the eval workflow on {repo}')
    click.echo(f'{got} artifacts -> {dest}')


def unzip(data, target, name):
    """Extract an artifact's zip into target, refusing any member that leaves it."""
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        for member in z.namelist():
            out = (target / member).resolve()
            if not out.is_relative_to(target.resolve()):
                raise click.ClickException(f'{name}: {member} leaves its directory')
        z.extractall(target)


@main.command('extract')
@click.argument('logs', nargs=-1, required=True,
                type=click.Path(exists=True, file_okay=False, path_type=Path))
@click.option('--out', type=click.Path(dir_okay=False, path_type=Path),
              default=HERE / 'intents.jsonl', show_default='intents.jsonl')
@click.option('--sources', type=click.Path(dir_okay=False, path_type=Path),
              default=HERE / 'sources.json', show_default='sources.json')
def extract_cmd(logs, out, sources):
    """Read every Claude Code .eval log under LOGS, write each labelled intent
    to --out and what each log held to --sources."""
    rows, held = [], []
    found = sorted((p.relative_to(d), p) for d in logs for p in d.rglob('*.eval'))
    for where, log in found:
        tally = Counter()
        for run in extract.runs(log):
            tally['samples'] += 1
            if not TASK_ID.fullmatch(run['task'] or ''):
                tally['not_replay'] += 1
                continue
            if run['calls'] is None:
                tally['no_calls'] += 1
                continue
            tally['runs'] += 1
            intents, counts = extract.intents(run['calls'])
            tally.update(counts)
            tally['intents'] += len(intents)
            for n, intent in enumerate(intents):
                rows.append(dict(log=log.name, task=run['task'], model=run['model'],
                                 arm=run['arm'], epoch=run['epoch'], n=n, **intent))
        held.append(dict(log=where.as_posix(), **tally))
    out.write_text(''.join(json.dumps(r, ensure_ascii=False) + '\n' for r in rows))
    sources.write_text(json.dumps(held, indent=1) + '\n')
    click.echo(f'{len(rows)} intents from {sum(h.get("runs", 0) for h in held)} runs '
               f'in {len(held)} logs -> {out}')


def git(*args, **kw):
    return subprocess.run(['git', *args], check=True, capture_output=True, **kw)


def codecite_bench(queries, *, task, bin_dir, qfile, corpus, clone, base, env):
    """Ranks from codecite-bench for codecite and the grep ranking, by query id."""
    qfile.write_text(score.queries_toml(corpus, queries))
    ranks = {}
    for engine, extra in (('codecite', ['--codecite', bin_dir / 'codecite']),
                          ('grep', ['--grep', clone, '--commit', base])):
        try:
            out = subprocess.run(
                [bin_dir / 'codecite-bench', '--queries', qfile, '--json', *extra],
                env=env, capture_output=True, text=True, timeout=BENCH_TIMEOUT)
        except subprocess.TimeoutExpired as e:
            raise click.ClickException(
                f'{task}: codecite-bench ({engine}) ran past {BENCH_TIMEOUT}s') from e
        if out.returncode:
            raise click.ClickException(
                f'{task}: codecite-bench ({engine}) failed: {out.stderr.strip()}')
        ranks[engine] = {o['id']: o['rank'] for o in json.loads(out.stdout)['outcomes']}
    return ranks


@main.command('score')
@click.option('--intents', 'intents_path', type=click.Path(exists=True, dir_okay=False,
              path_type=Path), default=HERE / 'intents.jsonl', show_default='intents.jsonl')
@click.option('--results', type=click.Path(file_okay=False, path_type=Path),
              default=HERE / 'results', show_default='results')
@click.option('--bin', 'bin_dir', type=click.Path(exists=True, file_okay=False, path_type=Path),
              default=REPO / 'target' / 'release', show_default='target/release',
              help='Where codecite and codecite-bench are.')
@click.option('--clones', type=click.Path(exists=True, file_okay=False, path_type=Path),
              default=Path.home() / '.cache' / 'codecite' / 'history',
              show_default='~/.cache/codecite/history',
              help="The history benchmark's clones, one per repository.")
@click.option('--task', 'tasks', multiple=True, help='Only this task (repeatable).')
def score_cmd(intents_path, results, bin_dir, clones, tasks):
    """Index each task's repository at its base commit and score every intent."""
    rows = [json.loads(line) for line in intents_path.read_text().splitlines() if line]
    by_task = defaultdict(list)
    for row in rows:
        if not tasks or row['task'] in tasks:
            by_task[row['task']].append(row)
    results.mkdir(parents=True, exist_ok=True)
    rg = score.rg_program()
    for task, task_rows in sorted(by_task.items()):
        if not TASK_ID.fullmatch(task):
            raise click.ClickException(f'{task!r} is not a replay task id')
        meta = json.loads((REPO / 'evals' / 'tasks' / task / 'task.json').read_text())
        name, base = meta['repo'].split('/')[1], meta['base']
        clone = clones / name
        click.echo(f'== {task}: {len(task_rows)} intents, {name} at {base[:12]}')
        with tempfile.TemporaryDirectory() as tmp:
            tmp = Path(tmp)
            tree = tmp / 'tree'
            tree.mkdir()
            archive = git('-C', clone, 'archive', base).stdout
            subprocess.run(['tar', '-x', '-C', tree], input=archive, check=True)
            env = {**os.environ, 'XDG_DATA_HOME': str(tmp / 'data')}
            corpus = f'replay-{task}'
            manifest = tmp / 'corpus.toml'
            manifest.write_text(
                f'name = {json.dumps(corpus)}\n\n[[source]]\nkind = "git"\n'
                f'name = {json.dumps(name)}\nurl = {json.dumps(str(clone))}\n'
                f'commit = {json.dumps(base)}\n')
            subprocess.run([bin_dir / 'codecite', 'index', corpus, '--manifest', manifest],
                           env=env, check=True, capture_output=True)

            bench = functools.partial(codecite_bench, task=task, bin_dir=bin_dir,
                                      qfile=tmp / 'queries.toml', corpus=corpus,
                                      clone=clone, base=base, env=env)
            kept, dropped = score.score_task(task_rows, tree, bench, rg)
        (results / f'{task}.jsonl').write_text(
            ''.join(json.dumps(r, ensure_ascii=False) + '\n' for r in kept))
        (results / f'{task}-dropped.json').write_text(json.dumps(dict(dropped), indent=1) + '\n')
        click.echo(f'   scored {len(kept)}, dropped {dict(dropped)}')
    (results / 'scorecard.md').write_text(report.scorecard(results))
    click.echo(f'-> {results / "scorecard.md"}')


@main.command('report')
@click.option('--results', type=click.Path(exists=True, file_okay=False, path_type=Path),
              default=HERE / 'results', show_default='results')
def report_cmd(results):
    """Rebuild scorecard.md from the per-intent results."""
    (results / 'scorecard.md').write_text(report.scorecard(results))
    click.echo(f'-> {results / "scorecard.md"}')
