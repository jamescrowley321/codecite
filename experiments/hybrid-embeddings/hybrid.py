"""Spike: local embeddings next to codecite's BM25, fused by reciprocal rank fusion (#95).

Three steps, each its own command:

  index  Index each history corpus into <scratch>/xdg the way evals/history/run.sh does.
  embed  Embed every chunk of each corpus with one local model; vectors are cached
         under <scratch>/vectors/<model>/, never in the repository.
  score  Rank each history query with BM25 (`codecite search`, as codecite-bench runs it),
         with the embeddings alone, and with weighted RRF of the two, and score Recall@10
         at file level the way codecite-bench does: each file's first chunk, 10 files.

Fusion is at chunk level: score(c) = 1/(k + r_bm25(c)) + w/(k + r_dense(c)), k = 60, over
BM25's first 50 chunks (codecite search's maximum --limit) and the dense ranking's first 200. w = 0 is BM25 alone; the
BM25-only column is the first 50 BM25 chunks, exactly as codecite-bench ranks them.
Nothing here is tuned to one repository: one k and one w apply to all five.
"""

import collections
import json
import os
import pathlib
import re
import sqlite3
import subprocess
import sys
import time
import tomllib

import click
import numpy as np

REPOS = ['blind-peer-review', 'codecite', 'identity-model', 'identity-stack',
         'terraform-provider-descope']
MODELS = {
    # Static (model2vec): token embeddings averaged, no transformer at query time.
    'potion-base-8M': ('model2vec', 'minishlab/potion-base-8M'),
    'potion-retrieval-32M': ('model2vec', 'minishlab/potion-retrieval-32M'),
    # Transformer encoders through ONNX Runtime on the CPU.
    'bge-small-en-v1.5': ('fastembed', 'BAAI/bge-small-en-v1.5'),
    'jina-v2-base-code': ('fastembed', 'jinaai/jina-embeddings-v2-base-code'),
}
K = 60
DEPTH = 10
BM25_DEPTH = 50  # codecite-bench's FILE_SEARCH_DEPTH
FUSE_DEPTH = 200  # dense chunks fused
MAX_CHARS = 2000  # what each chunk contributes to its embedding input


def load_model(name):
    kind, ident = MODELS[name]
    cache = pathlib.Path.home() / '.cache/codecite/models'
    if kind == 'model2vec':
        os.environ.setdefault('HF_HOME', str(cache / 'hf'))
        from model2vec import StaticModel

        m = StaticModel.from_pretrained(ident)
        return lambda texts: np.asarray(m.encode(texts), dtype=np.float32)
    from fastembed import TextEmbedding

    m = TextEmbedding(ident, cache_dir=str(cache / 'fastembed'), threads=os.cpu_count())
    return lambda texts: np.asarray(list(m.embed(texts, batch_size=64)), dtype=np.float32)


def normalise(v):
    return v / np.maximum(np.linalg.norm(v, axis=1, keepdims=True), 1e-12)


def db_path(scratch, repo):
    return scratch / 'xdg/codecite' / f'history-{repo}.db'


def chunks(db):
    """Every chunk: id, path, start, end, and the text an embedding sees (path, title, body)."""
    con = sqlite3.connect(f'file:{db}?mode=ro', uri=True)
    docs = {i: t.split('\n') for i, t in con.execute('SELECT document_id, text FROM document_text')}
    rows = []
    for cid, did, path, start, end, title, text in con.execute(
        'SELECT c.id, c.document_id, d.path, c.start_line, c.end_line, c.title, c.text '
        'FROM chunk c JOIN document d ON d.id = c.document_id ORDER BY c.id'
    ):
        if text is None:
            text = '\n'.join(docs.get(did, [])[start - 1:end])
        head = path + (f' {title}' if title else '')
        rows.append((cid, path, start, end, f'{head}\n{text}'[:MAX_CHARS]))
    con.close()
    return rows


@click.group()
def cli():
    pass


@cli.command()
@click.argument('scratch', type=click.Path(path_type=pathlib.Path))
@click.argument('root', type=click.Path(path_type=pathlib.Path))
@click.argument('bin_dir', type=click.Path(path_type=pathlib.Path))
def index(scratch, root, bin_dir):
    """Index the five history corpora into SCRATCH/xdg, as evals/history/run.sh does."""
    sys.path.insert(0, str(root / 'evals/src'))
    from codecite_evals.manifest import without_license_keys

    clones = pathlib.Path(os.environ.get('HISTORY_CLONES', pathlib.Path.home() / '.cache/codecite/history'))
    (scratch / 'xdg').mkdir(parents=True, exist_ok=True)
    for repo in REPOS:
        manifest = (root / 'evals/history' / repo / 'manifest.toml').read_text()
        url = re.search(r'^url = "(.*)"$', manifest, re.M).group(1)
        commit = re.search(r'^commit = "([0-9a-f]+)"$', manifest, re.M).group(1)
        clone = clones / repo
        if not clone.exists():
            subprocess.run(['git', 'clone', '-q', '--filter=blob:none', url, str(clone)], check=True)
        if subprocess.run(['git', '-C', str(clone), 'cat-file', '-e', f'{commit}^{{commit}}']).returncode:
            subprocess.run(['git', '-C', str(clone), 'fetch', '-q', 'origin'], check=True)
        staged = scratch / f'{repo}.toml'
        staged.write_text(without_license_keys(manifest))
        out = subprocess.run([str(bin_dir / 'codecite'), 'index', f'history-{repo}', '--manifest', str(staged)],
                             capture_output=True, text=True, env={**os.environ, 'XDG_DATA_HOME': str(scratch / 'xdg')})
        if out.returncode:
            sys.exit(f'{repo}: {out.stderr}')
        print(repo, ' '.join(l for l in out.stdout.splitlines() if l.startswith(('chunks', 'elapsed'))))


@cli.command()
@click.argument('scratch', type=click.Path(path_type=pathlib.Path))
@click.argument('model')
def embed(scratch, model):
    """Embed every chunk of each corpus with MODEL; print seconds per 1k chunks and size."""
    t0 = time.perf_counter()
    enc = load_model(model)
    load_s = time.perf_counter() - t0
    out = scratch / 'vectors' / model
    out.mkdir(parents=True, exist_ok=True)
    stats = {'model': model, 'load_s': round(load_s, 2), 'repos': {}}
    for repo in REPOS:
        rows = chunks(db_path(scratch, repo))
        t0 = time.perf_counter()
        v = normalise(enc([r[4] for r in rows]))
        secs = time.perf_counter() - t0
        np.save(out / f'{repo}.npy', v)
        (out / f'{repo}.json').write_text(json.dumps([r[:4] for r in rows]))
        db_bytes = db_path(scratch, repo).stat().st_size
        stats['repos'][repo] = {
            'chunks': len(rows), 'dim': int(v.shape[1]), 'seconds': round(secs, 2),
            's_per_1k': round(secs / len(rows) * 1000, 2),
            'float32_bytes': int(v.size * 4), 'int8_bytes': int(v.size), 'db_bytes': db_bytes,
        }
        print(model, repo, stats['repos'][repo], flush=True)
    stats['cpu'] = os.cpu_count()
    (pathlib.Path(__file__).parent / 'results' / f'embed-{model}.json').write_text(json.dumps(stats, indent=1))


def bm25(bin_dir, xdg, corpus, text, cache):
    """`codecite search --json` as codecite-bench runs it, BM25_DEPTH deep; [] for a query with no words."""
    if text in cache:
        return [tuple(k) for k in cache[text]]
    p = subprocess.run([str(bin_dir / 'codecite'), 'search', '--json', '--allow-stale', '--limit',
                        str(BM25_DEPTH), '--', corpus, text], capture_output=True, text=True,
                       env={**os.environ, 'XDG_DATA_HOME': str(xdg)})
    if p.returncode:
        if 'no words to search for' in p.stderr:
            cache[text] = []
            return []
        sys.exit(f'codecite search failed: {p.stderr}')
    res = []
    for r in json.loads(p.stdout)['results']:
        m = re.match(r'^[^:]+:(.*)#L(\d+)(?:-L?(\d+))?$', r['citation'])
        res.append((m.group(1), int(m.group(2)), int(m.group(3) or m.group(2))))
    cache[text] = res
    return res


def files_of(keys, path_of, depth=DEPTH):
    seen = []
    for k in keys:
        p = path_of(k)
        if p not in seen:
            seen.append(p)
            if len(seen) == depth:
                break
    return seen


def rank_of(files, answers):
    return next((i for i, f in enumerate(files, 1) if f in answers), None)


@cli.command()
@click.argument('scratch', type=click.Path(path_type=pathlib.Path))
@click.argument('root', type=click.Path(path_type=pathlib.Path))
@click.argument('bin_dir', type=click.Path(path_type=pathlib.Path))
@click.argument('model')
@click.option('--weights', default='0.1,0.25,0.5,1,2', help='Dense weights w to fuse at.')
def score(scratch, root, bin_dir, model, weights):
    """Score BM25, dense and RRF(w) for MODEL on every history query."""
    weights = [float(w) for w in weights.split(',')]
    enc = load_model(model)
    here = pathlib.Path(__file__).parent / 'results'
    cache_file = scratch / 'bm25-cache.json'
    cache_all = json.loads(cache_file.read_text()) if cache_file.exists() else {}
    arms = ['bm25'] + [f'rrf-w{w:g}' for w in weights] + ['dense']
    table = collections.defaultdict(dict)
    lat = {'query embed': [], 'vector scan': []}
    for repo in REPOS:
        qs = tomllib.loads((root / 'evals/history' / repo / 'queries.toml').read_text())['query']
        v = np.load(scratch / 'vectors' / model / f'{repo}.npy')
        meta = json.load(open(scratch / 'vectors' / model / f'{repo}.json'))
        key_of = [(p, s, e) for _, p, s, e in meta]
        cache = cache_all.setdefault(repo, {})
        rows = []
        for q in qs:
            answers = set(q['answers'])
            b = bm25(bin_dir, scratch / 'xdg', f'history-{repo}', q['text'], cache)
            t0 = time.perf_counter()
            qv = normalise(enc([q['text'][:MAX_CHARS]]))[0]
            t1 = time.perf_counter()
            sims = v @ qv
            top = np.argpartition(-sims, min(FUSE_DEPTH, len(sims) - 1))[:FUSE_DEPTH]
            top = top[np.argsort(-sims[top], kind='stable')]
            d = [key_of[i] for i in top]
            t2 = time.perf_counter()
            lat['query embed'].append((t1 - t0) * 1000)
            lat['vector scan'].append((t2 - t1) * 1000)
            row = {'id': q['id'], 'class': q['class']}
            row['bm25'] = rank_of(files_of(b, lambda k: k[0]), answers)
            row['dense'] = rank_of(files_of(d, lambda k: k[0]), answers)
            for w in weights:
                s = collections.defaultdict(float)
                for r, k in enumerate(b, 1):
                    s[k] += 1 / (K + r)
                for r, k in enumerate(d, 1):
                    s[k] += w / (K + r)
                fused = sorted(s, key=lambda k: (-s[k], k))
                row[f'rrf-w{w:g}'] = rank_of(files_of(fused, lambda k: k[0]), answers)
            rows.append(row)
        (here / f'{model}-{repo}.json').write_text(json.dumps(rows, indent=1))
        for a in arms:
            table[repo][a] = (len(rows), sum(r[a] is not None for r in rows) / len(rows))
    cache_file.write_text(json.dumps(cache_all))
    tot = sum(table[r]['bm25'][0] for r in REPOS)
    lines = [f'Model: {model}. Recall@10, file level; w is the dense weight in RRF (k = {K}).', '',
             '| Repository | n | ' + ' | '.join(arms) + ' |', '|---|---:|' + '---:|' * len(arms)]
    for repo in REPOS:
        lines.append(f'| {repo} | {table[repo]["bm25"][0]} | ' + ' | '.join(f'{table[repo][a][1]:.2f}' for a in arms) + ' |')
    lines.append(f'| **pooled** | {tot} | ' + ' | '.join(
        f'{sum(table[r][a][0] * table[r][a][1] for r in REPOS) / tot:.2f}' for a in arms) + ' |')
    pct = lambda xs, p: sorted(xs)[min(len(xs) - 1, int(len(xs) * p))]
    lines += ['', 'Per-query latency, ms (median / p90): ' + ', '.join(
        f'{k} {pct(x, 0.5):.2f} / {pct(x, 0.9):.2f}' for k, x in lat.items())]
    text = '\n'.join(lines) + '\n'
    (here / f'table-{model}.md').write_text(text)
    print(text)


if __name__ == '__main__':
    cli()
