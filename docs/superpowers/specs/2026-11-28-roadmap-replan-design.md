# Roadmap replan: codecite as a per-repo CLI

The exact GitHub changes are in
[`2026-11-28-roadmap-replan-issues.md`](2026-11-28-roadmap-replan-issues.md).
Nothing here is applied until James approves it.

## Intent

James changed direction on 2026-11-28:

> What about using this as a CLI and not just focusing so much on agents. How
> does it perform compared to grep find code graph etc from a performance
> standpoint. I also suspect smaller projects will have slimmer or worse
> performance due to os cache of files helping tools like grep.

> It also doesn't need to solve all problems. If it helps me out, then I am
> going to use it across my projects.

> I don't care about helping with license usage. [...] other tools and
> approaches make more sense like a configurable ACL on which licenses but
> even then that's kind of a layer up from what this is supposed to do.

> I also think it's still overfit in some ways with how it handles RFCs and
> specs.

> No I want the corpus separated per repo right now. [...] We will do many
> repos later.

On agents: "If we intercept those calls we will screw up basic search
operations." and "Do not block grep."

So codecite becomes James's own tool, used from a terminal in each of his
repositories, with agents as one consumer of the same CLI. The roadmap was
built for agents over pinned multi-source corpora with license classes, a
live LSP path, graph importers, embeddings and a remote MCP server. Most of
that is now out of the way of the thing James will actually use every day.

## Goals

- In any git repository, one command makes codecite ready, with no manifest to
  write, and commands run inside the repository find its corpus without being
  told.
- The index stays fresh without thought: codecite says when it is behind the
  working tree, and a git hook can keep it current.
- Measured, published speed against `rg`, `git grep` and CodeGraph on small
  and large repositories, warm and cold, so James knows when codecite is the
  better tool and when `rg` is.
- `callers`, `callees`, `impact` and `path` answer on every corpus, from
  tree-sitter at inferred confidence, and exactly where a trusted repository's
  SCIP indexer can run during `codecite index`.
- Core is chunk, search, grep, def, read and graph. Spec handling lives in its
  own crate behind `adapter = "spec"` (#191).
- Agents use the same CLI; the Claude Code hooks only add context.

## Non-goals

- License compliance: license classes, SPDX enforcement and per-path overrides.
  A configurable license ACL is a layer above codecite.
- Searching several corpora at once. One corpus per repository now; many
  repositories are a later phase (see Later).
- A live LSP provider, CodeGraph or Graphify importers, embeddings and a
  remote MCP server over OIDC.
- Replacing `rg` or `find` for plain text or file names. codecite answers
  ranked, cited, symbol-aware questions; `rg` stays the tool for a literal.

## Anti-goals

- Blocking, denying or rewriting an agent's Grep, Glob or `rg`. A hook may
  only add context beside the tool's own result.
- Requiring a daemon or file watcher. codecite stays a binary you run.
- A single global index over `~/repos`.
- Tuning ranking or chunking to one repository or one document family.

## Where codecite stands

The numbers below are from the repository, with their files.

- **Small repositories, warm.** On the five history benchmark repositories
  codecite answers in 4.5 to 11.9 ms median against `rg -n` at 6.4 to 10.5 ms,
  printing about 700 bytes against 26 to 519 KB
  (`evals/history/results/scorecard.md`, Cost per query). It is slower than
  `rg -n` on identity-model (11.9 against 9.2 ms). Recall@10 beats the grep
  baseline on all five, but on codecite's own repository a "most-edited files"
  baseline beats it, 0.86 against 0.57.
- **Large repositories.** Linux (1,369,055 chunks, 2.35 GB) indexes fresh in
  216 to 225 s and reindexes with no changes in 8.9 to 10.7 s; Kubernetes in
  50 s and 2.3 s (`experiments/fts-tuning/results/index.jsonl`). Exact-symbol
  search on Linux takes about 0.1 s p50 warm and, with the database evicted
  from the page cache, 3.2 s p50 and 5.4 s p95 after #308
  (`experiments/cold-cache-search/`). What is left cold is one `chunk` leaf
  and one `chunk_fts_docsize` leaf read per candidate chunk.
- **No `rg` baseline at scale.** Nothing measures `rg` or `git grep` on Linux,
  Kubernetes or Keycloak, warm or cold, and nothing measures any small
  repository cold. James's page-cache suspicion is open: on a small repository
  `rg` reads a few MB of source the OS already caches, while codecite reads a
  separate database file.
- **Graph.** With SCIP, `def` and graph queries take 4 to 8 ms against
  CodeGraph's CLI at 140 to 650 ms. Without SCIP, codecite has no edges: the
  tree-sitter-only corpus answered `unsupported` on all 48 edge cases
  (`experiments/graph-reuse/`). Producing the SCIP index is a manual step.
- **Setup friction.** A corpus needs a manifest at `corpora/<corpus>.toml`
  relative to where you run, every source needs `use`, every command takes
  the corpus name, and a 30-day `max_age_days` refuses queries without
  `--allow-stale`, which means nothing for a local checkout. `kind = "local"`
  already indexes a working tree as HEAD plus uncommitted changes, marking
  dirty files.
- **Spec layer in core.** `normative.rs`, `keyword.rs` (BCP 14), the spec
  citation forms, `requirements`, `diff`, `--only spec` and spec branches in
  `store/search.rs` live in `codecite-core`. `refactor/spec-crate` holds only
  an empty crate and a plan, idle since 2026-10-30.
- **Hooks.** `codecite hook claude` (#320) adds an assist block after Grep and
  Glob and never denies or rewrites the call; assist costs 12.5 ms median and
  46 ms p95 (`experiments/assist-latency/`). No test pins that it never
  blocks.

## Decisions with real choices

### Setting up a repository

1. **`codecite init` writes a manifest.** Keeps the manifest model; one more
   step and one more file per repository.
2. **No manifest needed (recommended).** `codecite index` inside a git work
   tree indexes it as a `local` source, the corpus named after the root
   directory. An optional `.codecite.toml` at the root holds `exclude` and
   `roles`; the SCIP switch lives in per-user config the repository can't
   set (open question 3). Every command run inside the tree resolves the
   corpus from the current directory, the way `corpora --for` does today, so
   `codecite search "retry backoff"` works with no corpus argument. Named
   manifests keep working for pinned git and document corpora.
3. **Document a manifest template.** No code, and the friction stays.

Option 2 removes both setup steps James would repeat across 19 repositories.
Its cost is a second way to define a corpus and a CLI grammar change (one
positional means the query, two mean corpus and query, and several whose first
isn't a known corpus are one unquoted query). A git worktree gets its own
corpus, named after its root.

### Keeping the index fresh

1. **Warn (recommended).** Record HEAD and a fingerprint of the dirty set
   (each dirty or untracked file's path, size and mtime, so a second edit to
   an already-dirty file counts) at index time. A query on a local corpus never refuses on age; it prints one
   `stale` line when HEAD moved or the working tree changed. A
   `codecite index --if-stale` exits fast when nothing changed and does not
   fail on a held lock: it leaves a rerun marker, and the lock holder
   rechecks freshness when it finishes, so a commit made mid-index isn't
   lost. Post-commit, post-checkout and post-merge hooks can run it in the
   background.
2. **Reindex before every query.** Always fresh, but a no-op reindex is 9 to
   11 s on Linux, and a query would write.
3. **A watcher.** Fresh and fast, but it is a daemon, an anti-goal.

Option 1 keeps a query read-only and bounded. Git sources keep
`max_age_days`; in a corpus mixing local and git sources each source is
judged by its own rule and the corpus is stale when any source is. A source
with no freshness record yet counts as stale.

### License classes

1. **Park.** Leave the code, move #258 and #259 to Parked. `use` stays
   required in every manifest and every result line keeps printing a class.
2. **Simplify (recommended).** `use` and `license` become optional. A source
   without `use` has no class: no class in the human output, no `instruction`.
   A source that sets `approach_only` or `quote` behaves as today, so the
   identity corpus and evals are unchanged. `add` keeps detecting the license
   but stops proposing `use`. Close #258; park #259.
3. **Remove.** Strip classes, instructions, SPDX detection and enforcement.
   Cleanest output, but it touches every result type, the MCP instructions,
   the identity corpus and the frozen eval tasks, and the work is thrown away
   if a layer above ever wants the signal.

Option 2 removes the daily friction for about one small issue and keeps a
door open for the layer above.

### Order of work

1. **CLI first (recommended):** Per-repo CLI, then Search speed, then graph,
   then the spec move. The `rg` benchmark is Per-repo CLI's first issue,
   since its answer decides how much speed work follows.
2. **Measure and tune first:** Search speed before setup. Faster, but James
   keeps writing manifests until it lands.
3. **Graph first:** the biggest gap against CodeGraph, but graph answers
   matter less than being able to run codecite in a repository at all.

## Milestones, in order

1. **Per-repo CLI.** The `rg`/`git grep`/CodeGraph benchmark
   (`experiments/cli-vs-rg/`) at small and large scale, warm and cold;
   indexing a repository without a manifest; the corpus from the current
   directory; freshness by changes; `index --if-stale` for git hooks; skipping
   minified, generated and vendored files (#250); optional license classes; a
   test that the hooks never block or rewrite; and `docs/design.md` rewritten
   to these goals, which also settles #253's `ATTACH` sentence.
2. **Search speed.** Driven by the benchmark: cut phase 1's per-candidate
   `chunk` and `chunk_fts_docsize` reads (one option is a covering table for
   the ranking columns, another is pre-cutting to FTS5's own rank, #251's
   fourth step; both judged on the benchmarks); the trigram grep index (#256)
   only if the benchmark shows `codecite grep` losing to `rg` at scale. If the
   benchmark shows small repositories losing cold, that becomes an issue here.
3. **M6 SCIP provider and graph tools** (kept, reordered): approximate edges
   from tree-sitter first (#237), so every corpus answers; then running a
   SCIP indexer for a trusted source during `codecite index` (#236, widened
   to a local source's working tree); then per-source symbols (#243); then
   `impact` and `path` (#235).
4. **Spec out of core.** #191: the spec layer moves to `codecite-spec` behind
   `adapter = "spec"`, nothing deleted, the identity corpus and history
   benchmark unchanged. Spec features stay in Spec adapter (later).
5. **Hardening** (ongoing, unordered): #244, #245, #265, #266, #267.

### Later

- **Many repos (later).** Indexing many repositories and searching across
  their per-repo corpora (fan out one query per corpus and fuse by rank, as
  #253 notes). Named now, planned when Per-repo CLI and Search speed land.
  Measured so far: five repositories index in one corpus in 3.86 s and 27 MB
  peak RSS into 116 MB (`experiments/many-repos/`).
- **LSP live provider (later).** M7 renamed. Its nine issues stay intact; with
  tree-sitter edges, SCIP during index and change-based freshness, a live
  language server is not needed for daily use.
- **Spec adapter (later)** keeps #35, #36, #170 and gains #270.
- **Parked** keeps the embedding issues (#95, #109, #159, #257), #85, #93 and
  #254, and gains #246, #259, #263, #306 and #307.

### Closed

- M1 to M4: no open issues; their work shipped.
- M5 Manifests and licensing: licensing is out of scope; #244 moves to
  Hardening, #259 to Parked, #258 closes.
- M8 CodeGraph and Graphify adapters: the graph-reuse experiment found no
  CodeGraph arm worth importing, and the milestone has no issues.
- M9 Embeddings and hybrid ranking: no issues; the embedding issues stay in
  Parked.
- M10 Remote MCP with OIDC: a hosted, multi-user surface is out of scope.
- General purpose: 18 of 20 issues shipped; its two plugin issues move to
  Parked.
- #37 (wiring into Claude Code by hand) is superseded by the Claude Code
  plugin (#320); #73 (round one on the old harness) by the Inspect quick-tier
  gate.

## How changes are judged

The A/B agent eval (`evals/`) stays the gate for changes to what agents see:
hooks, MCP and search output. Per-repo CLI and Search speed changes are
judged on the CLI benchmark and the history and retrieval benchmarks: no
retrieval loss on any repository, and no latency regression over 10% at p50.

## Open questions for James

1. **Gate.** Is "no loss on the CLI benchmark and the retrieval benchmarks"
   enough for a CLI change to merge, or should the A/B agent eval still gate
   every change to search and output?
2. **Licensing.** Simplify (optional classes, recommended), park, or remove?
3. **SCIP trust.** Indexers run build scripts, so a freshly cloned
   repository must never run one by default. Recommended: off by default,
   opted in per repository in per-user config (`~/.config/codecite/`) that a
   repository can't set; never trust `~/repos` wholesale, and never let a
   committed `.codecite.toml` turn it on. Hook-driven `index --if-stale` runs
   skip SCIP unless the repository was trusted that way. Agree?
4. **`.codecite.toml`.** Commit it in each repository, or keep it out of the
   tree (global gitignore, or under `~/.config/codecite/`)?
