# Benchmarks

The deterministic benchmarks: no model, the same answer on every run. CI's
`bench` job runs the retrieval, history and describe benchmarks and the plain
BM25 comparator on every PR, and a ranking or indexing change that loses on
any repository doesn't merge. Assist latency, search speed and the zoekt and
Semble comparators run by hand, locally.

| Benchmark | Question it answers | Gates |
| --- | --- | --- |
| [Retrieval](#retrieval-benchmark) | Does codecite rank the labelled answers to hand-written queries? | Yes: [The bench gate](#the-bench-gate) |
| [History](#history-benchmark) | Does codecite find the files a merged PR changed, from the PR's title or its issue, better than `git grep` and the popular-files floor? | Yes: [The bench gate](#the-bench-gate) |
| [Describe](#describe-benchmark) | Does codecite find code from a description of its behaviour that never names it? | No |
| [Comparators](#comparators) | How does codecite stand against the tools an agent could use instead? | No: reported only |
| [Assist latency](#assist-latency) | Is `codecite assist` fast enough to run on every search? | No: a p95 guardrail |
| [Search speed](#search-speed) | Is codecite right more often than, and at least as fast as, `rg`, `git grep` and zoekt? | No: reported on the PR |

The agent eval is on [Agent eval](agent-eval.md); the
[overview](README.md) lists both.

## Retrieval benchmark

- **What:** labelled queries in `retrieval/`, run through `codecite-bench`.
- **Corpus:** `retrieval/identity-bench.toml`.
- **In CI:** on every PR; it fails on a regression against
  `retrieval/baseline.json` ([The bench gate](#the-bench-gate)).

## History benchmark

The question an agent asks most is "where does this change go?". Every merged
PR answers it:

- **the question** is the PR's title, and the issue it closes as it was
  asked;
- **the answer** is the files it modified.

Nobody writes these labels, so nobody can tune them toward one corpus.

**The rule** from the general-purpose design: a ranking or indexing change
that loses on any repository doesn't merge.

### Mining

`uv run codecite-history-mine OWNER/REPO --clone DIR` writes
`history/<repo>/queries.toml` and `manifest.toml`.

- **The sample:** up to 40 of the newest merged PRs by a person (no bots, no
  release PRs) that modified 1–20 files.
- **The pin:** the repository is pinned at the oldest one's parent, so every
  answer file is in the index.
- **Not an answer:**
  - lockfiles and changelogs;
  - a hub file that at least 3 and more than a quarter of the sampled PRs
    changed (a design doc, a manifest), since naming it would beat any
    search;
  - a file that didn't exist at the pinned commit (dropped).
- **Query classes:**
  - `history-title`: a PR's title;
  - `history-issue`: its closing issue's title and first paragraph, cut to
    400 characters.
- **Frozen.** `codecite-eval-frozen` refuses a change to a mined file unless
  `queries.toml`'s `# version:` moves up, which only remining with changed
  rules (`history.VERSION`) does. Never edit them by hand.

### Scoring

Scored at file level: a result counts when it is in an answer file. Three
engines rank the same queries:

| Engine | Command | How it ranks |
| --- | --- | --- |
| codecite | `codecite-bench` | For a file-labelled query, distinct files: each file's first result from a 50-deep search, so both engines are judged on 10 files |
| `git grep` | `codecite-bench --grep <clone> --commit <sha>` | Files by how many of the query's words they hold, then by matching lines: an agent with grep and nothing else |
| Popular files | `codecite-bench --popular <clone> --commit <sha>` | No search at all: the files the history up to the pinned commit changed in the most commits. It sees no later commit, so none of the PRs the queries come from. It is the floor both engines must beat |

The scorecard pools each repository's classes in an `all` row. Judge by that
row, since some classes hold only a few queries.

### Cost

`codecite-bench --cost <checkout>` is a second table in the scorecard,
`## Cost per query`.

- **What runs:** for each query with words in it, `codecite search` as an
  agent runs it (default limit, the human output), and `rg -n` and `rg -l`
  over the pinned tree with the same words as whole words in any case.
- **Timing:** three runs each; the fastest counts.
- **The table:** the median output bytes and median time per query, with the
  90th percentile of the time in parentheses.
- **Skipped:** a query with no words, for both.
- **Uneven by design:**
  - codecite prints its default 5 hits, `rg -n` every matching line,
    uncapped, so `rg -l` is the closer comparison;
  - they see different trees: `rg` searches the pinned tree as `git
    archive` extracts it, with its defaults, so hidden files are skipped
    and, outside a git checkout, no `.gitignore` applies; codecite searches
    what the manifest indexed.
- **`rg`:** a missing `rg` fails the cost step. `--rg`, or `RG` for
  `run.sh`, names the program; `--rg` needs `--cost`.

### Running it

Build first, with ripgrep installed. From the repository root:

```
cargo build --release --locked -p codecite -p codecite-bench
evals/history/run.sh [repo ...]
```

- **Writes** each engine's report, the cost report and
  `evals/history/results/scorecard.md`.
- **A cost step that fails:** the repository keeps its recall rows; the
  failure, from `<repo>.cost-failed.txt`, is a row of the cost table, and it
  leaves the exit status alone.
- **A cost report that measured no query** (all were skipped) shows as `no
  measured queries`.

## Describe benchmark

- **What:** 227 queries that describe a behaviour without naming it, in
  `describe/`: 200 over the history repositories and 27 over a C# one. The 27
  are also asked in the project's usual terms, in `describe-terms/`.
- **Scored** for BM25, dense and hybrid search.
- **In CI:** on every PR, with dense and hybrid only when the embedding
  cache is warm.
- **Gates:** no; the bench gate leaves it out.
- **Run** with `codecite-bench --describe evals/describe` (or
  `evals/describe-terms`). Details are in
  `describe/README.md`.

## Comparators

The history and describe scorecards set codecite beside the tools an agent
could use instead, so every ranking change is read against them.

- **Reported, never gating.** The gate compares codecite only with its own
  baseline and with grep and the popular-files floor.

| Comparator | Runs | Where its reports go |
| --- | --- | --- |
| Plain BM25 over files | In CI, with every run | `<repo>-bm25files.json` from `run.sh`; the describe benchmark scores it itself |
| zoekt | By hand, `comparators/` | `history/results/<repo>-zoekt.json`, `describe/comparators/` |
| Semble | By hand, `comparators/` | `history/results/<repo>-semble.json`, `describe/comparators/` |

### Plain BM25 over files

`codecite-bench --bm25 <clone> --commit <sha>`.

- **What it ranks:** every text file of the pin is one document, its path
  and its text, split and accent-folded as codecite's `unicode61` index
  splits them.
- **How:** Okapi BM25 with Pyserini's defaults (k1 0.9, b 0.4), the
  baseline of SWE-bench.
- **What it shows:** no chunking, role weights or name boost, so codecite's
  lead over it is what those add.
- **In CI, with every run:**
  - `run.sh` writes `<repo>-bm25files.json`;
  - the describe benchmark scores it from the history clones (`--clones`,
    default `$HISTORY_CLONES` or `~/.cache/codecite/history`, cloned when
    missing). The clones are partial, so it fetches the pin's missing blobs
    in one request first.
- **A failure is reported and fails nothing:**
  - `run.sh` writes `<repo>.bm25files-failed.txt`, shown under the
    comparators, and keeps the repository's other rows;
  - the describe scorecard notes it, and skips a committed report it can't
    read.

### zoekt and Semble

Run by hand with `comparators/`, after `history/run.sh` has made the clones:

```
uv run codecite-comparator --bench history|describe --tool zoekt|semble [--repo R]
```

- **How it drives them:** through the side-by-side harness's adapter
  (`experiments/side-by-side`). Semble gets the question; zoekt gets the
  grep keywords committed in its `keywords.json`.
- **Reports:** history reports go to `history/results/<repo>-<tool>.json`,
  which `run.sh` keeps; describe reports go to `describe/comparators/`.
- **Provenance:** each report records the tool's version, the day it ran,
  the pin and the sha256 of the queries file. The scorecards show it as
  committed, with its version and date, and as stale when its queries
  changed since.
- **When to rerun:** after remining or changing a queries file.
- **Why not in CI:** zoekt has no tagged release, so CI would build an
  untagged Go module tree on every PR, and Semble downloads a model, for
  numbers that move only when the queries or the pins do.

## The bench gate

CI's `bench` job compares the retrieval and history benchmarks with a
committed baseline and fails on a regression:
`codecite-bench --compare BASELINE HEAD`.

**What fails:**

- a comparison that loses more queries than it wins, where the exact
  one-sided sign test over the flipped queries gives p < 0.05. With no wins,
  five lost queries are the fewest that fail;
- a floor comparison where codecite now loses to that engine and didn't at
  baseline;
- a repository the baseline has and the run lost (a full `run.sh` drops the
  results of a repository whose directory is gone).

A smaller loss is listed and still counts as a drop for review
(`AGENTS.md`). A new repository is noted.

### How it compares

- **The baseline** is in the repository: `retrieval/baseline.json` (the
  retrieval benchmark's `codecite-bench --json` report) and the history
  benchmark's `history/results/<repo>-<engine>.json`. The job compares with
  the copy in the PR's own tree, so a PR that means to move a number commits
  the new baseline in the same diff, where review sees it.
- **Paired by query.** Each comparison pairs the two runs' outcomes by query
  id and lists the queries whose Recall@10 hit flipped, lost and won, with
  their ranks. Queries only one side ran are counted and left out.
- **Significance.** One query moves a repository's Recall@10 by 0.02 to
  0.03, so a raw drop would fail on any one of them; hence the sign test.
- **The comparisons:**

| Benchmark | Compared |
| --- | --- |
| Retrieval | Every query, then each class both runs have (a class only one has is noted) |
| History, per repository | codecite against its baseline, and codecite against `git grep` and the popular-files floor in this run |

- **Out of the gate:** latency, cost and the describe benchmark.

### The summary

The job summary leads with the verdict, and the tables follow:

- **The line on the job:** the gate passed, or what failed: a gate that
  regressed, a benchmark whose run or gate stopped before a verdict (no
  result), or any other step that failed. A red job never sums up as a pass.
- **A bullet per benchmark:** per corpus or repository, Recall@10 against
  the baseline and, for history, against `git grep` and the popular-files
  floor, with up to five of the queries that flipped named. The gate table
  below lists them all. A floor's flips are named only when codecite loses
  to it.
- **How:** each gate writes its verdict with `codecite-bench --compare …
  --verdict FILE`. The last step joins the verdicts and the tables with
  `codecite-bench --summary DIR --job-status STATUS`.

### Refreshing the baseline

Either run it locally, from the repository root:

```
cargo build --release --locked -p codecite -p codecite-bench --features codecite/embeddings
target/release/codecite index identity-bench --manifest evals/retrieval/identity-bench.toml
target/release/codecite-bench --json >evals/retrieval/baseline.json
evals/history/run.sh
```

Or take the `bench-reports` artifact of the PR's own `bench` run:

- its `retrieval.json` becomes `evals/retrieval/baseline.json`;
- its history reports replace `evals/history/results`.

The job summary flags a PR that changes either.

## Assist latency

`codecite-bench --assist` times `codecite assist` instead of ranking.

- **Calls:** per labelled query, a grep call with its text as the pattern
  and one with its first word as a symbol.
- **Timing:** three runs each; the fastest counts.
- **Reports:** the median and 95th percentile time, and the share of calls
  that printed a block.
- **Guardrail:** `experiments/assist-latency/` runs it on the retrieval
  corpus against a p95 guardrail of 150 ms.

## Search speed

`experiments/search-speed/` sets `codecite search` and `codecite def` against
`rg -l`, `git grep -l` and zoekt. Timing and correctness are separate passes.

- **Timing:** `uv run search-speed run` is a fixed 5-minute plan: one small
  repository, Keycloak and Kubernetes, warm. `--full` is a fixed 30-minute
  plan that adds Linux, cold, and a running server (`codecite mcp` against
  `zoekt-webserver`). A run that passes its limit fails. It builds no index.
- **Order:** a round runs each question through every tool back to back. The
  order of the programs (codecite, `rg`, `git`, zoekt) changes per question
  and round through a Williams design, and codecite's two commands take
  turns to go first. Every step has a multiple of 8 rounds, over which each
  program takes each position and follows each other program equally often
  on every question. The seed is in the results. The load is recorded; the run does not wait for a
  quiet machine.
- **Reports:** per repository and state, for codecite against each other
  tool, the median per-question difference in ms, a bootstrap 95% interval
  over the questions and a verdict. An interval that spans zero is no
  difference. Each tool's own median is shown with its questions and calls.
- **Correctness:** `uv run search-speed score` calls each tool once per
  question with a fixed output order (`rg --sort path`) and scores the
  reciprocal rank of the first answer file. A failed call is a failure, not
  a wrong answer. Rare and broad terms are shown apart from the headline:
  their labels are `git grep`'s own output. Two runs give the same files.
- **Questions shaped like real work (#500):** `uv run search-speed score
  --set work` scores 30 questions on Keycloak, each from one commit made
  after the pin: implement a feature, find a conformance gap, plan a
  refactor, ask a question about the code. Each tool gets one frozen query
  per question, written by a model from the question text alone. A feature
  scores the share of the commit's files in the first 10, a gap and a
  question the reciprocal rank, a refactor recall over every file. Every
  tool is scored on its first 10 distinct files, or on all of them for a
  refactor. The set is
  too small to rank the tools; it is there to be read question by question.
- **Per PR:** `uv run search-speed compare` times two codecite binaries
  interleaved and calls each line faster, slower or the same (`AGENTS.md`,
  step 6).
- **Results:** `experiments/search-speed/results/` holds one run of each
  plan and one score pass, and
  [How it compares](../docs/comparison.md#speed-per-lookup) is generated from
  them.
