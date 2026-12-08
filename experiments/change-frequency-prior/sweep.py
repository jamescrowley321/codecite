"""Spike: a change-frequency prior on codecite's ranking, applied by scaling
document.role_weight in a copy of each history corpus, then scored with codecite-bench.

prior(path) = ((1 + ln(1 + n)) / (1 + ln(1 + n_max))) ** alpha, in (0, 1]
n = commits touching the path in history up to the corpus's pinned commit (no future data).
Kept <= 1 so the pre-cut's MAX_ROLE_WEIGHT proof still holds.

Usage: python3 -I sweep.py <scratch> <repo-root> <bin-dir> alpha [alpha ...]
"""
import collections, json, math, os, pathlib, re, shutil, sqlite3, subprocess, sys

S, ROOT, BIN = map(pathlib.Path, sys.argv[1:4])
alphas = [float(a) for a in sys.argv[4:]]
if any(a < 0 for a in alphas):
    sys.exit("alpha must be >= 0: a negative alpha lifts the prior above 1 and breaks the MAX_ROLE_WEIGHT bound")
CLONES = pathlib.Path(os.environ.get("HISTORY_CLONES", pathlib.Path.home() / ".cache/codecite/history"))
REPOS = ["blind-peer-review", "codecite", "identity-model", "identity-stack", "terraform-provider-descope"]


def counts(repo, commit):
    out = subprocess.run(["git", "-C", str(CLONES / repo),
                          "log", "--name-only", "--format=", "--no-renames", commit],
                         capture_output=True, text=True, check=True).stdout
    return collections.Counter(l for l in out.splitlines() if l)


def score(rows):
    n = len(rows)
    return (sum(r["rank"] == 1 for r in rows) / n, sum(r["rank"] is not None for r in rows) / n,
            sum(1 / r["rank"] for r in rows if r["rank"]) / n)


table = collections.defaultdict(dict)
for repo in REPOS:
    manifest = (ROOT / "evals/history" / repo / "manifest.toml").read_text()
    commit = re.search(r'^commit = "([0-9a-f]+)"$', manifest, re.M).group(1)
    c = counts(repo, commit)
    if not c:
        sys.exit(f"{repo}: no history up to {commit} in {CLONES / repo}")
    nmax = max(c.values())
    src = S / "xdg/codecite" / f"history-{repo}.db"
    if not src.exists():
        sys.exit(f"{repo}: no corpus at {src}; index it first (see README)")
    for a in alphas:
        xdg = S / f"xdg-a{a}"
        (xdg / "codecite").mkdir(parents=True, exist_ok=True)
        db = xdg / "codecite" / f"history-{repo}.db"
        with sqlite3.connect(f"file:{src}?mode=ro", uri=True) as s, sqlite3.connect(db) as d:
            s.backup(d)
        if a:
            con = sqlite3.connect(db)
            for (path,) in con.execute("SELECT path FROM document").fetchall():
                p = ((1 + math.log1p(c.get(path, 0))) / (1 + math.log1p(nmax))) ** a
                con.execute("UPDATE document SET role_weight = role_weight * ? WHERE path = ?", (p, path))
            con.commit()
            con.close()
        out = subprocess.run([str(BIN / "codecite-bench"), "--queries",
                              str(ROOT / "evals/history" / repo / "queries.toml"), "--json",
                              "--codecite", str(BIN / "codecite")],
                             capture_output=True, text=True, env={**os.environ, "XDG_DATA_HOME": str(xdg)})
        if out.returncode:
            sys.exit(f"{repo} a={a}: {out.stderr[-500:]}")
        rows = json.loads(out.stdout)["outcomes"]
        (S / f"prior-{repo}-a{a}.json").write_text(json.dumps(rows, indent=1))
        table[repo][a] = (len(rows), *score(rows))

print("| Repository | n | " + " | ".join(f"α={a} R@10 / R@1 / MRR" for a in alphas) + " |")
print("|---|---:|" + "---|" * len(alphas))
for repo in REPOS:
    n = table[repo][alphas[0]][0]
    print(f"| {repo} | {n} | " + " | ".join("%.2f / %.2f / %.2f" % (t[2], t[1], t[3]) for t in (table[repo][a] for a in alphas)) + " |")
tot = sum(table[r][alphas[0]][0] for r in REPOS)
print(f"| **pooled** | {tot} | " + " | ".join(
    "%.2f / %.2f / %.2f" % tuple(sum(table[r][a][0] * table[r][a][i] for r in REPOS) / tot for i in (2, 1, 3)) for a in alphas) + " |")
