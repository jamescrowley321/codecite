#!/usr/bin/env python3
"""Times `codecite assist` with and without the dense path, and the model's
load plus one query embedding, over identity-model's describe queries.

Every call is a fresh process, as the hook runs it. Usage:

  measure.py <codecite with embeddings> <codecite without> <probe example>
             <corpus> <runs> [queries.toml]

Run from the identity-model clone the corpus was indexed from (indexed with
`retrieval = "hybrid"` in its `.codecite.toml`), with XDG_DATA_HOME pointing
at that corpus.
Prints a Markdown table and the load average before and after.
"""
import json, os, statistics, subprocess, sys, time, tomllib


def pct(xs, p):
    xs = sorted(xs)
    return xs[min(len(xs) - 1, round(p / 100 * (len(xs) - 1) + 0.4999))]


def wall(cmd, env=None, stdin=b""):
    t = time.perf_counter()
    r = subprocess.run(cmd, input=stdin, capture_output=True, env=env)
    return (time.perf_counter() - t) * 1000, r


def main():
    dense, plain, probe, corpus, runs = sys.argv[1:6]
    runs = int(runs)
    qpath = sys.argv[6] if len(sys.argv) > 6 else "evals/describe/identity-model/queries.toml"
    queries = [q["text"] for q in tomllib.load(open(qpath, "rb"))["query"]]
    load0 = open("/proc/loadavg").read().split()[:3]
    rows = {"bm25 assist": [], "dense assist": [], "model load + query embedding": []}
    printed = {"bm25 assist": 0, "dense assist": 0}
    for q in queries:
        arg = json.dumps({"pattern": q})
        for name, binary in (("bm25 assist", plain), ("dense assist", dense)):
            best = None
            for _ in range(runs):
                ms, r = wall([binary, "assist", corpus, "--tool", "grep", "--input", arg])
                best = ms if best is None else min(best, ms)
            printed[name] += bool(r.stdout)
            rows[name].append(best)
        best = None
        env = dict(os.environ, CODECITE_PROBE_QUERY=q)
        for _ in range(runs):
            ms, r = wall([probe, os.path.expanduser("~/.cache/codecite/models")], env=env)
            best = ms if best is None else min(best, ms)
        rows["model load + query embedding"].append(best)
    load1 = open("/proc/loadavg").read().split()[:3]
    print(f"load average before {' '.join(load0)}, after {' '.join(load1)}; "
          f"{os.cpu_count()} CPUs; best of {runs} per query; {len(queries)} queries\n")
    print("| Call | p50 ms | p90 ms | max ms | Printed a block |")
    print("| --- | ---: | ---: | ---: | ---: |")
    for name, xs in rows.items():
        shown = f"{printed[name]}/{len(xs)}" if name in printed else ""
        print(f"| {name} | {statistics.median(xs):.0f} | {pct(xs, 90):.0f} | {max(xs):.0f} | {shown} |")


main()
