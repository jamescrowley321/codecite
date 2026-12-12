# Benchmark audit

What measures codecite today, what each measurement compares it with, and
where the gaps are, ranked by how much closing them would change a decision
about codecite. Audited on 2026-12-08 against `main` at 7b61aa3, #417's branch
(`feat/embedding-index`, the describe benchmark) and `feat/codegraph-arm` (the
CodeGraph adoption run). Nothing here was rerun; every number is quoted from
the committed results named beside it, and every count was taken from the
committed files.

The worry it answers: codecite must not be judged mainly against `rg`. On
speed it mostly is. On quality it is judged mainly against a word-count
`git grep` ranking, which is weaker still, and the real competitors ran once.

## Inventory

| Measurement | What it measures | Compared with | Corpora and queries | How it runs | Known weaknesses |
| --- | --- | --- | --- | --- | --- |
| Retrieval benchmark (`evals/retrieval/`, `codecite-bench`) | Recall@1, Recall@10, MRR per class, chunk or spec-section level | Nothing: codecite alone, against a 0.8 Recall@10 target | One corpus: identity-model (Python, Go, Rust, TS) plus 39 OAuth/OpenID spec documents. 122 hand-labelled queries: 77 spec (44 plain-words), 45 code (15 each symbol, usage, behaviour) | CI `bench` job, every non-docs PR; step summary only | No baseline; one domain; spec-heavy; labels written by the owner and agents. BM25 today: 0.48 Recall@10 overall, 0.82 code, 0.29 spec, 0.05 spec-plain (#417's `retrieval-bm25.txt`), far from the 0.8 target. `docs/design.md` said 100 queries (fixed in this PR) |
| History benchmark (`evals/history/`) | Recall@1, Recall@10, MRR at file level; a cost table of output bytes and ms per query | `git grep` ranking files by how many query words they hold; popular-files floor (commits up to the pin, since #412); `rg -n` and `rg -l` for cost | The owner's five public repositories (Python, Go, Rust, JS, TS, Terraform), 1.4k to 9.9k chunks each. 206 queries mined from merged PRs (32 to 48 per repository): PR title or closing issue as the question, changed files as the answer | CI `bench` job, every non-docs PR | Small repositories, one author, mostly agent-written PRs: 142 of 206 titles carry a conventional-commit scope and 33 name a path or file. The grep baseline is a strawman no agent uses. File-level only. Also the set ranking changes were tuned on (`experiments/one-ranking/`, role weights in `docs/design.md`). The job fails only if a run breaks, not on a loss (#390 open) |
| Describe benchmark (#417, `evals/describe/`) | Recall@10, MRR at file level, BM25 against dense against hybrid; index time and size; cost per query | BM25, dense alone, `rg -l` for cost | The same five repositories. 200 plain-words questions, 40 per repository, written by an agent that read the code; a lint rewrote any that leaked a label's name | By hand; results provisional until the owner reviews a 20-query spot check | Labels from one model, which may share phrasing with an embedding model; no human-written questions; same repositories as the tuning set; one machine at load 8 to 15 for timings. Hybrid +0.035 Recall@10 pooled (7 of 200 queries) |
| A/B agent eval (`evals/inspect/`, `evals/tasks/`) | Pass rate on hidden tests, tool use, tokens, wall time, 95% bootstrap intervals | Baseline arm (Claude Code with its own Grep, Glob, Read, Bash); optional CodeGraph arm (`-T arms=tools`), reported, never gated | 12 tasks: 3 hand-built identity tasks, `house-rules` at three corpus sizes, `spec-questions` (59 questions), 7 replays of the owner's PRs. Claude Code on Haiku, Sonnet, Opus; 5 epochs quick, 10 full | CI on the `eval` label, or by hand; at most 6 runs a day | 5 runs per arm per cell gives wide intervals. In the agent-channels run (#414) Sonnet and Opus never called codecite in any arm (0 of 15 each), so their pass rates measure adoption, not retrieval. Every corpus is the owner's |
| Agent channels (`feat/agent-channels`, `experiments/agent-channels/`) | Whether agents call codecite under five ways of telling them, and pass rate, tokens, time | Baseline, and codecite told by prompt, `AGENTS.md`, assist hook, plugin | 4 replay tasks, 3 models, 5 epochs: 300 runs | By hand | Same tasks and power as above |
| CodeGraph adoption (`feat/codegraph-arm`, `experiments/codegraph-adoption/`) | Tool use, hook injection size, pass rate, tokens, time | CodeGraph 1.6.7 as installed, with and without its prompt hook; codecite with CodeGraph-style instructions | Same 4 replay tasks, 3 models, 5 epochs: 300 runs | By hand | "No arm moves pass rate in a way 5 epochs can show" (its own words); 9 of 120 starred intervals, none following tool use |
| search-speed (`experiments/search-speed/`) | Latency p50/p95 cold, warm and hot (MCP over stdio); output bytes; index seconds and database bytes | `rg -n`, `rg -l`, `git grep`, `codegraph query`, `codegraph explore` (CodeGraph 1.6.0) and its MCP server | 3 large repositories (Linux C, Kubernetes Go, Keycloak Java; 9 to 10 questions each) and the 5 history ones (7 each): 57 single-token questions in 5 classes | By hand on one machine (Core Ultra 9 185H, 22 threads), quiet-wait; results feed `docs/how-it-works.md` | Latency only: no check that the fast answer is the right one. Single tokens only, no natural-language query. One machine. No indexed competitor, so a cold scan is set against an index. Hot measures BM25 only; MCP with embeddings never ran |
| Change frequency, Probe, Semble, Codanna (#410, `experiments/change-frequency-prior/`) | Recall@10 and Recall@1 on the history benchmark; rough per-call time | Probe 0.6.0, Semble 0.9.0 (all files, code only), Codanna 0.18.0, Semble-style embedding fusion, co-change | The history benchmark's 206 queries | By hand, once | The strongest quality comparison codecite has, but run once, on the small repositories only, each tool at its defaults through its CLI. Probe's row on one repository measures a panic. Pooled Recall@10: codecite 0.74, Semble (all files) 0.67, popular 0.62, grep 0.49, Probe 0.41, Codanna 0.33 |
| Hybrid embeddings spike (#411, `experiments/hybrid-embeddings/`) | Recall@10 of BM25, dense and RRF fusion at several weights | BM25 alone | History benchmark | By hand | Weight chosen on the benchmark it is reported on |
| Spec retrieval (`experiments/spec-retrieval/`) | Recall@10 per class for embeddings, lexical variants, rewrites, rerankers, sparse expansion | BM25 | Retrieval benchmark's spec queries | By hand | Variants chosen on the reported set; simulated rewrites |
| Generic retrieval (`experiments/retrieval-generalization/`) | Hit@1, Hit@10, MRR@10, and which layer each miss comes from | `codecite def` against `search`; CodeGraph | 105 hand-written cases on Linux, Keycloak (development) and Django, ripgrep, Excalidraw (evaluation) | By hand, once | The only dev/eval split anywhere; 15 behaviour queries on the evaluation side |
| Graph reuse (`experiments/graph-reuse/`) | Precision and recall of callers, callees, references | CodeGraph, SCIP | Django, ripgrep, Excalidraw | By hand, once | Audited cases per repository number in the tens |
| Search speed experiments (`cold-cache-search/`, `fts-tuning/`, `grep-timing/`, `assist-latency/`, `local-freshness/`) | Latency of one change before and after; fresh and no-op index time and size; page reads | The previous binary | Linux, Kubernetes, Keycloak, FHIR, identity corpus | By hand | Before/after only; indexing peak RSS recorded, but FHIR's varied sevenfold between runs (`fts-tuning`) |
| Many repos (`experiments/many-repos/`) | Index time and memory of one corpus of five repositories | Nothing | The five history repositories | By hand, once (2026-10-30) | No quality measure; small |
| Rework (`experiments/rework/`) | Review rounds and spec or convention findings per PR, by whether the plan cited codecite | PRs whose plans didn't cite | The five history repositories' merged PRs | By hand, observational | Not a controlled comparison, by its own account |
| CodeGraph kernel, missed definitions, spec crate (`experiments/`) | Extraction parity and index content | CodeGraph's kernel, the previous binary | Linux, Keycloak, Django, Excalidraw, ripgrep, history repositories | By hand | Parity checks, not retrieval quality |

## Gaps, ranked by the decision they would change

### 1. Quality has never been measured where codecite says it is going

The direction is precision on private code at scale. Every quality number
that decides anything comes from the owner's own small repositories: the
history and describe benchmarks' five repositories hold 1.4k to 9.9k chunks
each, and the retrieval benchmark is one identity corpus. The large
repositories (Linux, Kubernetes, Keycloak) appear only in speed runs, with 9
or 10 single-token questions each, and in the 105-case generic benchmark,
run once. No quality number exists for a 100k+ file repository, a monorepo,
a corpus of many repositories, or a language beyond Python, Go, Rust,
JS/TS and Terraform (Java and C only in the generic cases; no C#, C++,
Kotlin, Ruby or PHP).

The labels share an author. 142 of 206 history queries are
conventional-commit titles whose scope often names a directory (`fix(post)`,
`test(e2e)`), and most of those PRs were written by agents in one house
style: 183 of the 200 newest merged PRs across the five repositories carry
an AI provenance note. The describe questions were written by one model. A private codebase's
PR titles and an engineer's questions read differently.

Decision it changes: whether the results so far say anything about the
target user. A drop at scale would reorder the roadmap more than any other
finding.

Cheap fixes: the history miner already takes any `OWNER/REPO`. Mining
public repositories with human-written PRs, large and in other languages,
gives labels nobody here wrote. SWE-bench Verified and Lite (MIT) give
file-level localization labels on 12 Python repositories with published
BM25 and agent localization numbers to compare with, and LocBench
(LocAgent, Apache-2.0) adds issue types beyond bug fixes.

### 2. The quality baselines are too weak, and the real competitors ran once

In CI, codecite's quality is compared with a `git grep` that ranks files by
how many query words they hold, and with a query-blind popular-files floor.
The retrieval benchmark has no comparator at all. Beating those says
codecite ranks better than no ranking.

The tools an agent could install instead (Probe, Semble, Codanna) ran once
in #410, at their defaults, on the small repositories. Semble came closest
(0.67 against 0.74 pooled). None is rerun on a change, so a ranking change
could fall behind Semble without anyone seeing it. Never measured on
quality: an indexed code search engine (zoekt), a plain BM25 over whole files
(the baseline of SWE-bench and most IR papers, which isolates what chunking,
role weights and the name boost add), a local hybrid tool (ck, SeaGOAT,
grepai), an LSP-backed symbol tool (Serena) for `def` and `refs`, and an
agent-like grep (keywords an LLM picks from the question, then `rg`), which
is what the baseline arm actually does.

Decision it changes: whether codecite's ranking is worth building on, and
whether #417's hybrid beats the existing hybrid tools or only codecite's own
BM25.

### 3. The agent eval can't show whether codecite helps

The gate is pass rate. In the agent-channels run, Sonnet and Opus called
codecite in 0 of 15 runs each, in every arm; the CodeGraph adoption run got
Sonnet to 5 of 15 only with CodeGraph-style instructions. A pass-rate
comparison where the tool is not called measures the prompt, not retrieval.
With 5 runs per cell, the CodeGraph adoption run found no arm that moves
pass rate. Every task's corpus is the owner's.

What is not measured: per-call retrieval inside real agent sessions. The
transcripts hold every Grep, Glob and Read the baseline agent made and the
file it went on to edit. Replaying each search intent through codecite and
the other tools, and scoring whether the edited file came back first, would
compare codecite with the agent's own tools on the questions agents really
ask, deterministically and with no model spend. A forced-use arm (codecite
in place of Grep) would bound what retrieval can do once adoption is solved.

Decision it changes: #416 (adoption levers) and whether agent evals should
gate anything before adoption is fixed.

### 4. Tuning and testing share one set, and the stats can't tell one query from a trend

Role weights, the docs weight and `NAME_BOOST` were chosen on the history
benchmark (`experiments/one-ranking/`, `docs/design.md`), the change-frequency
prior and fusion weights were swept on it, and #417's ship rule is judged on
it and on the describe benchmark over the same five repositories. Only the
generic retrieval benchmark keeps development and evaluation repositories
apart. The history benchmark is now a development set used as a test set.

Per repository, 32 to 48 queries means one query moves Recall@10 by 0.02 to
0.03, and the rule "no loss on any repository" flips on one query. No
comparison reports a paired test or an interval; "noise" is judged by eye
(the +0.02 fusion gain in #410). The `bench` job fails only when a run
breaks, so a regression merges unless a reviewer reads the summary (#390).

Decision it changes: every ranking change, including #417. Fix: a held-out
set of mined repositories no sweep may touch, the number of queries won and
lost on every comparison with a paired sign test or bootstrap interval, and
#390.

### 5. Speed gaps that block open decisions

- **MCP with embeddings has never run.** #417's open question is a 250 to
  275 ms model load per CLI process. A long-lived `codecite mcp` loads the
  model once, so the hot path may cost a few ms. search-speed's hot state
  measures BM25 only. This one run could settle #417's speed question.
- **Embedding index time at scale.** 1,373 s for identity-model's 9.9k chunks
  on a loaded machine; Linux has 1.37M chunks, about 140 times as many. #419 asks the
  question; no number exists.
- **Incremental reindex after an edit.** fts-tuning measures fresh and no-op
  runs; nothing measures reindexing after a commit that touches a few files,
  which is what a git hook pays on every commit.
- **No indexed competitor.** search-speed sets an index against scanners. zoekt
  is the fair opponent on large repositories cold and warm, for latency, for
  index time and for index size (codecite's Linux database is 2.4 GiB).
- **Latency without correctness.** search-speed times calls but doesn't check
  whether the answer is in the output, so a fast wrong answer counts the same
  as a fast right one. Single-token questions also leave out the
  natural-language queries `search` exists for.
- **One machine.** Every speed number is from one 22-thread laptop. A 4-vCPU
  CI runner or a slow-disk machine may change the cold results, the ones
  where codecite loses.

### 6. The metrics favour recall, the direction says precision

Every decision is made on Recall@10 at file level. The direction is
precision, and a citation is a line range. Not measured:

- Recall@1 and MRR are reported but never decide anything; history
  Recall@1 is 0.25 to 0.41.
- Whether the cited line range holds the answer. fts-tuning checks that every citation resolves through `read`, not that it is the right span. A history PR's diff hunks
  give line-level answers for free: score whether a returned span overlaps a
  changed hunk.
- Bytes read before the first right answer, the same metric for every tool
  (codecite's 5 hits, `rg -l`, Semble's chunks), which joins cost and
  precision.

### 7. Smaller gaps

- Memory: fts-tuning records indexing's peak RSS (Linux 77 MB), but FHIR's
  varied sevenfold between two runs; a long-lived MCP server's memory and
  embedding memory (#109) are not measured.
- Many repositories: one index run of five small repositories, no query.
- The cost table in CI runs on shared GitHub runners; its times are a rough
  level, not a comparison.
- The retrieval benchmark's 0.8 target is far from today's 0.48, driven by
  44 spec-plain queries that the MCP description handles by asking the agent
  to rewrite. The benchmark doesn't score the rewritten form, so its headline
  number understates what agents see.

## Comparators

| Tool | Kind | Licence | Offline | Measured today | Worth adding for |
| --- | --- | --- | --- | --- | --- |
| ripgrep | Scan | MIT / Unlicense | Yes | Speed, cost | Keep, as the floor for speed |
| `git grep` | Scan | GPL-2.0 | Yes | Speed, history quality (word-count ranking) | Keep as the floor |
| Claude Code Grep, Glob, Read | Agent default | Proprietary | Yes (local tools) | Only as the agent eval's baseline arm | Per-call replay (gap 3): the comparator that matters most |
| zoekt | Trigram index with ranking and ctags symbols | Apache-2.0 | Yes | Never | Quality and speed at scale, index time and size: the one indexed, ranked engine in this list |
| ast-grep | Structural search | MIT | Yes | Never | `def` and `refs` precision with a pattern; not a free-text tool |
| Universal Ctags | Symbol index | GPL-2.0 | Yes | Never | A `def` floor that every editor has |
| livegrep | Regex index | BSD-style (GitHub reports no SPDX id) | Yes | Never | `codecite grep` against an indexed grep (#256); lower priority than zoekt |
| Plain BM25 over files (SQLite FTS5 or tantivy) | Baseline | n/a | Yes | Never | Isolates what chunking, roles and name boost add; SWE-bench's baseline |
| Semble | Static embeddings plus BM25 | MIT | Yes | Once (#410), closest at 0.67 | A standing comparator on history and describe |
| ck | Local hybrid BM25 and embedding grep | Apache-2.0 | Yes | Never | The like-for-like opponent for #417's hybrid |
| SeaGOAT | Local embedding search | MIT | Yes | Never | A second local semantic tool |
| grepai | Local embeddings (Ollama) and call graphs | MIT | Yes, with Ollama | Never | Semantic search and graph in one; overlaps ck |
| Claude Context | Embedding MCP | MIT | Only with a local Milvus and embedder | Never | Widely installed with Claude Code; heavy to run offline |
| mgrep | Semantic grep | Apache-2.0 | No (hosted embeddings) | Never | Out: not offline, can't run on private code |
| Probe | Query-time BM25 over tree-sitter | Apache-2.0 | Yes | Once (#410), 0.41 | Rerun once its YAML panic is fixed |
| Codanna | Symbol index, semantic search, MCP | Apache-2.0 | Yes | Once (#410), 0.33 | Its `find_symbol` and call tools against `def` and `graph` |
| CodeGraph | SQLite symbol and call graph, MCP | MIT | Yes | Speed, graph reuse, agent arms | Keep in the agent eval |
| Serena | LSP-backed symbol tools over MCP | GPL-3.0-or-later (its LSP client MIT) | Yes | Never | The most-installed symbol MCP: `def`, `refs`, an agent arm beside CodeGraph |

Running a GPL tool as a separate process in a benchmark puts no licence
obligation on codecite.

## Proposed issues

In priority order; none is filed.

1. **feat(evals): mine the history benchmark from public repositories at scale, kept held out.**
   Run `codecite-history-mine` on 6 to 10 public repositories with human-written PRs, large and in Java, C#, C++, TS and Python, and freeze them as a test set no sweep reads. Report them apart from the five tuning repositories.
2. **feat(bench): standing quality comparators on the history and describe benchmarks.**
   Add plain BM25 over files, zoekt and Semble as `codecite-bench` engines beside `--grep` and `--popular`, so every ranking change is scored against them. CI runs the cheap ones; zoekt and Semble run by hand with committed results.
3. **feat(evals): replay the baseline agent's own searches through codecite.**
   From existing transcripts, take each Grep, Glob and Read intent and the file the agent then edited; score codecite, `rg` and the tools above on them. Deterministic, no model spend, the agent's real questions.
4. **perf(bench): measure MCP search with embeddings, and embedding index time on a large repository.**
   Add a hot hybrid state to search-speed and one embedding index run of Kubernetes or Keycloak. Settles #417's speed question and sizes #419.
5. **ci(bench): report won and lost queries with a paired test, and fail on a regression.**
   Extends #390: each comparison lists the queries that flipped and a sign-test p-value, and the job fails when a repository loses beyond it.
6. **feat(bench): add zoekt to search-speed, with correctness and natural-language questions.**
   Time zoekt cold, warm and as a server, record index time and size, check each call's output for the labelled answer, and add a class of multi-word questions.
7. **feat(bench): score cited line ranges against PR diff hunks.**
   Line-level precision on the history benchmark, plus bytes read before the first right answer, for every engine.
8. **feat(evals): SWE-bench Verified file localization as an external benchmark.**
   Its issues and gold files on 12 Python repositories, scored at file level, so codecite has a number comparable with published BM25 and agent localization results.
9. **perf(bench): time reindexing after a small commit.**
   Fresh, no-op and a 1-to-10-file commit on Linux, Kubernetes and a history repository, with peak RSS measured over several runs.
