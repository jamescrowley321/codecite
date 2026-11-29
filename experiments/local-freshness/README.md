# What the local-source freshness check costs a query (#338)

Every query on a local corpus reads HEAD in process and lstats every file and
directory the index run recorded. `freshness.py` times `codecite search` with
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

Questions and pins are `../cli-vs-rg/questions.json`; `--trees
/var/tmp/cli-vs-rg/trees` reuses that run's work trees.

## Results

Run on 2026-11-28, load averages (1 min) 3.4 to 5.7. 30 warm and hot
rounds, 5 cold (3 on Linux). Files are `git ls-files` at the pin.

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
