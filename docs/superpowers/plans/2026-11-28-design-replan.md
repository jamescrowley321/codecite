# Design Replan — Implementation Plan

**Goal:** Bring `docs/design.md` and the README's opening in line with the
per-repo CLI replan, record the owner's answers to the replan's open
questions, and drop the `ATTACH` promise. Closes #334 and #253.

**Architecture:** Docs only. `docs/design.md` is the living design, edited in
place; the replan spec
(`docs/superpowers/specs/2026-11-28-roadmap-replan-design.md`) is the source
for the new Summary, Goals, Non-goals, Anti-goals and Milestones. Sections
that describe how the code works today (Data model, Corpus manifests and
licensing, Interfaces) keep describing the code: the code wins, so they
change only where they promise something the code doesn't do (`ATTACH`).
Behaviour the replan adds (no manifest, freshness by changes, optional `use`)
lands in those sections with the PRs that build it.

**Spec:** `docs/superpowers/specs/2026-11-28-roadmap-replan-design.md`.

## Global Constraints

- No status words (pending, done, blocked) and no private IDs; issues as
  `#N`, milestones by their GitHub names: Per-repo CLI, Search speed,
  M6 SCIP provider and graph tools, Spec out of core, Hardening, and the
  later ones (Many repos (later), LSP live provider (later), Spec adapter
  (later), Parked).
- Name no client or outside project. The history benchmark repositories are
  public corpora and stay.
- No Rust changes, so there are no new tests. The gates still run before the
  push (`cargo fmt --check`, `clippy`, `cargo test`, `cargo deny check`)
  because CI runs them on every PR.
- Bump `last_verified` in the front matter to 2026-11-28.

## Task 1: Summary and README opening

**Files:** `docs/design.md` (Summary, lines 1–20), `README.md` (title line
and first paragraph).

- Opening sentence and Summary lead with codecite as a CLI run inside a
  repository: one SQLite file per repository's corpus, ranked and cited
  answers from a terminal, agents as one consumer of the same CLI (and the
  MCP server).
- Keep the paragraph on every source being handled the same way and specs
  being one adapter (#191).
- README: the bold tagline and first paragraph lead with CLI use in a
  repository; agents follow as a consumer. Leave the rest of the README.

## Task 2: Goals, Non-goals, Anti-goals

**Files:** `docs/design.md` (Goals and Non-goals, lines 18–38).

- Goals from the spec: one command makes a git repository ready with no
  manifest and commands find its corpus from the current directory; the
  index stays fresh without thought (a `stale` line, a git hook running
  `index --if-stale`); measured speed against `rg`, `git grep` and
  CodeGraph, small and large, warm and cold; `callers`/`callees`/`impact`/
  `path` on every corpus (tree-sitter inferred, SCIP exact where a
  repository opts in); core is chunk, search, grep, def, read and graph,
  with spec handling behind `adapter = "spec"` (#191); agents use the same
  CLI and hooks only add context. Keep the existing goals that still hold:
  real cited text, no tuning to one corpus, provider and confidence on every
  edge, fully local.
- Non-goals: add license compliance (a license ACL is a layer above
  codecite), searching several corpora at once now, a live LSP provider,
  CodeGraph/Graphify importers, embeddings and a remote MCP server, and
  replacing `rg`/`find` for literals and file names. Keep the existing
  non-goals (no Elasticsearch API, no hosted service, no search server, no
  PHI, no log analytics, nothing shaped to one document family).
- New **Anti-goals** list: blocking, denying or rewriting an agent's Grep,
  Glob or `rg`; requiring a daemon or file watcher; one global index over
  `~/repos`; tuning ranking or chunking to one repository or one document
  family.
- **First users:** the owner, from a terminal in each of their
  repositories, and Claude Code working in them; keep the history benchmark
  repositories as the measured set.

## Task 3: Drop the `ATTACH` promise (#253)

**Files:** `docs/design.md` (Data model, "One file per corpus", line 340;
Decisions table, "Corpus layout" row).

- Replace "Cross-corpus queries use `ATTACH`." with: there is no
  cross-corpus query; searching across corpora is a later phase (Many repos
  (later)) by fanning one query out per corpus and fusing the results by
  rank, since BM25 statistics are per FTS table and scores from two corpora
  can't be compared.
- Corpus layout row: one SQLite file per corpus, one corpus per repository;
  revisit when searching across repositories becomes the common case.

## Task 4: Milestones

**Files:** `docs/design.md` (Milestones, lines 649–668).

- Rewrite the intro: GitHub milestones in order, each with its issues as the
  work; M1–M4 shipped, and M5, M8, M9, M10 and General purpose closed by the
  replan (one line each on why, from the spec's Closed list).
- The ordered list from the spec: Per-repo CLI (with its scope), Search speed,
  M6 SCIP provider and graph tools (tree-sitter edges first, SCIP during
  index for an opted-in repository, per-source symbols, `impact` and
  `path`), Spec out of core (#191), Hardening (ongoing).
- A **Later** sub-list: Many repos (later), LSP live provider (later), Spec
  adapter (later), Parked.
- Keep the "Learn:" bullets that still fit (SCIP: protobuf decoding and
  recursive CTEs; LSP: JSON-RPC and process lifecycles) and drop the ones
  for closed milestones only where the milestone itself goes. M1–M4's learn
  points move into the one shipped line or go.
- Fix the other references to old milestones: "Initial targets, to validate
  in milestone 4" (line 445) and the MCP transport row's "milestone 10".

## Task 5: Decisions

**Files:** `docs/design.md` (Decisions and open questions).

Add rows (Decision | Choice | Why | Revisit if):

- **Corpus per repository:** one corpus per git repository, named after its
  root, found from the current directory; many repositories are a later
  phase by fan-out and rank fusion. Why: the owner works one repository at a
  time; a global index is an anti-goal. Revisit if searching across
  repositories becomes daily use.
- **Hooks:** hooks only add context beside the tool's result; never deny,
  block or rewrite Grep, Glob or `rg`. Why: intercepting an agent's search
  breaks its basic searches. Revisit: never.
- **License classes:** `use` and `license` become optional; a source without
  `use` has no class; `approach_only` and `quote` behave as today; a
  license ACL is a layer above codecite. Revisit if that layer needs more
  than the class.
- **SCIP indexers:** run during `codecite index` only for a repository that
  opts in through `.codecite.toml`, since indexers run build scripts. Revisit
  if a cloned repository's opt-in proves unsafe.
- **`.codecite.toml`:** optional; may be committed or kept out of the tree;
  committing it is recommended. Revisit if per-user settings need to
  override a committed file.
- **How changes are judged:** a CLI change merges with no loss on the CLI
  benchmark and the retrieval benchmarks (history and retrieval); changes to
  search, ranking or CLI output still take the `eval` label for the agent
  A/B eval, per AGENTS.md. Revisit if the benchmarks miss a loss the A/B
  eval catches.
- **Freshness of a local corpus:** a query never refuses on age; it prints a
  `stale` line when HEAD or the dirty set changed; `index --if-stale` for git
  hooks; no watcher. Revisit if the stale line is ignored in practice.

Update the count sentence ("Twelve decisions…"). Open questions: drop the
two about Graphify (its adapter is out of scope) and the embedding-model one
(embeddings are parked); keep Windows support.

Cross-check: the Evaluation plan's gate text agrees with the new "How
changes are judged" row; edit the Evaluation plan's lead-in only if it
contradicts it.

## Task 6: Verify and commit

- `grep -n ATTACH docs/design.md` finds only the CodeGraph provider row's
  "attaches its SQLite" (the provider table describes M8's design and stays
  as history only if it is still accurate; if the importer is out of scope,
  mark that row's provider as not planned).
- `grep -n -i 'milestone [0-9]' docs/design.md` finds nothing stale.
- Read the four acceptance criteria against the diff.
- Gates: `cargo fmt --check && cargo clippy --workspace --all-targets
  --locked -- -D warnings && cargo test --workspace --locked && cargo deny
  check`.
- Commit: `docs(design): rewrite goals, milestones and decisions for the
  per-repo CLI replan (#334)`.
