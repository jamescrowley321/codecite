"""Score Probe on the history benchmark's queries, the way codecite-bench scores codecite:
rank = position (from 1), among the first 10 distinct files of a 50-result search, of the first
answer file (codecite-bench ranks codecite the same way: first result per file, 50 deep).
REPO=<name> runs one repository; CLEAN=1 sends the grep baseline's word list instead of the raw text.
Rows are saved after every query, so a long run can be read while it goes.
Usage: python3 -I probe.py <probe> <queries-dir> <trees-dir> <out.json> [extra probe args...]
"""
import json, subprocess, sys, time, tomllib, pathlib

probe, qdir, tdir, out = sys.argv[1:5]
extra = sys.argv[5:]
import os, re
CLEAN = os.environ.get("CLEAN") == "1"
STOP = set("add and are but chore docs feat fix for from has have into its not our test that the this use was what when with".split())
def terms(t):
    out = []
    for w in re.split(r"[^\w]+", t):
        w = w.lower()
        if len(w) >= 3 and w not in STOP and w not in out:
            out.append(w)
    return out
rows = []
ONLY = os.environ.get("REPO")
for repo_dir in sorted(pathlib.Path(qdir).iterdir()):
    if ONLY and repo_dir.name != ONLY:
        continue
    qfile = repo_dir / "queries.toml"
    if not qfile.exists():
        continue
    repo = repo_dir.name
    tree = pathlib.Path(tdir) / repo
    queries = tomllib.loads(qfile.read_text())["query"]
    for q in queries:
        t0 = time.perf_counter()
        text = q["text"]
        if CLEAN:
            text = " ".join(terms(text))
        try:
            p = subprocess.run(
                [probe, "search", "-o", "json", "--max-results", "50", *extra, "--", text, "."],
                cwd=tree, capture_output=True, text=True, timeout=None,
            )
        except subprocess.TimeoutExpired:
            raise
        ms = (time.perf_counter() - t0) * 1000
        files, err = [], None
        s = p.stdout
        i = s.find("{")
        try:
            data = json.loads(s[i:]) if i >= 0 else {"results": []}
            for r in data.get("results", []):
                f = r["file"]
                f = str(pathlib.Path(f).resolve().relative_to(tree.resolve())) if f.startswith("/") else f.removeprefix("./")
                if f not in files:
                    files.append(f)
            files = files[:10]
        except Exception as e:  # noqa: BLE001
            err = f"{e}: {p.stderr[:200]}"
        answers = set(q["answers"])
        rank = next((k for k, f in enumerate(files, 1) if f in answers), None)
        rows.append({"repo": repo, "id": q["id"], "class": q["class"], "rank": rank,
                     "top": files[0] if files else None, "ms": round(ms, 1),
                     "bytes": len(p.stdout), "err": err, "files": files})
        json.dump(rows, open(out, "w"), indent=1)
json.dump(rows, open(out, "w"), indent=1)

def scores(rs):
    n = max(len(rs), 1)
    return (len(rs), sum(1 for r in rs if r["rank"] == 1) / n,
            sum(1 for r in rs if r["rank"]) / n,
            sum(1 / r["rank"] for r in rs if r["rank"]) / n)
for repo in sorted({r["repo"] for r in rows}):
    rs = [r for r in rows if r["repo"] == repo]
    n, r1, r10, mrr = scores(rs)
    ms = sorted(r["ms"] for r in rs)[len(rs) // 2]
    errs = sum(1 for r in rs if r["err"])
    print(f"{repo:28} n={n:3} R@1={r1:.2f} R@10={r10:.2f} MRR={mrr:.2f} p50={ms:.0f}ms errs={errs}")
n, r1, r10, mrr = scores(rows)
print(f"{'ALL':28} n={n:3} R@1={r1:.2f} R@10={r10:.2f} MRR={mrr:.2f}")
