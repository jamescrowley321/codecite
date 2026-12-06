"""Spike: lift files that historically change together with codecite's top hits.

From each repository's history up to its pinned commit (no later data), count
how often two files changed in the same commit, skipping commits that touch more
than MAX_FILES files (bulk renames, formatting). For a query, codecite's ranking
(first result per file, from `codecite search --limit 50`, cached by fusion.py)
gives each file an RRF score 1/(60 + rank). Each of the top H files h then passes
beta * RRF(h) * P(f | h) to every file f it co-changed with, where
P(f | h) = commits touching both / commits touching h. Files are ranked by the
sum; the first 10 are scored as codecite-bench scores codecite. beta = 0 is
codecite alone.

Usage: python3 -I cochange.py <search-cache-dir> <queries-dir> <out-dir> beta [beta ...]
"""
import collections, itertools, json, pathlib, re, subprocess, sys, tomllib

CACHE, QDIR, OUT = map(pathlib.Path, sys.argv[1:4])
BETAS = [float(b) for b in sys.argv[4:]]
REPOS = ["blind-peer-review", "codecite", "identity-model", "identity-stack", "terraform-provider-descope"]
K, H, MAX_FILES = 60, 3, 20


def history(repo, commit):
    out = subprocess.run(["git", "-C", str(pathlib.Path.home() / ".cache/codecite/history" / repo), "log",
                          "--name-only", "--format=format:@@", "--no-renames", commit],
                         capture_output=True, text=True, check=True).stdout
    alone, pair = collections.Counter(), collections.Counter()
    for block in out.split("@@"):
        files = sorted({l for l in block.splitlines() if l})
        if not files or len(files) > MAX_FILES:
            continue
        alone.update(files)
        for a, b in itertools.combinations(files, 2):
            pair[(a, b)] += 1
            pair[(b, a)] += 1
    partners = collections.defaultdict(dict)
    for (a, b), n in pair.items():
        partners[a][b] = n / alone[a]
    return partners


table = {}
for repo in REPOS:
    commit = re.search(r'^commit = "([0-9a-f]+)"$', (QDIR / repo / "manifest.toml").read_text(), re.M).group(1)
    partners = history(repo, commit)
    cc = json.loads((CACHE / f"codecite-search-{repo}.json").read_text())
    qs = tomllib.loads((QDIR / repo / "queries.toml").read_text())["query"]
    for beta in BETAS:
        rows = []
        for q in qs:
            files = []
            for path, *_ in cc[q["id"]]:
                if path not in files:
                    files.append(path)
            score = {f: 1 / (K + i) for i, f in enumerate(files, 1)}
            for i, h in enumerate(files[:H], 1):
                for f, p in partners.get(h, {}).items():
                    score[f] = score.get(f, 0) + beta * p / (K + i)
            ranked = sorted(score, key=lambda f: (-score[f], f))[:10]
            ans = set(q["answers"])
            rows.append({"id": q["id"], "rank": next((k for k, f in enumerate(ranked, 1) if f in ans), None),
                         "files": ranked})
        (OUT / f"cochange-{repo}-b{beta}.json").write_text(json.dumps(rows, indent=1))
        table[(repo, beta)] = rows


def r(rows):
    n = len(rows)
    return sum(x["rank"] is not None for x in rows) / n, sum(x["rank"] == 1 for x in rows) / n


print("| Repository | n | " + " | ".join(f"β={b} R@10 / R@1" for b in BETAS) + " |")
print("| --- | ---: |" + " --- |" * len(BETAS))
for repo in REPOS:
    print(f"| {repo} | {len(table[(repo, BETAS[0])])} | " + " | ".join("%.2f / %.2f" % r(table[(repo, b)]) for b in BETAS) + " |")
for label, sel in [("all five", REPOS), ("all but codecite", [x for x in REPOS if x != "codecite"])]:
    print(f"| **{label}** | {sum(len(table[(x, BETAS[0])]) for x in sel)} | " + " | ".join(
        "%.2f / %.2f" % r(sum((table[(x, b)] for x in sel), [])) for b in BETAS) + " |")


# Second form: codecite keeps its first N files; the last 10 - N slots go to the
# best co-change partners of its top H files not already listed (an "also
# touches" tail that never moves codecite's own top N).
def tail(repo, n):
    commit = re.search(r'^commit = "([0-9a-f]+)"$', (QDIR / repo / "manifest.toml").read_text(), re.M).group(1)
    partners = history(repo, commit)
    cc = json.loads((CACHE / f"codecite-search-{repo}.json").read_text())
    rows = []
    for q in tomllib.loads((QDIR / repo / "queries.toml").read_text())["query"]:
        files = []
        for path, *_ in cc[q["id"]]:
            if path not in files:
                files.append(path)
        head = files[:n]
        extra = collections.Counter()
        for i, h in enumerate(files[:H], 1):
            for f, p in partners.get(h, {}).items():
                if f not in head:
                    extra[f] += p / (K + i)
        ranked = head + [f for f, _ in sorted(extra.items(), key=lambda x: (-x[1], x[0]))][: 10 - n]
        ranked += [f for f in files if f not in ranked][: 10 - len(ranked)]
        ans = set(q["answers"])
        rows.append({"id": q["id"], "rank": next((k for k, f in enumerate(ranked, 1) if f in ans), None), "files": ranked})
    (OUT / f"cochange-tail-{repo}-n{n}.json").write_text(json.dumps(rows, indent=1))
    return rows


NS = [10, 9, 8, 7, 5]
tails = {(repo, n): tail(repo, n) for repo in REPOS for n in NS}
print()
print("| Repository | n | " + " | ".join(f"codecite top {n} + {10 - n} co-change R@10" for n in NS) + " |")
print("| --- | ---: |" + " --- |" * len(NS))
for repo in REPOS:
    print(f"| {repo} | {len(tails[(repo, 10)])} | " + " | ".join("%.2f" % r(tails[(repo, n)])[0] for n in NS) + " |")
for label, sel in [("all five", REPOS), ("all but codecite", [x for x in REPOS if x != "codecite"])]:
    print(f"| **{label}** | {sum(len(tails[(x, 10)]) for x in sel)} | " + " | ".join(
        "%.2f" % r(sum((tails[(x, n)] for x in sel), []))[0] for n in NS) + " |")
