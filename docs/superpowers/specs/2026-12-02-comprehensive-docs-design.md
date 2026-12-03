# Comprehensive documentation: how it works, roadmap and Linux examples

## Intent

The README and usage guide now say plainly what codecite does (#368), but
nothing explains, for a user, what codecite builds when it indexes, or where
it is going. The only explanation of the indices is `docs/design.md`, which
is written for someone changing the code: SQL schemas, migration rules,
crate names. The roadmap is split between design.md's Milestones section
and nine GitHub milestones. The landing page's example searches codecite's
own source with a single `search`, which tells a visitor nothing.

James wants documentation that explains the indices and the roadmap, with
examples drawn from the Linux kernel, which the experiments already measured
in depth. The spec and licensing features are deliberate while he builds;
the docs present them as part of the product, never as something to hide.

**Reader:** a developer who found codecite through one of James's
open-source repositories and wants to try it, and James himself, using it
daily. `docs/design.md` stays the builder's document.

## Goals

- A **How it works** page that explains each index for that reader: what it
  is, when it is built, what it answers, what it costs and where it stops,
  with Linux numbers.
- A **Roadmap** page: where codecite is going, milestone by milestone, why
  in that order, and what was dropped and why, linking each GitHub milestone
  for progress.
- A **landing page** built around a Linux story that shows what codecite
  does well today: a search by name puts the definition first where `rg`
  returns every call site, `read` returns its exact lines, and `def` lists
  every definition of an ambiguous name.
- **Focus on what works.** Examples show what codecite does well. Each known
  weakness gets one plain sentence on How it works and a link to the GitHub
  issue that tracks it, never an example built around the failure.
- The README and usage guide examples move to Linux, so the whole site tells
  one story.
- Every example is real output, and one script regenerates it.

## Non-goals

- Restructuring the site into tutorials, how-tos, reference and explanation,
  or a page per command (approach B below).
- Live milestone progress on the roadmap page (deferred; see Approaches).
- Changing codecite's behaviour. Where the docs find the code and design.md
  disagree, the code wins and design.md is fixed in the same PR.
- New benchmarks. Numbers come from the committed experiments, or from the
  run that regenerates the examples.

## Anti-goals

- Status words (in progress, done, next up) in any doc. AGENTS.md keeps
  status in issues and milestones.
- Invented output, or output edited by hand beyond cutting lines with `…`.
- Hiding or apologising for the spec, licensing or guidance features.
- Plain-words (descriptive) queries as examples. On Linux they miss:
  `read file userspace buffer` puts `vfs_read` 3,179th
  (`experiments/retrieval-generalization/results/per-query.jsonl`). Search
  by name hits at rank 1 on every measured repository. #372 tracks the gap.
- Naming any client or outside project other than the public corpora
  codecite indexes. Some local corpora on James's machine have client names;
  none may appear in docs or committed outputs.

## Constraints

- The site renders the living docs in place (`website/docusaurus.config.ts`
  `include`, `DOC_SLUGS`, `website/sidebars.ts`). A new page needs all three
  plus a footer link where the others have one. Broken links and anchors
  fail the build.
- The agent snippet stays in `docs/usage.md`: `crates/codecite/src/hook.rs`,
  `evals/src/codecite_evals/task.py` and `scripts/ci-docs-only.sh` read it
  from there.
- **Linux is GPL-2.0-only.** The experiments' manifests mark it
  `use = "approach_only"`, so every result carries the line
  `instruction: Describe the approach in your own words; never copy this
  text or code. …`. The examples show it. Quoted kernel text in the docs is
  kept to a few lines per example (function signatures and doc-comment first
  lines), as search's one-line-per-hit output already does.
- **Linux has no SCIP index.** `scip-clang` needs a configured kernel build
  (`experiments/graph-reuse/`), so `refs` and `graph` answer `no_graph` on
  Linux today. The graph examples come from a Rust repository with a
  `rust-analyzer scip` index. ripgrep is the default: it is already pinned in
  `experiments/retrieval-generalization/corpora.toml`.
- **Linux has no RFCs.** Spec examples stay on the identity corpus
  (`docs/specs.md`).
- **Cost of the Linux corpus:** the clone is several GB, `codecite index`
  takes about 225 s and the corpus file is about 2.3 GB
  (`experiments/fts-tuning/README.md`). There is no Linux corpus on this
  machine now. The regeneration script is run by hand, never in CI.
- The pin is `7d0a66e4bb9081d75c82ec4957c50034cb0ea449`, #255's, so the
  examples line up with the questions and numbers in
  `experiments/retrieval-generalization/` and `experiments/fts-tuning/`.
- Examples use today's CLI (`codecite <command> <corpus> …`). Per-repo CLI
  (#336, #337) will drop the corpus argument; the regeneration script makes
  that rewrite one re-run (my call: ship now rather than wait).
- No embedding code exists in the workspace (no `fastembed`, `sqlite-vec` or
  `chunk_vec`). design.md's Indexing pipeline step 8 and its Architecture
  diagram describe optional vectors as if built. How it works says they are
  not built and links the parked work. design.md is corrected in the same
  PR.

## Approaches

- **A. Add two pages to the current site and move the examples to Linux.**
  `docs/how-it-works.md` and `docs/roadmap.md` join the living docs; the
  landing page, README and usage guide take Linux examples. About six files
  plus the regeneration script. **Chosen by James.**
- **B. Restructure the site** into tutorials, how-tos, reference and
  explanation, with a page per command and per index. The most thorough,
  but about 20 pages to keep in step with a fast-changing tool, and the
  site's own design spec (`2026-11-23-docusaurus-site-design.md`) rejected a
  page per command as reading worse.
- **C. Split `docs/design.md`** into a reader's half and a builder's half.
  Fewer files, but design.md is where decisions are made, and tutorial prose
  makes it worse at that job.

A variant of A's roadmap, the site build pulling each milestone's open and
closed counts from the GitHub API, was set aside: an API call per build, an
unauthenticated rate limit, for little gain while the static page is fresh.
Revisit if the roadmap page goes stale.

## Design

### Site order

Overview (README), Using codecite, How it works, Reference, Specs, Roadmap,
Evaluation, then Project: Design and the specs-and-plans link. The footer's
Docs column gains How it works and Roadmap.

### `docs/how-it-works.md`

Opens with the shape: one SQLite file per corpus, built by `codecite index`,
read by every command, nothing running between commands. A short diagram:
sources → walk → chunk → indices → commands. Then one section per index,
each answering the same questions in the same order: what it is; when it is
built; which commands read it; what it costs on Linux; where it stops.

1. **Files and citations.** What gets in and what never does (git-ignored,
   deny-listed secrets, symlinks, binaries, over 1 MiB); a local source as
   `HEAD` plus uncommitted changes, marked `dirty`; git sources pinned at a
   commit, documents by sha256; why a citation names the commit; freshness
   (`max_age_days`, `--allow-stale`, `pins_stale`).
2. **Chunks.** tree-sitter splits code at definitions (the eight languages);
   Markdown and HTML at headings; anything else in 60-line windows. Linux:
   about 91,000 files, 1.37M chunks.
3. **The text index.** Identifier splitting (`validateToken` →
   `validate`, `token`, `validatetoken`), SQLite FTS5 with BM25, the column
   weights (symbol 10, path 5, text 1), role weights (source 1, docs 0.8,
   examples 0.6, tests 0.4), the ×3 name boost and its three-definition
   limit, one ranking across code, docs and specs. A worked example: how
   `vfs_read` reaches its definition first (`fs/read_write.c`) out of every
   chunk that mentions it, by the column weights and the name boost.
   Linux latency from the regeneration run, warm, beside the experiments'
   cold figures (cited by path); Search speed is the milestone for it.
4. **Grep.** No separate index: a line-by-line scan of the stored text,
   unranked, in index order. When `rg` on the checkout is just as good;
   why the cited form helps. The trigram index (#256) on the roadmap, only
   if the benchmark shows `grep` losing to `rg` at scale.
5. **Symbols.** Definitions from tree-sitter, with kind, name and lines;
   `def` matching exactly, dotted names, ambiguity listed and never guessed.
   Linux: about 884,000 C definitions; `def linux probe` as the ambiguous
   example.
6. **The call graph.** SCIP: what a SCIP file is, that codecite reads one
   and never runs the indexer (today), providers and confidence on every
   edge, `refs`, `graph callers` and `graph callees`. The Linux gap
   (`no_graph`, and why: `scip-clang` needs a configured build), the ripgrep
   example that works, and the roadmap's tree-sitter edges (#237) that will
   answer on every corpus.
7. **Spec sections and guidance rules.** One short section each: they are
   documents split by their own structure (numbered sections and steps;
   headings as rules) and indexed as sections, so search, grep, read and
   cite work on them unchanged. Links to `docs/specs.md` and the reference's
   guidance sections.
8. **License classes.** One short section: what `use` means, why Linux
   results carry the `instruction:` line, and that classes are a signal for
   a layer above codecite, which does no license enforcement (design.md's
   License classes decision; #340 makes them optional).
9. **Limits, and where they are tracked.** One plain sentence each, with a
   link: descriptive queries rank the answer low (#372); no call graph on C
   repositories without a configured build, Linux included (#237, #236);
   search latency at Linux's scale (Search speed milestone); vectors not
   built (parked, #95); LSP parked.

Numbers: counts (files, chunks, definitions), index time and warm latency
come from the regeneration run, so `--check` covers them and they match the
binary the docs describe. Cold-cache latency and comparisons with CodeGraph
are quoted from the experiments, cited by path, and labelled with the
experiment's date (my call).

### `docs/roadmap.md`

Narrative, no status words. Sections:

- **Where codecite is going**: the goals from design.md's Summary, in a
  paragraph: any git repository with no manifest, fresh without thought,
  measured against `rg`, a graph on every corpus.
- **The order, and why**: one subsection per open milestone in design.md's
  order (Per-repo CLI, Search speed, M6 SCIP provider and graph tools, Spec
  out of core, Hardening): what it delivers for a user, why it comes there,
  and a link to its GitHub milestone.
- **Later**: Many repos, LSP live provider, Spec adapter, Parked, each with
  the condition that would bring it forward.
- **Dropped, and why**: M5 Manifests and licensing, M8 CodeGraph and
  Graphify adapters, M9 Embeddings, M10 Remote MCP. One line each, from
  design.md's Milestones paragraph. M5's line says license *compliance*
  moved a layer up; the `use` classes stay as a signal (#340).

design.md's Milestones section is replaced by a two-line pointer to
`docs/roadmap.md`, so the order lives in one place (my call, to avoid two
copies drifting). design.md keeps its Decisions table.

### Landing page (`website/src/pages/index.tsx`)

- **Hero terminal**: a two-step Linux story. `codecite search linux
  vfs_read` with its hits, the definition first and the `instruction:` line
  included, then `codecite read` of that citation, cut to a few lines.
- **"Next to grep"**: a short side by side. `rg -n vfs_read` on the checkout
  returns every mention (count from the run), while `codecite search` and
  `codecite def` return the definition first, cited.
- **"No guessing"**: `codecite def linux probe` with its count and the first
  few definitions, marked ambiguous.
- The citation anatomy section uses a Linux citation.
- The points keep their four titles; their bodies take Linux numbers where a
  number helps (chunks, index time, search latency).
- The doc cards gain How it works and Roadmap.
- The example data stays in TypeScript constants at the top of the file, as
  now, copied from the regeneration output.

### README and usage guide

The README's opening example becomes the Linux search. The quick start keeps
"index the repository you're in" (a local manifest), since that is how a
reader starts; its outputs stay a real run of a small repository. The usage
guide's search, grep, read and def examples move to Linux, with the
`instruction:` line shown once and explained in one sentence.

### Regenerating the examples

A uv script with Click (`scripts/docs-examples/`, following the repository's
bench-harness convention: no shell wrappers) that:

1. clones or reuses Linux at the pin and ripgrep at its pin, writes their
   manifests to a private run directory, and indexes them with the
   workspace's release binary;
2. runs every documented command and writes each one's exact output to
   `scripts/docs-examples/output/<name>.txt`, committed, with `rg`'s counts;
3. with `--check`, reports any doc block that no longer matches its output
   file.

Committed outputs hold no paths from the host and no corpus other than
`linux`, `ripgrep` and the README's small quick-start repository.

## Left to the builder

- Which Linux hits to show, and how many lines of each, within the
  constraint above.
- The exact markers that tie a doc block to its output file for `--check`.
- Whether the quick-start's small repository is codecite itself or ripgrep.
- Diagram style, wording and section lengths.
- How the plan splits into PRs. #368 should merge first, since these pages
  build on its usage guide, reference and specs split.
