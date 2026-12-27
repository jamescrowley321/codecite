# Search speed: codecite against the tools people reach for (#335, #427, #496)

One question: when someone works against a codebase, is codecite right more
often than, and at least as fast as, `rg`, `git grep` and zoekt?

- **Five tools.** `codecite search`, `codecite def`, `rg -l`, `git grep -l`
  and zoekt. The semantic and graph tools are compared in
  `../side-by-side`.
- **Speed and correctness are separate passes.** `run` times calls and checks
  nothing but that each one worked. `score` checks the answers and times
  nothing.
- **The sample is the question.** Tools are compared question by question,
  with an interval over the questions, not by pooled medians.

## Commands

| Command | What it does | How long |
| --- | --- | --- |
| `search-speed run` | Times the 5-minute plan | Under 300 s, or it fails |
| `search-speed run --full` | Times the 30-minute plan | Under 1800 s, or it fails |
| `search-speed score` | Scores every tool's answers, once per question | About a minute |
| `search-speed score --set work` | Scores the 30 questions shaped like real work | About 10 s |
| `search-speed compare` | Sets two codecite binaries against each other | [Its own budget](#compare-did-a-change-make-codecite-faster-or-slower-460) |
| `search-speed prepare` | The index benchmark: builds and times each index | Over half an hour |
| `search-speed docs` | Writes "Speed per lookup" in `docs/comparison.md` and the landing page's numbers | Seconds |

`label`, `validate` and `summarize` are below, under [Rerun](#rerun);
`work-label` is under [Add questions](#add-questions).

## The timing run

### The plans

A plan is a fixed list of steps. A step is one repository in one state, for a
set number of timed rounds. Both plans are in `src/search_speed/bench.py`
(`QUICK`, `FULL`).

| Plan | Repositories | States | Timed rounds |
| --- | --- | --- | --- |
| `run` | codecite, Keycloak, Kubernetes | warm | 16 |
| `run --full` | codecite, Keycloak, Kubernetes, Linux | warm, server, cold | 16 warm, 8 server, 8 cold |

- **No knobs.** `run` takes no rounds, tools, repositories or time limit.
  There are no shares and no scheduler: every step runs all its rounds.
- **The limit is a check.** The harness reads a monotonic clock from the
  moment the command starts. A run that passes its limit stops, names the
  step it was in, writes no results and exits 1. Each call's timeout is the
  time the run has left when that is less than 60 s.
- **A plan that stops fitting gets fewer rounds.** The rounds are chosen from
  what a round costs on the reference machine: the 5-minute plan takes about
  2 minutes there and the 30-minute plan about 20. The limit is not raised.
- **`run` never indexes.** Before it times anything it checks each
  repository: the work tree is at its pinned commit, and codecite's and
  zoekt's indexes are there and answer one search. If not, it stops and
  prints the `prepare` command to run.
- **No quiet wait.** The 1-minute, 5-minute and 15-minute load is recorded at
  the start, at the end and around every step. Rotation and pairing, below,
  are what keep a busy machine from favouring one tool.
- **Every program is required.** `rg` comes from the `ripgrep` wheel in this
  project's environment; `git`, `zoekt`, `zoekt-index` and `zoekt-webserver`
  from `~/go/bin`, `~/.cargo/bin`, `~/.local/bin` or `PATH`. A missing one
  stops the run.

### A round

- A round takes each question in turn and runs it through every tool that
  takes it, back to back.
- The order is balanced over the four programs: codecite, `rg`, `git` and
  zoekt. It comes from a Williams design, a set of four sequences in which
  each program takes each position once and directly follows each other
  program once. The next sequence is used for every question and every
  round.
- codecite's two commands run back to back in codecite's place. `search` and
  `def` take turns to go first, and the turn changes each time the four
  sequences have gone round.
- Every step has a multiple of 8 timed rounds. Over them, on every question,
  each program runs in each position equally often, each program directly
  follows each other program equally often, and each codecite command goes
  first equally often. A test checks this for every step of both plans.
- The balance is over programs and not the five commands because `codecite
  def` takes only some questions. Four tools need 4 sequences and five need
  10, and no round count this short is a multiple of both.
- So `codecite def` and `codecite search` are always neighbours on a
  question both take. Each follows the other in half the rounds.
- The server state has two programs, so two sequences, and the same turns.
- A seed draws which program is which in the design. The seed and the drawn
  order are in `metadata.json`. `--seed` repeats a run's order; without it a
  new seed is drawn.
- `codecite def` takes symbols and misses only, so it has fewer questions
  than the other four tools.
- A call that fails (a bad exit, a timeout, a tool that won't start) is
  recorded with its `error` and has no time. It is counted as failed in every
  table and listed by name. It is never a slow answer or a wrong one. A
  failure in an untimed round is counted beside the timed ones, marked
  untimed, in the same tables.
- A server call that gets no reply is a failed call too. Its server is
  restarted, since a late reply would land in the next call's time. The new
  server answers one untimed search before it is timed again, and the
  server's peak memory is the largest of its processes. Only a server that
  won't start, or can't answer that search, stops the run.

### States

- **Warm.** A new process per call, with the page cache loaded. One untimed
  round comes first.
- **Cold.** Before every call, `posix_fadvise(DONTNEED)` on every file of the
  work tree (`.git/` included), on the index the tool reads and on the tool's
  binary. There is no untimed round. Shared system libraries stay cached.
  The disk is synced once before the first cold round, because a page not
  yet written back can't be dropped. The eviction's time comes out of the
  run's limit: the call's timeout is taken after it.
- **Server.** One request to a running server: `codecite mcp` over stdio
  (`search` with `limit` 10, `definition`) or `zoekt-webserver -rpc` over one
  kept-alive HTTP connection. One untimed round comes first. Each server's
  peak memory is in `metadata.json`.

The server state is its own state. A server is compared only with a server:
codecite's against zoekt's. It is never set against a tool that starts a
process per call, and `rg` and `git grep` have no server. Both clients time
the same span: from the encoded request being written to the reply's bytes
being read, before the reply is parsed.

### What a number means

- **A question's time** with a tool is the median of its timed rounds.
- **A tool's median** is the median over its questions. Each table gives the
  questions and the calls behind it.
- **A paired difference** is codecite's time minus the other tool's on the
  same question, so negative means codecite is faster. The report gives the
  median over the questions and a bootstrap 95% interval over the questions
  (10,000 resamples, percentile, fixed seed).
- **The verdict** is `faster` or `slower` only when the whole interval is on
  one side of zero. An interval that spans zero is `no difference`. Under
  five questions there is no verdict.
- Each of codecite's two commands is compared with each of `rg -l`,
  `git grep -l` and zoekt, per repository and state.

The statistics are in `src/search_speed/paired.py`.

### What a run writes

`run` replaces `results/quick/` whole, and `run --full` replaces
`results/full/`. Nothing is merged between runs. The directory is written
beside the old one and renamed into place. A crash between the two renames
leaves the old one under a hidden name, and the next write puts it back
first.

- `calls.jsonl`: one line per call, with its wall ms, CPU ms, peak RSS, output
  bytes, exit code and `error`.
- `metadata.json`: the plan, the seconds it took, the seed and starting
  order, each step's rounds, seconds and load, the pinned commits, the tool
  versions, the machine and the servers' peak memory.
- `summary.md`: per repository and state, each tool's median and the paired
  differences.

## The score pass

`search-speed score` runs `validate`, then calls each tool once per question
on all eight repositories and writes `results/score/`.

- **Deterministic.** `rg` walks the tree in parallel and prints files as it
  finds them, so the score pass runs it with `--sort path`. The other four
  tools already print in a fixed order. No file holds a time or a date, so
  two runs in a row write the same bytes.
- **Rank-aware.** A question scores the reciprocal rank of the first labelled
  answer file in the whole list returned: 1 when it is first, 0.5 when
  second, 0 when it is not there. The table also gives the share of questions
  with an answer in the first ten files, and the median files and bytes
  returned. `rg -l` and `git grep -l` list files in path order.
- **A failure is a failure.** A failed call is counted under `failed`, listed
  by name and left out of every mean.
- **Finding nothing is an answer.** When `codecite def` says the corpus
  defines no such symbol, the question scores 0. It is not a failed call.
- **The headline** covers exact symbols, ambiguous symbols and
  natural-language questions. Their labels come from definition patterns,
  frozen source-verified answers and hand-labelled sets.
- **Shown apart: rare and broad terms.** Their label is every file holding
  the token as a word, which is `git grep -l -w -F`'s own output. `git grep
  -l` is right on them by construction, so they can't tell the tools apart.
- **Shown apart: misses.** A miss has no answer file to rank. It is answered
  when no file comes back.

## Questions shaped like real work (#498, #500)

`search-speed score --set work` scores a second question file, `work/`. It
asks what the score pass above does not: the four jobs codecite is used for.

- **30 questions on Keycloak,** at the pin `questions.json` uses: 10 implement
  a feature, 8 find a conformance gap, 6 plan a refactor, 6 ask a question
  about the code.
- **Each comes from one commit made after the pin.** The text describes the
  task as someone would before the commit existed. It names no file. Only a
  refactor names its symbol.
- **The label is the commit's file list,** under one rule in code
  (`work.label`). No label is a tool's output.
  - Only files that exist at the pin count. A file the commit adds is not in
    any index.
  - For a feature, a gap and a question, tests, docs and CI files are
    `neutral`. The rest are the answer files. Test code is a `tests/`
    directory at any depth, `src/test/`, `test/`, `src/it/` and any `.spec`
    or `.test` JavaScript or TypeScript file.
  - For a refactor every file the commit touched is an answer file, tests
    included. Docs are `neutral`.
  - `hand: true` marks a label a person edited. None is.
- **One frozen query per tool and question** (`work/queries.json`), written by
  a model from the question texts alone. `work/QUERIES.md` says how.
  `codecite def` is asked only where the writer gave a symbol. The file's
  sha256 is in `work.py`, and a changed file is refused.
- **One call per tool and question,** at file level. `rg` and `git grep` take
  only the flags in `work.ALLOWED`, and no path that is absolute or climbs
  with `..`; either is a failed call.

### The metric of each job

| Job | Score of one question |
| --- | --- |
| Feature | The share of the answer files in the first 10 files returned, over `min(answer files, 10)` |
| Conformance gap | The reciprocal rank of the first answer file, in the first 10 files |
| Refactor | Recall: the share of the answer files returned anywhere in the list |
| Question | The reciprocal rank of the first answer file, in the first 10 files |

- **Every tool is scored on the same list.** For a feature, a gap and a
  question that is the first 10 distinct files the tool returned; an answer
  file past the tenth scores nothing. For a refactor it is every file.
- **codecite is asked for 50 results on every question.** `codecite search`
  prints results, and a result is a piece of a file, so 10 results are often
  3 to 5 files. 50 is the corpus's `max_results`. Its list is then cut to 10
  distinct files like the others'. Where 50 results still hold fewer than 10
  files, the report names the question and the number it was scored on.

- **Beside it:** the reciprocal rank for a feature; whether an answer is in
  the first 5; for a refactor, how many questions were found whole and the
  precision, where a `neutral` file is neither right nor wrong.
- **Unranked tools.** `rg -l` and `git grep -l` print in path order. Where a
  metric needs a rank, their score is the expected value over every ordering
  of the files they returned, cut at 10 like a ranked list, in closed form
  (`expected_rr`, `expected_within`). Path order never helps or hurts them.
- **codecite's cap.** A refactor needs every file, and 50 results can run
  out first. The report marks a refactor list that reached the cap as `cut`.
  `score` reads the corpus's `max_results` from `codecite corpora`, records
  it in `metadata.json` and refuses to score when it is not 50.
- **A failed call is a failure:** counted under `failed`, listed by name, left
  out of every mean. `codecite def` finding no symbol is an answer with no
  file.
- **Paired differences.** Per job, `codecite search` minus each other tool on
  the same questions: the mean and a bootstrap 95% interval over the
  questions (10,000 resamples, fixed seed). An interval that spans zero is
  `no difference`. Under five questions there is no verdict.
- **Deterministic.** `results/work/` holds no time and no date, and two runs
  write the same bytes.
- **Under five minutes.** A run takes about 10 s. One that passes 300 s
  prints a warning.
- **`summarize` checks the questions.** It refuses to write the summary again
  when `work/questions.json` is not the file that was scored.

### What 30 questions can and cannot show

- **They can be read.** Every question's score per tool is in
  `results/work/summary.md`, so a reader can open the question, the query
  and the commit and judge the result.
- **They can show a large, steady gap** on one job, such as a cap that cuts
  every refactor list.
- **They cannot rank the tools.** A job has 6 to 10 questions. #498 puts the
  number needed to call a 3-to-1 split at about 30 differing questions per
  job. So these results stay out of `README.md` and `docs/comparison.md`.
- **One repository, one writer.** Keycloak only. The query writer is one
  model, and it knows Keycloak from its training: many grep queries name a
  class it expected to find. A private repository would not give it that.
- **A commit is not a perfect label.** It can hold a second change the
  question does not describe, or leave out a file that only needed reading.
  A refactor's commit is wider than the symbol's uses.
- **File level only.** #498's line-level labels, three calls per tool,
  enforcement sites and the mechanical keyword row are not here.

### Add questions

1. Pick a commit after the pin whose files are mostly the work itself. Leave
   out mass renames, formatting, generated files, bots and release commits.
2. Add the question to `work/questions.json`: `id`, `job`, `text` and
   `source.commit`. Write the text as the task was before the commit: no file
   name, and no identifier the commit introduced.
3. `uv run search-speed work-label --clone <a clone with the history after
   the pin>` writes the label. The prepared tree is shallow, so use another
   clone. It records the clone's HEAD in `labels_from`, and refuses a merge
   commit or one that is not after the pin. Read the label against the
   commit. If you edit it, set `hand: true`.
4. Have a fresh model session write the new questions' queries, as
   `work/QUERIES.md` describes. Add them to `work/queries.json` unchanged,
   raise its `version` and update `QUERIES_SHA256` in `work.py`. Never change
   a query that has been scored.
5. `uv run search-speed score --set work`, twice, and check the two runs
   agree.

## Questions and labels

- **Tools.** Each command line, environment, index step and output parser
  comes from `../side-by-side/src/side_by_side/tools.py`, a path dependency,
  so the two benchmarks run the same commands. Each runs at the work tree's
  root.
- **What each tool is given.** A one-token question is a symbol to every
  tool: `rg` and `git grep` match it as a case-sensitive word (`-w -F`),
  zoekt as `case:yes` with word boundaries, and codecite takes it as written.
  A natural-language question goes as written to `codecite search`; `rg`,
  `git grep` and zoekt get its committed keywords (side-by-side's
  `keywords.json`), case-insensitive.
- **One-token questions** (`questions.json`): exact symbols, an ambiguous
  symbol, a rare term, a broad term and a miss. Keycloak, Kubernetes and
  Linux reuse the one-token labels of `../fts-tuning/queries.json` at its
  pins. The five history repositories (blind-peer-review, codecite,
  identity-model, identity-stack, terraform-provider-descope) get seven
  hand-picked questions each at the pins in `evals/history/`. Two frozen
  fts-tuning texts are re-cased to their source spelling,
  `totpAppFreeOTPName` (Keycloak) and `RunKubelet` (Kubernetes).
- **Natural-language questions** are named by id under each repository's
  `natural-language` key: five `evals/describe` questions per history
  repository, and every plain-English case of
  `experiments/retrieval-generalization` on Keycloak (2) and Linux (4).
  Kubernetes has none.
- **Labels** (`labels.json`, written by `search-speed label`). A symbol's
  answer is any file with a line matching its language's definition pattern,
  joined with the frozen fts-tuning answer where there is one. A rare or
  broad term's is any file holding it as a word. A miss has none. A
  natural-language answer is the file its set names.
- **`validate`** checks every question's class rule with `git grep` and
  `codecite def`, derives the labels again from the prepared trees, and fails
  if they differ from `labels.json`. It writes
  `results/questions-check.json`.
- **Work trees.** Each repository is a private detached clone at its pin
  under the run directory. codecite indexes it as a `local` source into the
  run's own `XDG_DATA_HOME`; zoekt's shards are under `RUN_DIR/zoekt/`.

## Compare: did a change make codecite faster or slower? (#460)

`AGENTS.md` asks for this on a PR that changes indexing, search, ranking or
the CLI's output. It sets two codecite binaries against each other:

```sh
git worktree add ../base origin/main && (cd ../base && cargo build --release --locked -p codecite)
cargo build --release --locked -p codecite
cd experiments/search-speed
uv run search-speed compare --base ../../../base/target/release/codecite \
  --head ../../target/release/codecite
```

- **Interleaved.** Every call runs once with each binary, back to back, in an
  order that is drawn per call and flips every round. The change is the
  median of the pairs' head/base ratios. The report gives the load at the
  start and the end.
- **codecite's commands only.** `codecite search` and `codecite def`.
- **Each binary has its own index**, built from scratch by that binary into
  `RUN_DIR/compare/<base|head>/`, so a change to indexing or the schema is
  measured too.
- **The tree settles before indexing.** A codecite from before #491 hashes, on
  every query, each file modified within 2 s of the index run. From #491 on a
  query reads only HEAD and git's index file, and reads that file whole once
  git has rewritten it. `compare` refreshes git's index and waits until
  nothing in the tree is that recent (side-by-side's `settle`), then indexes
  both arms.
- **What runs by default.** Warm on the five small history repositories,
  Keycloak and Kubernetes; cold on the five small ones only. Five timed
  rounds after an untimed one. `--repo` and `--state` pick others.
- **Bounded.** `--budget` (default 900 s) stops the comparison between two
  steps once it has gone over, and the report names what wasn't measured.
  `compare` then exits 1. `--call-timeout` kills a stuck call and records it
  as failed.
- **What it reports.** For the small repositories pooled and each large one,
  per state and command: both p50s over matched pairs, the change, how many
  pairs got faster and slower, and a two-sided sign test. A line is
  **faster** or **slower** when p < 0.01 and the change is at least 2%. A
  line with under 30 pairs gets no verdict (`too few pairs`): pairs made in
  the same round share the machine's state, and a handful can all lean one
  way by chance. The report names those lines and `compare` exits 1: a
  slowdown there would not show, so run more rounds or more repositories. It
  also names each line where no call worked with both binaries (`no pairs`)
  and exits 1: read the errors in `calls.jsonl`. Every
  question whose share of right answers differs between the arms is listed.
  `report.md`, `calls.jsonl` and `metadata.json` go to
  `RUN_DIR/compare/results/<time>/` (`--out` picks another).

## Rerun

```sh
cargo build --release --locked -p codecite
go install github.com/sourcegraph/zoekt/cmd/zoekt-webserver@v0.0.0-20261211025200-273b279f1963
cd experiments/search-speed
uv run search-speed label             # only when questions.json changes
uv run search-speed prepare           # a new run directory, or when indexing changes
uv run search-speed run               # the 5-minute plan
uv run search-speed run --full --detach   # the 30-minute plan; prints the pid and the log path
uv run search-speed score             # the correctness pass
uv run search-speed score --set work  # the questions shaped like real work
uv run search-speed docs              # docs/comparison.md's "Speed per lookup"
uv run pytest && uv run ruff check
```

- **zoekt** and `zoekt-index` are installed as `../side-by-side/README.md`
  says; `zoekt-webserver` comes from the same module (above).
- **The run directory** defaults to `$XDG_CACHE_HOME/search-speed` (else
  `~/.cache/search-speed`), private to you. `--run-dir` picks another.
- **The clones.** The history clones come from `evals/history/run.sh`;
  Keycloak, Kubernetes and Linux from `~/repos/<name>`.
- **`prepare`** builds each tool's index from scratch with side-by-side's
  `index_repo` and records its wall and CPU seconds, peak RSS and size on
  disk in `results/index.json`. `--repo` and `--tool` build a subset. An
  index still building after `--index-timeout` (600 s), or over
  `--index-memory` (16 GB), is killed, and `prepare` stops. codecite indexes
  last, once the tree has settled. `results/index.jsonl` holds the
  2026-12-03 run's timings.
- **`docs`** writes the section between the `search-speed:begin` and
  `search-speed:end` markers from `results/full/`, `results/score/` and
  `results/index.json`. It also writes `website/src/data/search-speed.json`,
  each tool's medians warm and cold, which the landing page reads. `--check`
  writes nothing and fails when either file is out of date; CI runs it, and
  tests in `tests/test_docs.py` do the same.
- **`summarize`** writes each `summary.md` again from the calls beside it.

## Results

The committed results are one run of each plan and one of each score pass:

- `results/quick/summary.md`: the 5-minute plan.
- `results/full/summary.md`: the 30-minute plan.
- `results/score/summary.md`: the score pass.
- `results/work/summary.md`: the questions shaped like real work. It is not
  part of `docs/comparison.md`.

`docs/comparison.md`, "Speed per lookup", is generated from them.
