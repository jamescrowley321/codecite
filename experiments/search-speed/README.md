# Search speed: what one lookup costs with each code-search tool (#335, #427)

What one lookup costs an agent with each tool it might reach for, on small and
large repositories, cold, warm and hot, and whether the answer it got back is
the right one. Process start is included in every cold and warm number: an
agent that shells out pays it on every call.

## Two commands

- **`search-speed run` is the search benchmark.** It times lookups and nothing
  else, and it ends inside `--time-limit` seconds (default 1800, half an
  hour) of starting. It builds no index: it reuses the ones in the run
  directory and rebuilds only one that is missing or no longer fits its tool
  ([Index reuse](#index-reuse)).
- **`search-speed prepare` is the index benchmark.** It builds every installed
  tool's index from scratch on every repository and records what each cost in
  `results/index.json`. It takes over half an hour and has no time limit of
  its own beyond `--index-timeout` per build. Run it once to fill a new run
  directory, and again when indexing changes.

### The time limit

The limit is enforced, not estimated: the harness reads a monotonic clock, and
everything `run` does counts, from the quiet check through index rebuilds and
`validate` to the last call.

- **Steps.** Each (repository, state) pair is a step: 8 repositories by warm,
  hot and cold is 24. Before each step, the time left, less 15 s kept back
  for writing results, is divided equally among the steps still to run, this
  one included. That is the step's share.
- **Unused time rolls forward.** A step that reaches its cap on rounds early
  leaves the rest of its share in the pot, and the next division hands it to
  the steps after it. Repositories run small to large, Linux last, so what
  the small ones don't use goes to the large ones.
- **A step ends when its share is spent**, wherever in a round that falls. No
  call runs past the end: each call's timeout is the time its step has left
  when that is less than `--call-timeout`, and a call cut off there is
  dropped, not recorded as a failure. For a cold call the time left is read
  after its eviction, which can take seconds on a large tree; an eviction
  stops when the step's time is up, and the call after it is then not made.
  A hot step's server starts count against its share.
- **A step that never reached a timed call writes nothing.** If a step's
  share runs out in the untimed round or while a server starts, that state
  keeps the rows and metadata it had, the log names it as not measured, and
  the run exits 1.
- **A slow tool can't take the whole step.** A tool's calls in one step may
  add up to twice an equal split of the step's share among the step's tools
  (with 13 tools and a 70 s step, about 11 s), and never more than
  `--budget` (600 s). Past that it stops for the step and is named under
  `skipped` in `results/metadata.json` as `<tool> (<state>)`. Twice, because
  the fast tools use far less than an equal split. codecite, `rg` and
  `git grep` are never stopped by this; the step's end stops every tool.
- **Rounds are a cap, not a promise.** `--rounds` 5 warm, `--hot-rounds` 5,
  `--cold-rounds` 3 and `--linux-cold-rounds` 1 are the most a step runs.
  With the defaults most steps end on their share first.
- **What a time-limited number means.** A p50 is over the timed calls its
  step had time for, which may be one round or part of one, and fewer for a
  tool that stopped at its share. `results/summary.md` gives the count behind
  every number in its `calls` column, and under each repository how many
  timed rounds each state completed of its cap and where a step stopped;
  `results/metadata.json` has the same per state under `steps`
  (`rounds`, `completed`, `timed_calls`, `seconds`, `share_seconds`,
  `stopped`). A number from a handful of calls is a rough one: read the
  count before the number. Within a round the order of calls is shuffled, so
  a round cut short loses calls from every tool, not from the last ones in a
  list. For more calls, raise `--time-limit` or run fewer repositories or
  states (`--repo`, `--state`).
- **Everything outside the steps is cut off too.** Each of `validate`'s
  `git grep` and `codecite def` checks, the clone and checkout of a work
  tree that is missing, the probe of codecite's index and the listing of a
  broad term's answer files gets the time the limit has left as its timeout.
  When one runs out, the run stops there with an error naming the step, and
  measures nothing more; a work tree cut off part-way is removed. If they
  only run long, the steps after them get less, and a repository reached
  with no time left is not measured: the run says so, exits 1, and keeps
  that repository's earlier results.
- **What has no timeout of its own:** the harness's own work between
  processes (writing results and the summary, which the 15 s tail is for),
  each tool's version line (30 s at most apiece, usually milliseconds) and
  the `git status` after a rebuild. So `run` can end after the limit only by
  those, not by a search, a build, a check or a clone.

`measure` on its own takes the same `--time-limit` and shares it the same
way.

### Index reuse

`run` checks each index before it measures and logs one line per tool and
repository: `index reused`, `rebuilding its index: <why>`, or
`skipped: <why>`.

- **codecite.** Reused when the binary under test can read it: one cheap
  `codecite search` against the run's corpus, the command the timed calls
  run, must exit 0. It is rebuilt when there is no corpus, when that
  search's error names the corpus's schema version (newer than the binary
  supports, or older and not read-compatible), or when codecite refuses the
  corpus as past its age limit. The run's corpora are local sources, which
  the age rule leaves alone, so that last case is a guard: age never stops a
  run. An older schema the binary still reads, with its warning, is reused;
  only the error line is read, not a warning before it. Any other failure
  stops the run. A change to indexing
  that keeps the schema is therefore not picked up by `run`: rebuild with
  `uv run search-speed prepare --tool codecite-search`.
- **Every other tool.** Reused when its index is there and the tool's version
  is the one recorded when the index was built (`index-versions.json` in the
  run directory, written by `prepare` and by a rebuild). Rebuilt when the
  index is missing or the version differs. An index with no version on
  record, from before this was recorded, is reused and takes the current
  version as its own.
- **Rebuilds count against the time limit.** Together they may take half of
  the time left when the check starts, and a build is killed at what remains
  of that (or at `--index-timeout`). A tool whose index can't be built in
  that time is skipped and named in the metadata; for codecite the run
  stops, since nothing can be measured without it. What a failed or killed
  build leaves on disk is removed, with its recorded version, so the next
  run finds no index and builds again instead of reusing half of one; an
  index whose last rebuild is on record as failed is never reused. Every
  repository's
  codecite index is checked first, and while any needs rebuilding the other
  tools' builds may use only half of the rebuild time: a slow build of an
  optional tool gets that tool skipped and cannot leave codecite without
  time. Within a repository codecite still builds last, after the other
  tools have written into the tree. A tool whose last `prepare` build failed
  is skipped without another try.
- **A rebuild's cost is not the index benchmark's.** It goes to `index.json`
  in the run directory. `results/index.json` is written only by `prepare`.

## What is measured

- **Tools.** Every command line, environment, index step and output parser
  comes from `experiments/side-by-side`'s adapters
  (`../side-by-side/src/side_by_side/tools.py`), a path dependency of this
  project, so the two benchmarks run the same commands: `rg -l`,
  `git grep -l`, zoekt, `codecite search --limit 10`, `codecite def`,
  `codegraph query -l 10`, `codegraph explore --max-files 10`, Semble,
  Codanna and Probe (the table in `../side-by-side/README.md`).
  `src/search_speed/adapters.py` adds the three tools side-by-side doesn't run,
  which print lines instead of files: `rg -n`, `git grep -n` and
  `codecite grep`. Each runs at the work tree's root. `codecite def` runs only
  on symbol and miss questions. A tool that isn't installed is skipped and
  named in `results/metadata.json`; `--tool` (repeatable) runs a subset and
  keeps the other tools' rows, versions, skip reasons and servers' peak RSS.
  It must use the caps on rounds those rows were measured under, or it is
  refused; the rounds each run reached under its time limit can still differ,
  and each state's `steps` entry names the tools of the run it describes.
  `prepare --tool` also builds the index a tool shares (codecite search's for
  `codecite grep` and `def`, `codegraph query`'s for `explore`), and codecite
  search's while the run has none, since `validate` reads it.
- **What each tool is given.** A one-token question is a symbol to every tool:
  grep-like tools match it as a case-sensitive word (`rg -n -w -F -e T`, as
  before), zoekt as `case:yes ("T")`, `codecite grep` as exact text, and the
  rest take it as their question. A natural-language question goes as written
  to the tools that take plain English; `rg`, `git grep`, zoekt and
  `codecite grep` get its committed keywords (side-by-side's `keywords.json`),
  `codecite grep` as one case-insensitive alternation since it takes one
  pattern.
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
- **Natural-language questions** (class `natural-language`, named by id under
  each repository's `natural-language` key in `questions.json`): multi-word
  questions with labels other benchmarks froze, loaded through side-by-side's
  question loader. Five `evals/describe` questions per history repository,
  drawn with `random.Random('search-speed/natural-language/<repo>')` from its
  sorted ids, and every plain-English case of
  `experiments/retrieval-generalization` on Keycloak (2) and Linux (4).
  Kubernetes is in neither set, so it has none.
- **Right answers.** Every call's output is parsed by its tool's adapter (a
  server's reply by `adapters.hot_hits`) and checked for the labelled answer:
  a call is right when one of the first ten files it returns is an answer, and
  a miss is right only when it returns no file. Each row records `right`,
  `answer_at` (the answer's rank) and `files` (how many it listed). The
  one-token labels are in `labels.json`, derived by `search-speed label` from the
  pinned commit with `git grep` alone, so no tool timed here decides what is
  right (`src/search_speed/labels.py`): a symbol's answer is any file whose line
  matches its language's definition pattern (Go, Python, Rust, Java and
  Kotlin, C, TypeScript and JavaScript), joined with the frozen fts-tuning
  answer where there is one; a rare or broad term's is any file holding it as
  a word (a broad term's files are counted, then listed again from the tree at
  run time); a miss has none. `validate` derives the labels again from each
  prepared tree and refuses the run if they differ from `labels.json` or one
  can't be scored (an exact symbol nothing defines, an ambiguous one defined
  in one file). A natural-language answer is the file its set names, and
  `validate` checks it exists at the pin.
- **Index cost.** `prepare`, not `run`, builds every installed tool's index
  from scratch with side-by-side's `index_repo` and records its wall and CPU
  seconds, peak RSS and size on disk in `results/index.json`. A codecite
  index that fails stops it; another tool's is recorded there and its calls
  are skipped.
  codecite's index is built only once the tree has settled (side-by-side's
  `settle`, #461), so its calls don't re-hash files the checkout just wrote;
  results from before 2026-12-19 overstate codecite's latency by that.
- **Work trees.** Each repository is a private detached clone at its pin
  under the run directory, indexed by codecite (as a `local` source, into the
  run's own `XDG_DATA_HOME`) and by `codegraph init`.
- **Cold:** before every call, `posix_fadvise(DONTNEED)` on every file in the
  work tree (`.git/` included), on every file of the index the tool reads
  (its adapter's index paths, or those of the index it shares, such as the
  corpus database with whichever of its `-wal`/`-shm` exist at that call, or
  `.codegraph/`), and on the tool's runtime:
  its binary, or for CodeGraph's npm launcher the Node interpreter that runs
  it and every file of the npm package, its vendored Node runtime and modules
  included (1,124 files). A Python tool (Semble) loses its launcher and
  interpreter, not its installed packages. Shared system libraries such as
  libc are not evicted, nor are the embedding tools' models (Semble's in
  `HF_HOME`, Codanna's in `.fastembed_cache/`), so cold is fully cold
  only for the tools without a model; the docs section says so. Up to 3
  timed rounds (1 on Linux) and no untimed one: every cold call evicts what
  it reads first, so an untimed round would warm nothing.
- **Warm:** a new process per call with the page cache loaded: one untimed
  sweep, then up to 5 timed rounds.
- **Hot:** one long-lived server per repository, started once, its
  connection and caches loaded by an untimed round, then up to 5 timed
  rounds of calls: `tools/call` round trips over stdio to `codecite mcp` (`search` with
  `limit` 10, `grep` with `fixed` or `ignore_case`, `definition`) and
  `codegraph serve --mcp --no-watch` (`codegraph_explore`, the only tool its
  server has), and POSTs to `zoekt-webserver -html=false -rpc`'s `/api/search`
  over one kept-alive HTTP connection, with the CLI's options (none: no
  result cap), once its `/readyz` says the shards are loaded and one probe
  search has come back as 200 JSON, inside the server's start allowance. `-rpc` is what turns that API on:
  without it every call is a 404, as in the 2026-12-20 run, and the probe
  now stops such a server at its start, named once under `skipped`. Each server's peak RSS
  (`VmHWM`) is recorded in `results/metadata.json`. CodeGraph's server runs
  as one process (`CODEGRAPH_NO_DAEMON=1`, not the shared daemon behind a
  proxy) and with its per-session explore dedup off
  (`CODEGRAPH_EXPLORE_DEDUP=0`), so every round answers in full. Server replies
  are JSON, so hot bytes are not comparable with the human output of the
  other states. The other tools have no server: their warm number is their
  best case, and the summary holds a hot codecite p50 to it.
- Within a round the (question, tool) order is shuffled with a fixed seed.
- **Exit codes.** Each adapter says which exits are clean (`rg` and
  `git grep` exit 1 on no match). `codecite def` exits 1 on every error, so
  its exit 1 counts as a clean miss only when stderr says the corpus defines
  no symbol and the question is a miss; the hot `definition` tool likewise
  only with a `no_such_symbol` error on a miss. A failure of codecite, `rg` or
  `git grep` aborts the run instead of recording a fast failure as a fast
  answer. Any other tool's failure (Probe killed at its 8 GiB cap, output
  that doesn't parse) is recorded on its
  row with `error`, scored wrong, counted under `failed` and left out of its
  latency. So is a tool that can't be started at all, and a hot call to
  CodeGraph's or zoekt's server that fails on the wire or with a reply that
  doesn't parse. A call that raises (a timeout, a dropped connection) retires
  that server, so a hung one can't stall the run: its tools stop for the
  hot state, named in the metadata. If one of those servers fails to start, its tools' hot
  calls are skipped and named in the metadata. A failed index of codecite
  stops `measure` too. Probe runs in its own systemd scope as in side-by-side
  (skipped and named in the metadata when no user scope starts), so its
  times include `systemd-run`'s start and its `rss_kb` is `systemd-run`'s.
- **A quiet machine.** Once, before anything is timed, the run waits until
  no `rustc` or `cargo` process runs and the 1-minute load stays under 3 for
  30 seconds (`--quiet-seconds`), and records the load it started at on
  every repository's entry in `results/metadata.json`. If the machine never
  goes quiet within `--quiet-timeout` (300 s, or the time limit if that is
  less) the run stops; `--allow-busy` measures anyway and records the run as
  not quiet. The wait counts against the time limit.
- **Practical budgets.** Nobody waits hours for a code search, so neither
  does the run. An index build still going after `--index-timeout` (600 s)
  is killed, and so is one that takes more than `--index-memory` (16 GB);
  either is recorded as failed in `results/index.json`, and that tool's calls are skipped. Each
  build runs in its own systemd scope to hold the memory limit, so index
  times include `systemd-run`'s start; where no user scope starts, builds
  run without the limit, and `memory_limit` in `results/index.json` is null. A call still going after `--call-timeout` (60 s)
  is killed and recorded as failed; a hot server that hasn't replied by
  then is closed. A tool whose calls in one state add up past its share of
  the step ([The time limit](#the-time-limit); never more than `--budget`,
  600 s) stops, round 0's untimed calls and cold evictions counted, wherever
  in a round that falls. After a timeout or a spent share, the tool
  makes no more calls in that state, and `results/metadata.json` says why
  under `skipped` as `<tool> (<state>)`; `results/summary.md` lists them
  under each repository. A stopped tool's p50 rests on the
  calls it made. codecite, `rg` and `git grep` never stop on their share; a call
  of theirs that times out stops the run. A hot server has 10 minutes to
  start (zoekt's 2), whatever `--call-timeout` is, or what its step has left
  if that is less.
- **Recorded:** wall ms, CPU ms and peak RSS (from `wait4`), stdout (or
  reply) bytes, exit code, lines, `right`, `answer_at`, `files` and any
  `error`, one JSON line per call in `results/calls-<repo>.jsonl`; load
  averages, the caps on rounds, what each state's step reached (`steps`),
  the time limit, tool versions, skipped tools and server memory per
  repository in `results/metadata.json`; index cost in `results/index.json`
  (`results/index.jsonl` holds the 2026-12-03 run's codecite and CodeGraph
  timings); the question check in `results/questions-check.json`.
  `results/summary.md` has the p50/p95 table with the share right for every
  repository, the share right per class, the index cost, and a per-class p50
  table for each large one.

## Quick tier: did a change make codecite faster or slower? (#460)

`run` answers "what does a lookup cost with each tool": every tool, Linux,
three states, a quiet machine, half an hour, and a few timed calls behind
each number. To check one change, compare two codecite binaries instead:

```sh
git worktree add ../base origin/main && (cd ../base && cargo build --release --locked -p codecite)
cargo build --release --locked -p codecite
cd experiments/search-speed
uv run search-speed compare --base ../../../base/target/release/codecite \
  --head ../../target/release/codecite
```

- **Interleaved, so the machine can be in use.** Every call runs once with
  each binary, back to back, in an order that is drawn per call and flips
  every round, so each binary goes first equally often. A load swing lands on
  both arms of a pair, and the change is the median of the pairs' head/base
  ratios. There is no wait for a quiet machine; the report gives the load at
  the start and the end.
- **codecite's tools only.** `codecite search`, `grep` and `def`. rg and git
  grep don't change between two codecite binaries, so they aren't re-timed.
- **Each binary has its own index**, built from scratch by that binary into
  `RUN_DIR/compare/<base|head>/`, so a change to indexing or the schema is
  measured too.
- **The tree settles before indexing.** A codecite from before #491 hashes,
  on every query, each file modified within 2 s of the index run, as git does
  for racily clean entries. A tree indexed straight after its checkout would
  pay that on every call, which no real checkout does, and an arm indexed a
  few seconds later wouldn't, so one arm would look several times faster than
  the other. From #491 on a query reads only HEAD and git's index file, and
  reads that file whole once git has rewritten it. `compare` refreshes git's
  index, waits until nothing in the tree is that recent (side-by-side's
  `settle`, which `run` uses too), and only then indexes both arms.
- **What runs by default.** Warm on the five small history repositories,
  Keycloak and Kubernetes; cold on the five small ones only. Five timed rounds
  after an untimed one. Linux, and cold on a large repository, stay in `run`
  (`--repo` and `--state` pick others: a large repository named with
  `--repo` runs cold too).
- **Bounded.** `--budget` (default 900 s) stops the comparison between two
  (repository, state) steps once it has gone over, and the report names what
  wasn't measured. `--call-timeout` kills a stuck call and records it as
  failed.
- **What it reports.** For the small repositories pooled and each large one,
  per state and tool: both p50s over matched pairs, the change, how many pairs
  got faster and slower, and a two-sided sign test. A line is **faster** or
  **slower** when p < 0.01 and the change is at least 2%, else the same. Every
  question whose share of right answers differs between the arms is listed,
  and so is every failed call. `report.md`, `calls.jsonl` and `metadata.json`
  go to `RUN_DIR/compare/results/<time>/` (`--out` picks another), and the
  report is printed.

## Rerun

```sh
cargo build --release --locked -p codecite
go install github.com/sourcegraph/zoekt/cmd/zoekt-webserver@v0.0.0-20261211025200-273b279f1963
cd experiments/search-speed
uv run search-speed label             # only when questions.json changes; validate checks it
uv run search-speed prepare           # the index benchmark: a new run directory, or when indexing changes
uv run search-speed run --detach      # the search benchmark, inside 30 minutes; prints the pid and the log path
uv run search-speed docs              # docs/comparison.md's "Speed per lookup"
uv run pytest && uv run ruff check
```

zoekt, `zoekt-index`, Semble, Codanna and Probe are installed as
`../side-by-side/README.md` says; `zoekt-webserver` comes from the same zoekt
module (above) and is what the hot state needs for zoekt.

`docs` writes the "Speed per lookup" section of `docs/comparison.md` from
`results/`, between its `search-speed:begin` and `search-speed:end` markers, so a
rerun updates the page and none of its numbers is copied by hand; `--check`
writes nothing and fails when the page is out of date, and so does a test in
`tests/test_docs.py`. Each repository's entry in `results/metadata.json` names
the machine it was measured on (CPU, threads, memory, OS), and `docs` refuses
results without one. The entries measured on 2026-12-03 got theirs on
2026-12-04 from the same machine, unchanged and not rebooted since.

`run` is the quiet check, the index check ([Index reuse](#index-reuse)),
`validate`, `measure` and `summarize` in turn, all inside `--time-limit`;
`prepare`, `validate`, `measure` and `summarize` are also subcommands of
their own (`uv run search-speed --help`). `run` does not run `prepare`: on a
run directory with no indexes it would have to build every one inside its
limit, and it skips the tools it has no time to build. `--repo linux`
(repeatable) runs a subset, and results merge per repository: each step
replaces only the rows of the repositories it ran in `results/`, and
`summary.md` is regenerated from the merged calls. `--state hot` (repeatable)
remeasures one state and keeps the others' rows. A subset has fewer steps to
share the limit, so each gets more time. `run --index` is gone (use
`prepare`); `--no-index` is accepted and changes nothing. The run directory defaults to
`$XDG_CACHE_HOME/search-speed` (else `~/.cache/search-speed`), created private to
you; `--run-dir` picks another, and one another user owns is refused. `rg`
comes from the `ripgrep` wheel in the project's environment, every other
program from `~/go/bin`, `~/.cargo/bin`, `~/.local/bin` or `PATH`, all
resolved by Python.

The history clones come from `evals/history/run.sh`; Keycloak, Kubernetes and
Linux from `~/repos/<name>`.

## Results

These were measured before #427, with the earlier command lines
(`rg -n -w -F -- T`, `codecite search <corpus> T` at its default limit,
`codegraph query T -p <tree>`), without zoekt, Semble, Codanna and Probe,
and without scoring, so `summary.md` and `docs/comparison.md` show no share
right until a rerun replaces them.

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
