"""Score Semble and Codanna on the history benchmark's queries, the way codecite-bench
scores codecite: rank = position (from 1), among the first 10 distinct files of a
50-result search, of the first answer file.

Usage: python3 -I others.py <engine> <queries-dir> <trees-dir> <out.json>
  engine: semble-all | semble-code | codanna
REPO=<name> runs one repository. Each tree is indexed once before its queries
(index time recorded); rows are saved after every query.
"""
import json, os, pathlib, subprocess, sys, time, tomllib

engine, qdir, tdir, out = sys.argv[1:5]
ONLY = os.environ.get("REPO")


def run(cmd, cwd):
    t0 = time.perf_counter()
    p = subprocess.run(cmd, cwd=cwd, capture_output=True, text=True)
    return p, (time.perf_counter() - t0) * 1000


def prepare(tree):
    if engine == "codanna":
        run(["codanna", "init"], tree)
        p, ms = run(["codanna", "index", "."], tree)
    else:  # Semble builds and caches its index on the first search.
        p, ms = run(["semble", "search", "warm up", ".", "--top-k", "1",
                     "--content", engine.split("-")[1], "--max-snippet-lines", "0"], tree)
    if p.returncode:
        sys.exit(f"{engine} index failed in {tree}: {p.stderr[-400:]}")
    return ms


def search(text, tree):
    if engine == "codanna":
        p, ms = run(["codanna", "mcp", "semantic_search_with_context", f"query:{text}", "limit:50", "--json"], tree)
        data = json.loads(p.stdout) if p.stdout.strip() else {}
        hits = [d["symbol"]["file_path"] for d in (data.get("data") or [])]
    else:
        p, ms = run(["semble", "search", "--top-k", "50", "--content", engine.split("-")[1],
                     "--max-snippet-lines", "0", "--", text, "."], tree)
        i = p.stdout.find("{")
        data = json.loads(p.stdout[i:]) if i >= 0 else {}
        hits = [r["file_path"] for r in data.get("results", [])]
    err = None if p.returncode == 0 else p.stderr[-300:]
    files = []
    for f in hits:
        f = f.removeprefix("./")
        if f not in files:
            files.append(f)
    return files[:10], ms, err, len(p.stdout)


rows, index_ms = [], {}
for repo_dir in sorted(pathlib.Path(qdir).iterdir()):
    if not (repo_dir / "queries.toml").exists() or (ONLY and repo_dir.name != ONLY):
        continue
    repo, tree = repo_dir.name, pathlib.Path(tdir) / repo_dir.name
    index_ms[repo] = round(prepare(tree), 1)
    for q in tomllib.loads((repo_dir / "queries.toml").read_text())["query"]:
        files, ms, err, size = search(q["text"], tree)
        answers = set(q["answers"])
        rank = next((k for k, f in enumerate(files, 1) if f in answers), None)
        rows.append({"repo": repo, "id": q["id"], "class": q["class"], "rank": rank,
                     "top": files[0] if files else None, "ms": round(ms, 1), "bytes": size,
                     "err": err, "files": files, "index_ms": index_ms[repo]})
        json.dump(rows, open(out, "w"), indent=1)
