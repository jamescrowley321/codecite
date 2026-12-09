# Embedding index and how agents are told about codecite

## Intent

codecite should give agents the basic help vectors give: finding code by
what it does when they don't know what it is called. That matters most on
private code no model was trained on, which is where codecite is going
(private code at scale, A/B against common tools). And the help only counts
if it reaches the agent: in the changed-kernel run (#384) Opus and Sonnet
called `codecite search` in 0 to 1 of 18 questions, so a better ranking
behind a command agents don't call helps no one.

Two questions, answered on two tracks in parallel:

1. **Engine.** Does an embedding ranking fused with BM25 find code from a
   description of its behaviour better than BM25 alone?
2. **Channel.** How does an agent have to be told about codecite, and
   through what, before it uses it?

Track B needs no new engine, so it runs on today's BM25 while track A is
built. When both are done, the best channel is run again with vectors on.

## Prior evidence

- Spike #411 (`experiments/hybrid-embeddings/`): on the history benchmark's
  206 PR queries, bge-small-en-v1.5 fused with BM25 by RRF (k 60, dense
  weight 0.5) lifted pooled Recall@10 from 0.74 to 0.78, no repository
  losing; the largest gains were on identity-model and identity-stack, and
  bge alone beat BM25 on identity-model (0.85 vs 0.77). Static model2vec
  models gained at most 0.02. bge cost 100 to 240 s per 1k chunks on a
  loaded machine.
- `2026-10-23-hybrid-retrieval-design.md`: for spec questions, the agent
  rewriting its query in the spec's terms beat every embedding, which is why
  design.md has vectors off. Code found by description in unfamiliar
  repositories was never measured.
- The changed-kernel three-arm run: tools offered by a prompt paragraph are
  rarely called by Opus and Sonnet; each offered tool raised median tokens
  30 to 160% even unused.

## Goals

- An opt-in embedding index in the Rust binary, fused with BM25 in one
  ranking that serves `codecite search`, the MCP `search` tool and
  `codecite assist` (the hook on the agent's own searches).
- A deterministic **describe benchmark**: queries that describe behaviour
  without naming anything, over the history benchmark's five repositories,
  scored as Recall@10 for BM25, dense and hybrid. It decides whether the
  engine ships.
- An agent **channel A/B** that measures, per channel, how often agents call
  codecite and whether pass rate, tokens or time change.

## Non-goals

- Vectors on by default. The index is opt-in until the describe benchmark
  and the channel A/B say otherwise.
- sqlite-vec or any vector database. A brute-force scan over int8 vectors is
  enough at the sizes measured; revisit when a corpus is too large to scan.
- Embedding the Linux kernel for the agent run. Track B uses the existing
  engine; the kernel's embedding cost is measured, not paid per run.
- The renamed-name hint ("this name survives only in comments"). It is a
  separate, later piece of work.
- Tuning the fusion weight per repository or language (design.md: one
  ranking on every repository).

## Anti-goals

- Any hosted embedding API, Python at runtime, or a model resolved by name or
  branch. Everything runs locally from a pinned file.
- Slowing the default path. With the field off, indexing and search cost
  what they do today, and the binary's default build carries no model.
- Blocking or rewriting the agent's Grep. The hook only adds context.

## Track A: the engine

### Model and runtime

- `candle` (pure Rust, Hugging Face's BERT implementation) with
  `tokenizers`, running bge-small-en-v1.5. No native runtime to fetch, link
  or pin, so the binary stays one file and the supply-chain gates (`deny`,
  `cargo auditable`) see every line. *(My call.)* If candle embeds more than
  twice as slowly as the spike's ONNX run on the same chunks, fall back to
  `ort` with `load-dynamic`, its `libonnxruntime` fetched and pinned exactly
  like the model (below); never `ort`'s default build-time download, which
  is unpinned. Not the `fastembed` crate: its downloader resolves models by
  name, which #109 rules out.
- Pinning per #109: the model's Hugging Face repo, a 40-hex commit and each
  file (ONNX model, `tokenizer.json`, config) with its sha256, as constants in
  code. Fetched once by plain HTTPS through the same fetch path document
  sources use (size cap, timeout, hashed while streaming), cached under
  `<cache dir>/codecite/models/<sha256>/` (0700), re-hashed before every
  load. A mismatch stops the run naming both hashes. Offline after the first
  fetch.
- Memory bound per #109: chunks truncated to 512 tokens, batches sized by a
  token budget, and a test asserting peak RSS stays under a stated bound.
- The embedding code sits behind a cargo feature, `embeddings`, so a build
  without it stays as it is. Release binaries build with it on.

### What is embedded

Definitions and document sections: the chunks codecite already makes, with
the chunk's path, symbol or heading, and text, cut to the token limit. The
builder measures whether embedding every chunk or only definition and
heading chunks wins on the describe benchmark, and reports both costs.

### Storage

Per #257, keyed by the hash of the exact text embedded:
`embedding(chunk_sha256 BLOB, model TEXT, vector BLOB, PRIMARY KEY
(chunk_sha256, model))` in the corpus file, int8 vectors. A reindex embeds
only texts not seen before; a refactor that moves code without changing a
chunk's text embeds nothing.

### Ranking

One ranking for every repository: BM25's final order (role weights and
symbol boosts applied) for its top 50 chunks, the dense top 200, fused by
RRF with k = 60 and dense weight 0.5 (the spike's best), then the existing
first-per-file and limit. With no embeddings in the corpus, search is BM25
exactly as today.

### Assist latency

`codecite assist` runs once per agent search, as a fresh process. It uses
the dense path only if loading the model and embedding the query stays
under 500 ms at p90 on the describe queries; otherwise assist stays BM25 and
the dense path serves `search` and MCP only. *(My call; `experiments/
assist-latency` holds the existing measurements.)*

### Switch and reporting

- A manifest field turns it on per corpus (name left to the builder, in the
  style of `docs/reference.md`). A work tree indexed without a manifest has
  a matching flag on `codecite index`.
- `codecite index` reports chunks embedded, chunks reused and embedding
  time, so the cost stays visible.

### Describe benchmark

- 40 queries per repository over blind-peer-review, codecite, identity-model,
  identity-stack and terraform-provider-descope, at the history benchmark's
  pinned commits. 200 in all.
- Each query describes a behaviour ("where is the PKCE verifier checked
  against the stored challenge?") and labels the file or files that
  implement it. A subagent writes them by reading the code; James reviews
  20 drawn at random before the benchmark is trusted (his decision). Each
  is mechanically checked: no
  query may contain an identifier, path component or symbol name that appears
  in its labelled files (split on case and underscores, words of four or more
  letters, a short allowlist of plain English words). Queries that fail the
  check are rewritten, not dropped.
- Scored by `codecite-bench` like the history benchmark: Recall@10 and MRR
  for BM25, dense alone and hybrid, per repository and pooled, plus index
  time and size with and without embeddings.
- Lives beside the history benchmark (`evals/describe/`, or a section of
  `evals/history/`, the builder's call) and runs in the `bench` job. The
  job caches the model and the embedding table across runs (Actions cache
  keyed by the model's sha256 and the pinned commits), so only a cold cache
  pays for embedding. *(My call.)*
- **Ships when** pooled hybrid Recall@10 beats BM25 on the describe
  benchmark, no repository drops by more than 2 queries (0.05) on it, and
  the history and retrieval benchmarks show no loss (James's decision: one
  query is 0.025, so a strict rule would let one noisy query veto it). Index time on the Linux kernel, on an idle
  machine, is reported either way.

## Track B: the channel A/B

On today's BM25 engine, no new code in codecite.

### Arms

| Arm | How the agent learns about codecite |
| --- | --- |
| `baseline` | It doesn't |
| `codecite` | Today's prompt paragraph: on PATH, the commands |
| `agents-md` | A section in the repository's own `AGENTS.md`, the way a user would write it: what codecite is, when it beats grep (plain-words questions, unknown names, large repositories), and the call order |
| `assist` | The hook on the agent's searches, no note anywhere (exists) |
| `plugin` | The codecite plugin: skill and hooks (exists) |

The `agents-md` arm is new: an arm in `config.ARMS` and a step that writes
the section into the task's repository in the sandbox before the agent
starts. Claude Code reads `CLAUDE.md`, not `AGENTS.md`, so the step appends
the section to `AGENTS.md` (creating it if absent) and makes sure a
`CLAUDE.md` imports it with `@AGENTS.md`, as this repository does. *(My
call.)* Its text is one fixed file in `evals/`, reviewed like a prompt.

`config.ARMS` holds pairs against `baseline`; how five conditions run
(one five-arm entry or several pairs) is the builder's call.

### Tasks

- The replay tasks on James's repositories (`replay-identity-model-908-v2`,
  `replay-identity-stack-449`, `replay-terraform-provider-descope-75-v2`,
  `replay-codecite-189-v2`): code no model knows well.
- The changed-kernel subset from #384, once it merges: `name-*` (8),
  `split-*` (3), `module-*` (5), `value-syn-retries` and `value-swappiness`.
  The replay tasks run first; the kernel subset is added when #384 is on
  main. *(My call.)* The fusion settings above come from #411's results and
  need nothing from its branch.

### Measures

Per arm and model: the share of runs that called codecite (or, for
`assist`, that the hook fired and added a block), pass rate, median tokens
and time, with the panel's usual intervals. Quick panel (Claude Code on
Haiku, Sonnet and Opus); arms with a usable signal are rerun at more epochs
before anything is concluded.

### After both tracks

The arm that gets codecite used most without losing on pass rate is run
again with the embedding index on, against the same arm on BM25, on the
replay tasks.

## Constraints

- design.md: one ranking without tuning, judged on unrelated repositories.
- AGENTS.md: deterministic benchmarks first and reported against main; a
  drop blocks unless James accepts it. Changes to search or output take the
  `eval` label. No client or outside project named.
- Specs and plans are frozen once merged; design.md is updated in the PR
  that lands the engine (the Vectors row and the Search section).

## Approaches considered

1. **Two tracks in parallel (chosen).** Track B answers the channel question
   now, on the existing engine, while track A is built; the winner is rerun
   with vectors. Chosen because adoption is the bottleneck whatever the
   engine does.
2. **Sequential**, engine first, then every agent arm with vectors. Simpler,
   but the channel answer waits for an engine it doesn't need.
3. **Python embedding sidecar first**, Rust later. Fastest to an agent
   result, but throwaway, and the engine belongs in the binary.

## Left to the builder

- The manifest field's and the flag's names.
- Every chunk or definitions and headings only, decided by the describe
  benchmark.
- Where the describe benchmark lives.
- The memory bound's figure, from a measurement.
- How the `agents-md` section is worded, within the table's content.
