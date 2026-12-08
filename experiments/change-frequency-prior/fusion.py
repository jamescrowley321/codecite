"""Spike: Semble-style dense embeddings fused with codecite's BM25 ranking.

Embeds every chunk of each history corpus with Semble's static model
(minishlab/blink-code-16M-int8, model2vec), ranks chunks by cosine to the query,
and fuses that ranking with `codecite search --limit 50` by Semble's rule:
alpha * RRF(dense) + (1 - alpha) * RRF(codecite), k = 60. Scored as codecite-bench
scores codecite: the first 10 distinct files, rank of the first answer file.
alpha = 0 is codecite alone.

Run with an interpreter that has model2vec and numpy (Semble's uv tool env):
  python fusion.py <xdg-dir> <codecite-bin> <queries-dir> <out-dir> alpha [alpha ...]
codecite's results are cached in <out-dir>/codecite-search-<repo>.json for cochange.py.
"""
import json, pathlib, re, sqlite3, subprocess, sys, time, tomllib, os

import numpy as np
from model2vec import StaticModel

XDG, BIN, QDIR, OUT = map(pathlib.Path, sys.argv[1:5])
ALPHAS = [float(a) for a in sys.argv[5:]]
REPOS = ["blind-peer-review", "codecite", "identity-model", "identity-stack", "terraform-provider-descope"]
K = 60
CITE = re.compile(r"^[^:]+:(?P<path>.+)#L(?P<s>\d+)(?:-L(?P<e>\d+))?$")


def chunks(repo):
    con = sqlite3.connect(XDG / "codecite" / f"history-{repo}.db")
    rows = con.execute(
        "SELECT d.path, c.start_line, c.end_line, c.text, t.text FROM chunk c "
        "JOIN document d ON d.id = c.document_id LEFT JOIN document_text t ON t.document_id = d.id"
    ).fetchall()
    out = []
    for path, s, e, text, doc in rows:
        if text is None:
            text = "\n".join((doc or "").splitlines()[s - 1:e])
        out.append(((path, s, e), f"{path}\n{text}"))
    return out


def codecite_search(repo, text):
    p = subprocess.run([str(BIN), "search", "--json", "--allow-stale", "--limit", "50", "--",
                        f"history-{repo}", text], capture_output=True, text=True,
                       env={**os.environ, "XDG_DATA_HOME": str(XDG)})
    if p.returncode:
        if "no words to search for" in p.stderr:
            return []
        raise SystemExit(p.stderr)
    res = []
    for r in json.loads(p.stdout)["results"]:
        m = CITE.match(r["citation"])
        if m:
            res.append((m["path"], int(m["s"]), int(m["e"] or m["s"])))
    return res


def rrf(ranked):
    return {c: 1.0 / (K + i) for i, c in enumerate(ranked, 1)}


def first10(ranked):
    files = []
    for path, *_ in ranked:
        if path not in files:
            files.append(path)
        if len(files) == 10:
            break
    return files


model = StaticModel.from_pretrained("minishlab/blink-code-16M-int8")
table = {}
for repo in REPOS:
    qs = tomllib.loads((QDIR / repo / "queries.toml").read_text())["query"]
    cache = OUT / f"codecite-search-{repo}.json"
    if cache.exists():
        cc = {k: [tuple(x) for x in v] for k, v in json.loads(cache.read_text()).items()}
    else:
        cc = {q["id"]: codecite_search(repo, q["text"]) for q in qs}
        cache.write_text(json.dumps(cc))
    keys, texts = zip(*chunks(repo))
    t0 = time.perf_counter()
    emb = model.encode(list(texts))
    emb /= np.linalg.norm(emb, axis=1, keepdims=True) + 1e-9
    embed_s = time.perf_counter() - t0
    qemb = model.encode([q["text"] for q in qs])
    qemb /= np.linalg.norm(qemb, axis=1, keepdims=True) + 1e-9
    sims = qemb @ emb.T
    for a in ALPHAS:
        rows = []
        for qi, q in enumerate(qs):
            dense = [keys[i] for i in np.argsort(-sims[qi])[:200]]
            fd, fs = rrf(dense), rrf(cc[q["id"]])
            union = set(fd) | set(fs)
            score = {c: a * fd.get(c, 0) + (1 - a) * fs.get(c, 0) for c in union}
            ranked = sorted(union, key=lambda c: (-score[c], c))
            files = first10(ranked)
            ans = set(q["answers"])
            rows.append({"id": q["id"], "rank": next((k for k, f in enumerate(files, 1) if f in ans), None), "files": files})
        (OUT / f"fusion-{repo}-a{a}.json").write_text(json.dumps(rows, indent=1))
        table[(repo, a)] = rows
    print(f"{repo}: {len(keys)} chunks embedded in {embed_s:.2f}s", file=sys.stderr)


def r(rows):
    n = len(rows)
    return sum(x["rank"] is not None for x in rows) / n, sum(x["rank"] == 1 for x in rows) / n


print("| Repository | n | " + " | ".join(f"α={a} R@10 / R@1" for a in ALPHAS) + " |")
print("| --- | ---: |" + " --- |" * len(ALPHAS))
for repo in REPOS:
    print(f"| {repo} | {len(table[(repo, ALPHAS[0])])} | " + " | ".join("%.2f / %.2f" % r(table[(repo, a)]) for a in ALPHAS) + " |")
for label, sel in [("all five", REPOS), ("all but codecite", [x for x in REPOS if x != "codecite"])]:
    print(f"| **{label}** | {sum(len(table[(x, ALPHAS[0])]) for x in sel)} | " + " | ".join(
        "%.2f / %.2f" % r(sum((table[(x, a)] for x in sel), [])) for a in ALPHAS) + " |")
