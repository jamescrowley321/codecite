# What the local-source freshness check costs a query (#338)

Every query on a local corpus reads HEAD in process and lstats every file and
directory the index run recorded, on a thread beside the query itself. `freshness.py` times `codecite search` with
the base binary (`feat/corpus-from-cwd`) and the new one on the same work
trees, alternating call by call, cold, warm and hot (see the script's
docstring). Each side queries a database it indexed itself: the base binary
refuses schema 18.

## Rerun

```sh
cargo build --release --locked -p codecite   # once per side, base and new
uv run experiments/local-freshness/freshness.py prepare RUN --base OLD --new NEW [--trees DIR]
uv run experiments/local-freshness/freshness.py measure RUN --base OLD --new NEW
uv run experiments/local-freshness/freshness.py summarize RUN
```

The script is frozen and no longer runs: it imports the flat
`experiments/cli-vs-rg/bench.py` of its own branch (f052c57, #338), whose
`local_uses`, `write_manifest` and `cold_files` never reached `main`. Its
questions and pins are now `../search-speed/questions.json`. To rerun it, port
those helpers to `search_speed.bench` first.

## Results

`results/` is the final run (f052c57). `results-run1/` and `results-run2/`
are the earlier code, kept for comparison. Files are `git ls-files` at the
pin; 30 warm and hot rounds, 5 cold (3 on Linux).

### Final: the check beside the query, stats over threads from 256 files

Run on 2026-11-29 (f052c57), load averages (1 min) 4.6 to 6.1.

| repository | files | tier | base p50 ms | new p50 ms | overhead | median paired Δ ms |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| blind-peer-review | 216 | cold | 24.67 | 22.67 | -8.1% | -1.54 |
| blind-peer-review | 216 | warm | 4.18 | 4.34 | +3.7% | +0.31 |
| blind-peer-review | 216 | hot | 1.94 | 2.10 | +8.2% | +0.15 |
| codecite | 218 | cold | 25.40 | 23.64 | -7.0% | -1.98 |
| codecite | 218 | warm | 4.55 | 4.65 | +2.0% | +0.29 |
| codecite | 218 | hot | 1.94 | 2.00 | +2.9% | +0.12 |
| identity-model | 793 | cold | 41.65 | 40.61 | -2.5% | -1.81 |
| identity-model | 793 | warm | 6.10 | 6.28 | +2.8% | +0.35 |
| identity-model | 793 | hot | 2.75 | 2.84 | +3.2% | +0.23 |
| identity-stack | 333 | cold | 27.68 | 25.96 | -6.2% | -1.30 |
| identity-stack | 333 | warm | 4.78 | 4.99 | +4.3% | +0.37 |
| identity-stack | 333 | hot | 1.82 | 2.31 | +26.9% | +0.21 |
| terraform-provider-descope | 471 | cold | 30.34 | 27.97 | -7.8% | -1.70 |
| terraform-provider-descope | 471 | warm | 4.74 | 5.01 | +5.6% | +0.35 |
| terraform-provider-descope | 471 | hot | 1.88 | 2.00 | +6.5% | +0.16 |
| linux | 91166 | cold | 1864.09 | 1894.51 | +1.6% | +26.90 |
| linux | 91166 | warm | 64.79 | 86.93 | +34.2% | +24.79 |
| linux | 91166 | hot | 65.58 | 83.00 | +26.6% | +19.55 |

**The issue's 10% bar is judged on the warm CLI tier, and is met there on
every history repository.** The issue's owner ruled on #356 that the bar
applies to the warm `codecite search` tier only; the hot tier, a
long-lived `codecite mcp` process, is out of scope for now.

Warm, every history repository is inside the bar (2.0% to 5.6%, a median of
0.3 to 0.4 ms a call). Warm is the `codecite search` an agent runs, one
process per call on a warm page cache. For the record, hot is over 10% on
identity-stack (p50 +26.9%). Hot is an MCP
tool call to a long-lived server, whose p50 is about 2 ms, so independent
p50s swing: identity-stack's +26.9% is a 0.21 ms median paired difference.
Hot's median paired differences are 0.12 to 0.23 ms, 6 to 12% of its p50, so
an MCP call on a small repository can pay a little over 10%. Linux pays
about 25 ms a query: stating 91,166 files over 16 threads still outlasts a
65 ms query. Cold searches got slightly faster because the stats warm the
work tree's inodes while the database is read, which is load noise as much
as anything. No query spawned git (`strace -f -e execve`).

### Run 2: the check beside the query, stats over threads from 4,096 files

5d643c4: warm overhead blind-peer-review +6.4%, codecite +5.5%,
identity-model +7.2%, identity-stack +4.7%, terraform-provider-descope
+12.7%; Linux +24 ms (+30%). The check outlasted a ~5 ms query on the
largest small repository, so f052c57 spreads the stats from 256 files a
thread, up to 16 threads.

### Run 1: a full stat of every file before the query answers

Run on 2026-11-28 (d5c4812), load averages (1 min) 3.4 to 5.7.

| repository | files | tier | base p50 ms | new p50 ms | overhead | median paired Δ ms |
| --- | ---: | --- | ---: | ---: | ---: | ---: |
| blind-peer-review | 216 | cold | 23.84 | 26.16 | +9.7% | +1.32 |
| blind-peer-review | 216 | warm | 4.48 | 5.22 | +16.6% | +0.61 |
| blind-peer-review | 216 | hot | 1.86 | 2.14 | +14.8% | +0.30 |
| codecite | 218 | cold | 25.55 | 27.09 | +6.0% | +1.36 |
| codecite | 218 | warm | 4.22 | 4.77 | +13.1% | +0.60 |
| codecite | 218 | hot | 1.81 | 2.25 | +24.0% | +0.40 |
| identity-model | 793 | cold | 42.93 | 45.27 | +5.5% | +3.15 |
| identity-model | 793 | warm | 5.16 | 6.62 | +28.2% | +1.58 |
| identity-model | 793 | hot | 2.82 | 3.87 | +37.1% | +1.07 |
| identity-stack | 333 | cold | 27.54 | 31.41 | +14.0% | +2.08 |
| identity-stack | 333 | warm | 5.20 | 5.88 | +13.1% | +0.74 |
| identity-stack | 333 | hot | 2.56 | 3.14 | +22.5% | +0.61 |
| terraform-provider-descope | 471 | cold | 30.72 | 32.25 | +5.0% | +1.47 |
| terraform-provider-descope | 471 | warm | 5.21 | 6.21 | +19.2% | +1.19 |
| terraform-provider-descope | 471 | hot | 2.27 | 2.90 | +27.5% | +0.70 |
| linux | 91166 | cold | 1926.57 | 1705.61 | -11.5% | -243.65 |
| linux | 91166 | warm | 67.95 | 205.69 | +202.7% | +136.61 |
| linux | 91166 | hot | 65.19 | 193.51 | +196.8% | +126.48 |

A full stat of every recorded file misses the issue's 10% bar on every
history repository warm (13% to 28%), and adds about 0.14 s a query on
Linux (about 1.5 µs a file). No query spawned git (`strace -f -e execve`).
Linux cold is dominated by the database read and swings with load.
