# Roadmap

Where codecite is going, in what order and why. Each milestone links to its
GitHub milestone, where its issues show the work and how far along it is.
This page says only what each one is for.

## Where codecite is going

codecite should be ready in any git repository after one command, with no
manifest to write, and every command run inside the repository should find
its index from the current directory. The index should stay fresh without
thought: a query says when the working tree has moved on, and a git hook
keeps it current. Its speed against `rg`, `git grep` and CodeGraph should be
measured and published, on small and large repositories, warm and cold, so
it is clear when codecite is the better tool and when `rg` is. And
`callers`, `callees`, `impact` and `path` should answer on every corpus, not
only on one with a SCIP index.

## The order, and why

### Per-repo CLI

[Milestone](https://github.com/jamescrowley321/codecite/milestone/14)

codecite in any git repository with no manifest: `codecite index` indexes
the repository you're in (#336), and every command takes the corpus from the
current directory (#337). Freshness follows the working tree's changes, and
`codecite index --if-stale` lets a git hook keep the index current.
Minified, generated and vendored files are skipped (#250), and licensing
moves out of the core into an opt-in policy crate (#396). A benchmark against `rg`, `git grep` and
CodeGraph, at small and large scale, warm and cold, judges it.

It comes first because it decides how every later feature is used: one
repository at a time, from a terminal, with nothing to set up.

### Search speed

[Milestone](https://github.com/jamescrowley321/codecite/milestone/15)

Search and grep latency, driven by that benchmark. On Linux, a search by
name takes about 150 ms with the corpus in the page cache and several
seconds without it ([How it works](how-it-works.md#the-text-index)). This milestone
cuts the per-match reads that dominate a search over many matches (the
proved pre-cut, #342; a covering table for the ranking columns only if the
cut's fallback turns common), and adds
a trigram index for grep (#256) only if the benchmark shows `codecite grep`
losing to `rg` at scale.

It comes second because the benchmark from Per-repo CLI says where the time
goes, and a large repository is where an agent most needs something better
than a wide grep.

### M6 SCIP provider and graph tools

[Milestone](https://github.com/jamescrowley321/codecite/milestone/6)

Call graphs on every corpus. Approximate call and import edges from
tree-sitter come first (#237), so `graph callers` answers on any repository,
at a confidence that says they are inferred. Then codecite runs a SCIP
indexer during `codecite index` for a repository the user opts in (#236), so
exact edges no longer need a separate step. Then per-source symbols (#243),
and the `impact` and `path` tools (#235).

It comes third because today the graph answers only where someone built a
SCIP index by hand, and Linux has none. Edges from tree-sitter need nothing
from the repository.

### Spec out of core

[Milestone](https://github.com/jamescrowley321/codecite/milestone/16)

The spec layer (RFC and OpenID parsing, requirement keywords, `requirements`
and `diff`) moves into its own crate, behind `adapter = "spec"` in the
manifest (#191). Nothing is deleted; the [specs](specs.md) features work as
before.

It comes after the graph work because it changes no answer. It keeps the
core to chunk, search, grep, def, read and graph, so each of those can
change without touching specs.

### Hardening

[Milestone](https://github.com/jamescrowley321/codecite/milestone/17)

Small fixes from reviews and advisories, worked between the milestones
above, in no fixed order.

## Later

- **[Many repos](https://github.com/jamescrowley321/codecite/milestone/18).**
  Indexing many repositories and searching across their per-repo corpora,
  by sending one query to each corpus and merging the results by rank.
  Comes forward once Per-repo CLI and Search speed land.
- **[LSP live provider](https://github.com/jamescrowley321/codecite/milestone/7).**
  Definition, references and call hierarchy against the working tree from a
  language server. Comes forward if edges from tree-sitter, SCIP during
  index and change-based freshness still leave a need for it.
- **[Spec adapter](https://github.com/jamescrowley321/codecite/milestone/11).**
  Spec features beyond the move into their own crate, starting with an
  ingestion format for specs that aren't RFCs or OpenID pages and don't mark
  their rules with MUST and SHOULD ([#492](https://github.com/jamescrowley321/codecite/issues/492)). The spec features are
  experimental until it lands. Comes forward once the general-purpose goals
  above land.
- **[Parked](https://github.com/jamescrowley321/codecite/milestone/12).**
  Work set aside and kept, such as ranking the answer first for descriptive
  queries (#372); the opt-in embedding index of #95 is described under M9
  below. An issue comes
  back into a milestone when a benchmark or daily use shows it is needed.

## Dropped, and why

The 2026-11-28 replan closed these milestones:

- **[M5 Manifests and licensing](https://github.com/jamescrowley321/codecite/milestone/5).**
  License *compliance* moved a layer above codecite: enforcing licenses is
  out of scope. The `use` classes moved to an opt-in `codecite-policy` crate
  that acts only at index time (#396).
- **[M8 CodeGraph and Graphify adapters](https://github.com/jamescrowley321/codecite/milestone/8).**
  The graph-reuse experiment (`experiments/graph-reuse/`) found nothing in
  CodeGraph's graph worth importing.
- **[M9 Embeddings and hybrid ranking](https://github.com/jamescrowley321/codecite/milestone/9).**
  It had no issues. Search by name already ranks the answer first, and for
  specs, an agent rewriting its query into spec terms found more than any
  embedding. Hybrid ranking came back as an opt-in, experimental index
  (#95): it wins on queries that describe a behaviour without naming it
  (describe benchmark Recall@10 0.77 to 0.80), and whether it becomes the
  default turns on its cost, about 0.25 s per fresh search process to load
  the model.
- **[M10 Remote MCP with OIDC](https://github.com/jamescrowley321/codecite/milestone/10).**
  A hosted, multi-user server is out of scope. codecite stays a local
  binary, and its MCP server runs over stdio.

M1 to M4 (the skeleton and CI, index and search, the MCP server and the
evaluation harness) and the General purpose milestone came before this
order, and their work is in codecite today.
