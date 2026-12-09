"""replay-searches: score codecite on the searches eval agents really made (#424).

    uv run replay-searches fetch LOG_DIR      # the CI eval logs of the replay tasks
    uv run replay-searches extract LOG_DIR... [--out intents.jsonl]
    uv run replay-searches score [--intents intents.jsonl] [--results results]
"""

import io
import json
import os
import subprocess
import tempfile
import zipfile
from collections import Counter, defaultdict
from pathlib import Path

import click

from replay_searches import extract, report, score

HERE = Path(__file__).resolve().parents[2]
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
    listing = subprocess.run(
        ['gh', 'api', '--paginate', f'repos/{repo}/actions/artifacts?per_page=100', '--jq',
         '.artifacts[] | select(.expired | not) | [.id, .name] | @tsv'],
        check=True, capture_output=True, text=True).stdout
    dest.mkdir(parents=True, exist_ok=True)
    got = 0
    for line in listing.splitlines():
        aid, name = line.split('\t')
        if not name.startswith('eval-logs-') or match not in name:
            continue
        target = dest / f'{aid}-{name}'
        if target.exists():
            continue
        data = subprocess.run(['gh', 'api', f'repos/{repo}/actions/artifacts/{aid}/zip'],
                              check=True, capture_output=True).stdout
        target.mkdir()
        with zipfile.ZipFile(io.BytesIO(data)) as z:
            for member in z.namelist():
                # Artifacts are the eval workflow's own output; still, nothing
                # may land outside its directory.
                out = (target / member).resolve()
                if not out.is_relative_to(target.resolve()):
                    raise click.ClickException(f'{name}: {member} leaves its directory')
            z.extractall(target)
        got += 1
    click.echo(f'{got} artifacts -> {dest}')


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
    for log in sorted(p for d in logs for p in d.rglob('*.eval')):
        tally = Counter()
        for run in extract.runs(log):
            tally['samples'] += 1
            if not (run['task'] or '').startswith('replay-'):
                tally['not_replay'] += 1
                continue
            if run['calls'] is None:
                tally['no_calls'] += 1
                continue
            tally['runs'] += 1
            intents, unlabelled = extract.intents(run['calls'])
            tally['unlabelled'] += unlabelled
            tally['intents'] += len(intents)
            for n, intent in enumerate(intents):
                rows.append(dict(log=log.name, task=run['task'], model=run['model'],
                                 arm=run['arm'], epoch=run['epoch'], n=n, **intent))
        held.append(dict(log=str(log.relative_to(log.parents[2])), **tally))
    out.write_text(''.join(json.dumps(r, ensure_ascii=False) + '\n' for r in rows))
    sources.write_text(json.dumps(held, indent=1) + '\n')
    click.echo(f'{len(rows)} intents from {sum(h.get("runs", 0) for h in held)} runs '
               f'in {len(held)} logs -> {out}')


def git(*args, **kw):
    return subprocess.run(['git', *args], check=True, capture_output=True, **kw)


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
            manifest.write_text(f'name = "{corpus}"\n\n[[source]]\nkind = "git"\n'
                                f'name = "{name}"\nurl = "{clone}"\ncommit = "{base}"\n')
            subprocess.run([bin_dir / 'codecite', 'index', corpus, '--manifest', manifest],
                           env=env, check=True, capture_output=True)
            kept, queries, dropped = [], [], Counter()
            for row in task_rows:
                labels = [p for p in row['labels'] if (tree / p).is_file()]
                if not labels:
                    dropped['edited files all new'] += 1
                    continue
                if not score.paths_exist(row, tree):
                    dropped['a searched path is not in the tree'] += 1
                    continue
                if score.in_file(row, tree):
                    dropped['searched inside named files'] += 1
                    continue
                text = score.query_text(row)
                if not text:
                    dropped['no words to search'] += 1
                    continue
                files = score.agent_files(row, tree, rg)
                qid = f'{len(kept):05d}'
                kept.append(dict(row, id=qid, labels=labels, text=text,
                                 agent_rank=score.rank(files, labels), agent_files=len(files)))
                queries.append((qid, row['kind'], text, labels))
            qfile = tmp / 'queries.toml'
            qfile.write_text(score.queries_toml(corpus, queries))
            ranks = {}
            for engine, extra in (('codecite', ['--codecite', bin_dir / 'codecite']),
                                  ('grep', ['--grep', clone, '--commit', base])):
                out = subprocess.run([bin_dir / 'codecite-bench', '--queries', qfile, '--json',
                                      *extra], env=env, check=True, capture_output=True,
                                     text=True).stdout
                ranks[engine] = {o['id']: o['rank'] for o in json.loads(out)['outcomes']}
        for row in kept:
            row['codecite_rank'] = ranks['codecite'][row['id']]
            row['grep_rank'] = ranks['grep'][row['id']]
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
