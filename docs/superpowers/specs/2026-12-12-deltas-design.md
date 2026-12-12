# Deltas: how each code-search tool handles a changing repository

Issue #444. Builds on the side-by-side comparison (#441) and search-speed (#443); answers a
gap the benchmark audit (#421) left open: nothing measures freshness.

## Question

Index-from-scratch cost matters less than what a tool does while the tree changes under it,
as it does while an agent or an engineer works. Per tool, side by side:

1. **Update cost.** Wall time and peak RSS of whatever the tool needs to see a change, and
   whether it has an incremental path at all.
2. **Freshness.** Right after a change, does it find the new or moved code (fresh hit), and
   does it still return files that no longer hold the symbol or no longer exist (stale hit)?
   Asked before the update too: silent staleness against detection (codecite's local-source
   freshness check, #338).
3. **Search latency after N deltas** against a fresh index of the same tree.

## Deltas

Per repository, from its pin:

- **Commits.** Up to six steps along the first-parent line after the pin. A step goes to the
  first later commit whose change since the last step raises a question; commits that raise
  none (dependency bumps, CI) are stepped over, as a pull of several commits would. Most real
  commits only add code, so they mostly give `added` questions.
- **Edits**, uncommitted, on top of the last commit step, each in a file no earlier edit
  touched: add a function (a fixed realistic name per language, checked to be new), rename a
  symbol defined in one file and mentioned in at most six (every mention rewritten), delete a
  file whose names nothing else mentions, move a file to `moved_<name>` beside it.

Files and names are chosen with fixed seeds; `labels.json` records every commit, every edit
(with the text added) and every question, and the run replays exactly that.

## Questions and labels

Each question is one symbol. Labels come from `git grep -w -F` over the tree before and after
the delta and per-language definition patterns (`defs.py`: Python, Go, Rust, Java and Kotlin,
TypeScript and JavaScript); no timed tool decides what is right.

| kind | rule | right | stale |
| --- | --- | --- | --- |
| added | no file mentioned the name before; one to three define it after | a defining file in the ten | – |
| removed | one to three files defined it before; no file mentions it after | – | any file that mentioned it before and no longer exists |
| moved | defined only in a file the delta moved, before and after | the new path | the old path |

Plus, for every question, any returned path that does not exist in the tree when the tool
answered is a stale hit (checked at run time). Names shorter than five characters are not
asked. Up to four questions of each kind per delta, sampled with a fixed seed.

Every tool gets the symbol: as its text (plain-English tools), as a whole-word,
case-sensitive keyword (rg, git grep, zoekt), or as the symbol (`codecite def`).

## Update step per tool

| tool | kind | step |
| --- | --- | --- |
| codecite search, def | incremental | `codecite index` |
| CodeGraph query, explore | incremental | `codegraph sync .` |
| ck | incremental | `ck --index .` |
| Codanna | incremental | `codanna index .` (no `--force`) |
| Semble | on search | its next search rebuilds the cache; the step is the index step's warm-up search |
| zoekt | rebuild | `zoekt-index` over the tree again |
| rg, git grep, Probe | none | read the tree on every call |

Watchers (CodeGraph's daemon, `codanna serve --watch`) are not measured: on a change they run
the same update from a resident process, after a debounce. A tool whose search auto-updates
(ck's, Semble's) pays that inside its before-update call, which the rows keep.

## Run

Per repository: wait for a quiet machine (side-by-side's wait) and, with `--after-unit`, for
another timed run to finish; reset a private blob-less clone to the pin; build every tool's
index from scratch (side-by-side's index step); time searches at the pin; then per delta:
apply it, ask every question of every tool (`pre`), update each tool (codecite last, so its
freshness snapshot sees other tools' writes), ask again (`post`). After the last delta, time
searches on the updated indexes (`deltas`), rebuild every index from scratch and time again
(`fresh`). Timed searches are 20 of the repository's questions, two warm rounds after a
warm-up.

**Practical budget.** A first index over 600 s, or an update over 60 s, marks the tool "not
practical at this size" for that repository and skips it there from then on. A call over 60 s
is killed and scored as a failure. No multi-hour runs.

**Repositories.** The five small history repositories first, then Keycloak (Java, large),
cloned blob-less from GitHub.

## Reuse

`experiments/deltas` depends on `experiments/side-by-side` as an editable uv path dependency:
`tools.ADAPTERS`, `Query`, `Context`, `files()`, `resolve_programs()`, `run.measured()`,
`run.capped()` (Probe's memory cap), `run.index_repo()`, the quiet wait and `detach_process`
are imported, never copied. Only the update step per tool is new (`updates.py`).

## Scoring and the page

`score` pools every repository per tool: update kind, update p50 and p90 ms and peak RSS,
fresh-hit and stale-hit rate after the update, the same before it with how often the tool
warned, failures, and search p50 at the pin, after the deltas and on a fresh index. `docs`
writes that between `deltas` markers in `docs/how-it-works.md`, after the side-by-side
comparison, leading with fresh hit, stale hit and update time, and lists in plain sentences
where codecite does worse than another tool.

## Limits

- Stale is judged at file level. A renamed symbol's file still exists and holds the new name,
  so a tool returning it for the old name is not counted stale, even when its index still
  holds the old name; only deleted and moved paths count. The before-update rows keep the
  files each tool returned, so that case can be read there.
- Commit questions are mostly `added`; removal, rename and move come mostly from the four
  edits, which are synthetic though mechanical.
- One symbol per question favours symbol-aware tools and grep; plain-English freshness is not
  asked.
- The fresh-index speed comparison is on the final tree; at-pin speed is a different tree.
