# /// script
# requires-python = ">=3.11"
# dependencies = ["click>=8.1"]
# ///
"""What the local-source freshness check costs a query (#338).

Every query on a local corpus now stats the files the index run recorded and
reads HEAD. This times `codecite search` with the base binary and the new one
on the same corpus, alternating call by call, cold, warm and hot:

- cold: before every call, the work tree's files, the corpus database and the
  binary are dropped from the page cache (posix_fadvise DONTNEED);
- warm: one process per call, page cache warm;
- hot: one long-lived `codecite mcp` per binary, a `search` tool call each.

Each binary queries a database it indexed itself, `data-base/` and
`data-new/`: the base binary refuses the new schema.

    uv run experiments/local-freshness/freshness.py prepare RUN --base OLD --new NEW [--repo R ...]
    uv run experiments/local-freshness/freshness.py measure RUN --base OLD --new NEW [--repo R ...]
    uv run experiments/local-freshness/freshness.py summarize RUN

The questions and pins are experiments/search-speed/questions.json; trees are
made as search-speed makes them, or reused from another run with --trees.
"""

import json
import os
from pathlib import Path
import random
import statistics
import subprocess
import sys
import time

import click

HERE = Path(__file__).resolve().parent
EXPERIMENTS = HERE.parent
sys.path.insert(0, str(EXPERIMENTS / 'search-speed'))
sys.path.insert(0, str(EXPERIMENTS / 'cold-cache-search'))
import bench as search_speed  # noqa: E402
from warm_ab import Server, loadavg, stop  # noqa: E402

REPOS = ('blind-peer-review', 'codecite', 'identity-model', 'identity-stack',
         'terraform-provider-descope', 'linux')
TIERS = ('cold', 'warm', 'hot')
SIDES = ('base', 'new')


def env_for(run, side):
    return dict(os.environ, XDG_DATA_HOME=str(Path(run) / f'data-{side}'),
                XDG_CACHE_HOME=str(Path(run) / 'cache'))


def db_path(run, repo, side):
    return Path(run) / f'data-{side}' / 'codecite' / f'{repo}.db'


def tree_for(run, repo, entry, trees):
    """The work tree at the pin: `<trees>/<repo>` when given (checked), else a new one."""
    if trees is None:
        return search_speed.make_tree(search_speed.clone_for(repo, entry), run, repo, entry['commit'])
    tree = Path(trees) / repo
    head = search_speed.git('rev-parse', 'HEAD', cwd=tree)
    if head != entry['commit']:
        raise click.ClickException(f'{tree} is at {head}, not {entry["commit"]}')
    return tree


@click.group()
def cli():
    """Time the freshness check: base against new binary, cold, warm and hot."""


@cli.command()
@click.argument('run', type=click.Path(file_okay=False, path_type=Path))
@click.option('--base', required=True, type=click.Path(exists=True, dir_okay=False, path_type=Path))
@click.option('--new', 'new', required=True, type=click.Path(exists=True, dir_okay=False, path_type=Path))
@click.option('--repo', 'repos', multiple=True, type=click.Choice(REPOS))
@click.option('--trees', type=click.Path(exists=True, file_okay=False, path_type=Path),
              help='Reuse work trees from another run (e.g. /var/tmp/search-speed/trees).')
def prepare(run, base, new, repos, trees):
    """Index each repository's tree, at its pin, as a local corpus, once per binary."""
    run = run.resolve()
    data = search_speed.load_questions()
    uses = search_speed.local_uses()
    for repo in repos or REPOS:
        entry = data['repos'][repo]
        tree = tree_for(run, repo, entry, trees)
        manifest = search_speed.write_manifest(run, repo, tree, uses.get(repo, 'adapt'))
        for side, binary in (('base', base), ('new', new)):
            start = time.monotonic()
            result = subprocess.run([str(binary.resolve()), 'index', repo, '--manifest', str(manifest)],
                                    env=env_for(run, side), capture_output=True, text=True)
            if result.returncode != 0:
                raise click.ClickException(f'{repo}: {side} index failed: {result.stderr.strip()}')
            click.echo(f'{repo}: {side} indexed in {time.monotonic() - start:.1f} s')
        (run / 'trees.json').write_text(json.dumps(
            {**read_trees(run), repo: str(tree)}, indent=2, sort_keys=True) + '\n')


def read_trees(run):
    path = Path(run) / 'trees.json'
    return json.loads(path.read_text()) if path.exists() else {}


def cli_call(binary, repo, text, env, tree, evict):
    """One timed process: (ms, citations, stale_reason)."""
    if evict is not None:
        evict()
    start = time.monotonic()
    out = subprocess.run([binary, 'search', repo, text, '--limit', '10', '--json'], cwd=tree,
                         env=env, capture_output=True, text=True)
    ms = (time.monotonic() - start) * 1000
    if out.returncode != 0:
        raise click.ClickException(f'{binary} search {repo} {text!r}: {out.stderr.strip()}')
    data = json.loads(out.stdout)
    return ms, [hit['citation'] for hit in data['results']], data.get('stale_reason')


def hot_call(server, repo, text):
    start = time.monotonic()
    response = server.request('tools/call', {'name': 'search', 'arguments': {
        'corpus': repo, 'query': text, 'limit': 10}})
    ms = (time.monotonic() - start) * 1000
    if response.get('isError'):
        raise click.ClickException(f'mcp search {repo} {text!r}: {response}')
    data = response['structuredContent']
    return ms, [hit['citation'] for hit in data['results']], data.get('stale_reason')


@cli.command()
@click.argument('run', type=click.Path(exists=True, file_okay=False, path_type=Path))
@click.option('--base', required=True, type=click.Path(exists=True, dir_okay=False, path_type=Path))
@click.option('--new', 'new', required=True, type=click.Path(exists=True, dir_okay=False, path_type=Path))
@click.option('--repo', 'repos', multiple=True, type=click.Choice(REPOS))
@click.option('--tier', 'tiers', multiple=True, type=click.Choice(TIERS))
@click.option('--rounds', default=30, show_default=True, help='Timed warm and hot rounds.')
@click.option('--cold-rounds', default=5, show_default=True, help='Timed cold rounds (3 on Linux).')
def measure(run, base, new, repos, tiers, rounds, cold_rounds):
    """Time every question with both binaries, alternating call by call.

    Round 0 of each tier is an untimed warmup. Each question goes to base and
    new back to back; which goes first flips each round, and the question order
    is shuffled with a fixed seed. Fails if the two ever cite differently or
    the new binary calls a fresh corpus stale.
    """
    run = run.resolve()
    binaries = dict(base=str(base.resolve()), new=str(new.resolve()))
    data = search_speed.load_questions()
    trees = read_trees(run)
    envs = {side: env_for(run, side) for side in SIDES}
    out = run / 'results'
    out.mkdir(parents=True, exist_ok=True)
    for repo in repos or REPOS:
        if repo not in trees:
            raise click.ClickException(f'{repo} is not prepared in {run}')
        tree = Path(trees[repo])
        questions = data['repos'][repo]['questions']
        rows = []
        for tier in tiers or TIERS:
            count = rounds if tier != 'cold' else (min(cold_rounds, 3) if repo == 'linux' else cold_rounds)
            servers = {}
            if tier == 'hot':
                servers = {side: Server(binaries[side], envs[side]) for side in SIDES}
            try:
                click.echo(f'{repo} {tier}: {count} rounds, load {loadavg()}', err=True)
                for rnd in range(count + 1):
                    order = list(questions)
                    random.Random(f'{repo}/{tier}/{rnd}').shuffle(order)
                    sides = SIDES if rnd % 2 == 0 else SIDES[::-1]
                    for q in order:
                        got = {}
                        for side in sides:
                            if tier == 'hot':
                                got[side] = hot_call(servers[side], repo, q['text'])
                            else:
                                evict = None
                                if tier == 'cold':
                                    files = list(search_speed.cold_files(tree, db_path(run, repo, side), binaries[side]))
                                    evict = lambda files=files: search_speed.evict_files(files)
                                got[side] = cli_call(binaries[side], repo, q['text'], envs[side], tree, evict)
                        if got['base'][1] != got['new'][1]:
                            raise click.ClickException(f'{repo} {q["text"]!r}: base and new cite differently')
                        if got['new'][2] is not None:
                            raise click.ClickException(f'{repo}: new binary says stale: {got["new"][2]}')
                        if rnd == 0:
                            continue
                        rows.append(dict(repo=repo, tier=tier, round=rnd, id=q['id'],
                                         base_ms=round(got['base'][0], 3), new_ms=round(got['new'][0], 3)))
            finally:
                for server in servers.values():
                    stop(server.process)
        path = out / f'calls-{repo}.jsonl'
        path.write_text(''.join(json.dumps(r, sort_keys=True) + '\n' for r in rows))
        meta = out / 'metadata.json'
        record = json.loads(meta.read_text()) if meta.exists() else {}
        record[repo] = dict(commit=data['repos'][repo]['commit'], load_after=loadavg(),
                            files=int(search_speed.git('ls-files', '-z', cwd=tree).count('\0')))
        meta.write_text(json.dumps(record, indent=2, sort_keys=True) + '\n')
        click.echo(summary_table(rows))


def summary_table(rows):
    """p50 per side and the overhead: the p50 ratio and the median paired difference."""
    lines = ['| repository | tier | calls | base p50 ms | new p50 ms | overhead | median paired Δ ms |',
             '| --- | --- | ---: | ---: | ---: | ---: | ---: |']
    keys = sorted({(r['repo'], r['tier']) for r in rows},
                  key=lambda k: (REPOS.index(k[0]), TIERS.index(k[1])))
    for repo, tier in keys:
        group = [r for r in rows if (r['repo'], r['tier']) == (repo, tier)]
        base = statistics.median(r['base_ms'] for r in group)
        new = statistics.median(r['new_ms'] for r in group)
        delta = statistics.median(r['new_ms'] - r['base_ms'] for r in group)
        lines.append(f'| {repo} | {tier} | {len(group)} | {base:.2f} | {new:.2f} | '
                     f'{(new / base - 1) * 100:+.1f}% | {delta:+.2f} |')
    return '\n'.join(lines)


@cli.command()
@click.argument('run', type=click.Path(exists=True, file_okay=False, path_type=Path))
def summarize(run):
    """Write results/summary.md from every calls-<repo>.jsonl."""
    out = Path(run) / 'results'
    rows = [json.loads(line) for path in sorted(out.glob('calls-*.jsonl'))
            for line in path.read_text().splitlines()]
    table = summary_table(rows)
    (out / 'summary.md').write_text(table + '\n')
    click.echo(table)


if __name__ == '__main__':
    cli()
