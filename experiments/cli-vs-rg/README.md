# codecite against rg, git grep and CodeGraph (#335)

What one lexical lookup costs an agent with each tool it might reach for, on
small and large repositories, cold, warm and hot. Process start is included in
every cold and warm number: an agent that shells out pays it on every call.

## What is measured

- **Tools.** `rg -n -w -F -- T`, `rg -l -w -F -- T`, `git grep -n -w -F -- T`,
  `codecite search <corpus> T`, `codecite grep <corpus> -F T`,
  `codecite def <corpus> T`, `codegraph query T -p <tree>` and
  `codegraph explore T -p <tree>` (CodeGraph 1.6.0), human output, default
  limits, each run at the work tree's root. `codecite def` runs only on
  symbol and miss questions.
- **Questions** (`questions.json`) are single tokens, so every tool can take
  the same one: exact symbols, an ambiguous symbol, a rare term, a broad term
  and a miss. Keycloak, Kubernetes and Linux reuse the one-token labels of
  `../fts-tuning/queries.json` at its pins. The five history repositories
  (blind-peer-review, codecite, identity-model, identity-stack,
  terraform-provider-descope) get seven hand-picked questions each at the pins
  in `evals/history/`. `validate` checks every class's rule with `git grep`
  before a run and refuses the file if one fails. Two frozen fts-tuning texts
  are re-cased to their source spelling, `totpAppFreeOTPName` (Keycloak) and
  `RunKubelet` (Kubernetes): the fts-tuning labels are lowercase FTS tokens,
  and `rg`/`git grep` here are case-sensitive.
- **Work trees.** Each repository is a private detached clone at its pin
  under the run directory, indexed by codecite (as a `local` source, into the
  run's own `XDG_DATA_HOME`) and by `codegraph init`.
- **Cold:** before every call, `posix_fadvise(DONTNEED)` on every file in the
  work tree (`.git/` and `.codegraph/` included), on the corpus database with
  whichever of its `-wal`/`-shm` exist at that call, and on the tool's runtime:
  its binary, or for CodeGraph's npm launcher the Node interpreter that runs
  it and every file of the npm package, its vendored Node runtime and modules
  included (1,124 files). Shared system libraries such as libc are not
  evicted. 5 timed rounds (3 on Linux) after an untimed one.
- **Warm:** a new process per call with the page cache loaded: one untimed
  sweep, then 10 timed rounds.
- **Hot:** one long-lived MCP server per repository, started once, its
  connection and caches loaded by an untimed round, then 10 timed rounds of
  `tools/call` round trips over stdio: `codecite mcp` (`search`, `grep` with
  `fixed`, `definition`) and `codegraph serve --mcp --no-watch`
  (`codegraph_explore`, the only tool its server has). CodeGraph's server runs
  as one process (`CODEGRAPH_NO_DAEMON=1`, not the shared daemon behind a
  proxy) and with its per-session explore dedup off
  (`CODEGRAPH_EXPLORE_DEDUP=0`), so every round answers in full. MCP replies
  are JSON, so hot bytes are not comparable with the human output of the
  other states. `rg`, `git grep` and `codegraph query` have no server: their
  warm number is their best case, and the summary holds a hot codecite p50 to
  it.
- Within a round the (question, tool) order is shuffled with a fixed seed.
- **Exit codes.** `rg` and `git grep` exit 1 on no match. `codecite def` exits
  1 on every error, so its exit 1 counts as a clean miss only when stderr says
  the corpus defines no symbol and the question is a miss; the hot
  `definition` tool likewise only with a `no_such_symbol` error on a miss. Any
  other failure aborts the run instead of recording a fast failure as a fast
  answer.
- **A quiet machine.** Before each repository `measure` waits until no
  `rustc` or `cargo` process runs and the 1-minute load stays under 3 for 3
  minutes, and records the load it started at in `results/metadata.json`.
  If the machine never goes quiet within `--quiet-timeout` the run stops;
  `--allow-busy` measures anyway and records the repository as not quiet.
- **Recorded:** wall ms, stdout (or reply) bytes, exit code, lines, one JSON
  line per call in `results/calls-<repo>.jsonl`; load averages, rounds and
  tool versions per repository in `results/metadata.json`; index timings in
  `results/index.jsonl`; the question check in `results/questions-check.json`.
  `results/summary.md` has the p50/p95 table for every repository and a
  per-class p50 table for each large one.

## Rerun

```sh
cargo build --release --locked -p codecite
cd experiments/cli-vs-rg
uv run cli-vs-rg run --detach      # prints the pid and the log path
uv run cli-vs-rg docs              # docs/how-it-works.md's "Speed against rg"
uv run pytest && uv run ruff check
```

`docs` writes the "Speed against rg" section of `docs/how-it-works.md` from
`results/`, between its `cli-vs-rg:begin` and `cli-vs-rg:end` markers, so a
rerun updates the page and none of its numbers is copied by hand; `--check`
writes nothing and fails when the page is out of date, and so does a test in
`tests/test_docs.py`. Each repository's entry in `results/metadata.json` names
the machine it was measured on (CPU, threads, memory, OS), and `docs` refuses
results without one. The entries measured on 2026-12-03 got theirs on
2026-12-04 from the same machine, unchanged and not rebooted since.

`run` is `prepare`, `validate`, `measure` and `summarize` in turn; each is
also its own subcommand (`uv run cli-vs-rg --help`). `--repo linux` (repeatable)
runs a subset, and results merge per repository: each step replaces only the
rows of the repositories it ran in `results/`, and `summary.md` is regenerated
from the merged calls. `--state hot` (repeatable) remeasures one state and
keeps the others' rows. `--no-index` reuses the run directory's indexes and
keeps their committed index timings. The run directory defaults to
`$XDG_CACHE_HOME/cli-vs-rg` (else `~/.cache/cli-vs-rg`), created private to
you; `--run-dir` picks another, and one another user owns is refused. `rg`
comes from the `ripgrep` wheel in the project's environment, `git` and
`codegraph` from `PATH`, all resolved by Python.

The history clones come from `evals/history/run.sh`; Keycloak, Kubernetes and
Linux from `~/repos/<name>`.

## Results

Measured 2026-12-03 on one machine, each repository after a quiet wait
(`results/metadata.json`); the tables are in `results/summary.md`. The claim
is narrow: **codecite answers exact-symbol lookups and misses faster than
`rg` and `git grep` on large repositories, cold and warm, and on small ones
warm.** On a small repository cold, `git grep` is faster than every codecite
command. codecite is not a faster grep, and full-text search on a cold large
repository is slower than `rg`.

**Exact symbols: `codecite def`.** p50 ms:

| repository | def warm | def hot | def cold | rg -n warm | rg -n cold | git grep cold |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Keycloak | 3.5 | 1.1 | 19.9 | 21.9 | 136.8 | 99.6 |
| Kubernetes | 4.2 | 1.3 | 30.4 | 39.8 | 302.4 | 252.6 |
| Linux | 3.5 | 1.2 | 28.0 | 96.3 | 1,030.5 | 788.1 |

On Linux cold that is 28 ms against `rg`'s 1,031 ms. An ambiguous symbol
(several definitions) costs `def` more cold on the large ones (187 ms
Keycloak, 266 ms Kubernetes, 50 ms Linux), and there `git grep` wins on
Keycloak and Kubernetes.

**Small repositories lose cold.** On the five history repositories a cold
`git grep` (11–16 ms) beats every codecite command in every class, `def`
(17–20 ms) included, and a cold `rg` (16–25 ms) beats `codecite search`
(18–46 ms) on rare and broad terms. Warm, `def` (3.1–3.2 ms) is the fastest
tool there, and `rg` and `git grep` are 4–9 ms.

**Misses.** A token the repository doesn't have: `codecite search` and `def`
answer from the index at 1–4 ms warm or hot and 18–29 ms cold on every
repository; `rg` scans the tree (Linux 95 ms warm, 1,034 ms cold).

**Where codecite loses.**

- `codecite grep` is a full scan of the index's text and is slower than `rg`
  everywhere it has to scan: Linux miss 1,782 ms warm against `rg` 95 ms,
  13.6 s cold against 1.0 s; Linux exact symbol 396 ms warm against 96 ms.
  #351 is the fix.
- `codecite search` cold on a large repository is slower than `rg` for exact
  and broad terms (Linux exact symbol 2,742 ms against 1,031 ms; broad term
  1,837 ms against 1,041 ms). Warm or hot it is at or below `rg` on Keycloak
  and Kubernetes and on most Linux classes, except Keycloak rare terms (30 ms
  against 21 ms) and Linux exact symbols (106 ms against 96 ms).

Every case where `rg` or `git grep` has a lower p50 than every codecite
command (ms; from `results/summary.md`):

| repository | class | state | fastest `rg`/`git grep` | best codecite |
| --- | --- | --- | --- | --- |
| blind-peer-review | exact-symbol | cold | `git-grep` 11.4 | `codecite-def` 17.7 |
| blind-peer-review | ambiguous-symbol | cold | `git-grep` 12.6 | `codecite-def` 19.4 |
| blind-peer-review | rare-term | warm | `git-grep` 3.9 | `codecite-search` 3.9 |
| blind-peer-review | rare-term | cold | `git-grep` 12 | `codecite-search` 22.4 |
| blind-peer-review | broad-term | cold | `git-grep` 11.4 | `codecite-search` 23.9 |
| blind-peer-review | miss | cold | `git-grep` 12 | `codecite-def` 17.2 |
| codecite | exact-symbol | cold | `git-grep` 11.9 | `codecite-def` 18.1 |
| codecite | ambiguous-symbol | cold | `git-grep` 11.9 | `codecite-def` 18.2 |
| codecite | rare-term | cold | `git-grep` 11.4 | `codecite-search` 21 |
| codecite | broad-term | cold | `git-grep` 11.9 | `codecite-search` 25.8 |
| codecite | miss | cold | `git-grep` 11.8 | `codecite-search` 17.9 |
| identity-model | exact-symbol | cold | `git-grep` 15.2 | `codecite-def` 16.9 |
| identity-model | ambiguous-symbol | cold | `git-grep` 15.8 | `codecite-def` 19.6 |
| identity-model | rare-term | cold | `git-grep` 14.8 | `codecite-search` 22.4 |
| identity-model | broad-term | cold | `git-grep` 15.4 | `codecite-search` 46 |
| identity-model | miss | cold | `git-grep` 15.7 | `codecite-def` 16.9 |
| identity-stack | exact-symbol | cold | `git-grep` 12.3 | `codecite-def` 17.7 |
| identity-stack | ambiguous-symbol | cold | `git-grep` 11.9 | `codecite-def` 18.3 |
| identity-stack | rare-term | cold | `git-grep` 12.3 | `codecite-search` 20.2 |
| identity-stack | broad-term | warm | `git-grep` 4.1 | `codecite-grep` 4.3 |
| identity-stack | broad-term | cold | `git-grep` 11.5 | `codecite-search` 27.2 |
| identity-stack | miss | cold | `git-grep` 12.1 | `codecite-def` 16.6 |
| terraform-provider-descope | exact-symbol | cold | `git-grep` 12.4 | `codecite-def` 17.7 |
| terraform-provider-descope | ambiguous-symbol | cold | `git-grep` 11.8 | `codecite-def` 17.9 |
| terraform-provider-descope | rare-term | cold | `git-grep` 12.2 | `codecite-search` 20.7 |
| terraform-provider-descope | broad-term | cold | `git-grep` 13.2 | `codecite-search` 30.5 |
| terraform-provider-descope | miss | cold | `git-grep` 11.8 | `codecite-def` 18.4 |
| keycloak | ambiguous-symbol | cold | `git-grep` 101.8 | `codecite-def` 187.3 |
| keycloak | rare-term | warm | `rg-n` 21.2 | `codecite-search` 30.1 |
| keycloak | rare-term | hot (against warm) | `rg-n` 21.2 | `codecite-search` 28.4 |
| keycloak | rare-term | cold | `git-grep` 99.1 | `codecite-search` 484.9 |
| keycloak | broad-term | cold | `git-grep` 104 | `codecite-search` 266.3 |
| kubernetes | ambiguous-symbol | cold | `git-grep` 256.7 | `codecite-def` 265.5 |
| kubernetes | rare-term | cold | `git-grep` 253.4 | `codecite-search` 562.2 |
| kubernetes | broad-term | cold | `git-grep` 269.6 | `codecite-search` 476.5 |
| linux | broad-term | cold | `git-grep` 804.5 | `codecite-search` 1836.5 |

**CodeGraph.** `codegraph query` is 260–670 ms warm on the large
repositories, and `codegraph explore`, which returns source, 1.3–13 s warm
and 4–32 s cold; its MCP server saves 4–26% hot.
