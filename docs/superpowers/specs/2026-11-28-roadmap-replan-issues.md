# Roadmap replan: GitHub changes

What to apply once James approves
[`2026-11-28-roadmap-replan-design.md`](2026-11-28-roadmap-replan-design.md).
Taken from the live state on 2026-11-28 (13 open milestones, 41 open
issues). Apply the steps in order: milestones first, then new issues, then
moves and closes, then branches, then ralph.

## 1. Milestones

| Action | Milestone | New title | Description to set |
| --- | --- | --- | --- |
| Create | | Per-repo CLI | codecite in any git repository with no manifest: corpus from the current directory, freshness by changes, git-hook reindex, optional license classes, and the benchmark against rg, git grep and CodeGraph. See docs/superpowers/specs/2026-11-28-roadmap-replan-design.md. |
| Create | | Search speed | Search and grep latency driven by the CLI benchmark: cold-cache page reads, and a grep index only if the benchmark shows a loss to rg at scale. |
| Create | | Spec out of core | Move the spec layer into codecite-spec behind adapter = "spec" (#191). Spec features stay in Spec adapter (later). |
| Create | | Hardening | Small fixes from reviews and advisories, worked between milestones. |
| Create | | Many repos (later) | Indexing many repositories and searching across their per-repo corpora. Planned once Per-repo CLI and Search speed land. |
| Keep, edit description | M6 SCIP provider and graph tools | | Graph answers on every corpus: approximate edges from tree-sitter, a SCIP indexer run during index for trusted sources, per-source symbols, then impact and path. |
| Rename | M7 LSP live provider | LSP live provider (later) | Definition, references and call hierarchy against the working tree. Parked by the 2026-11-28 replan; revisit, do not delete. |
| Close | M1 Skeleton and CI | | (no open issues) |
| Close | M2 Index and search | | (no open issues) |
| Close | M3 MCP server | | (no open issues) |
| Close | M4 Evaluation harness v1 | | (no open issues) |
| Close | M5 Manifests and licensing | | after the moves in step 3 |
| Close | M8 CodeGraph and Graphify adapters | | (no issues; graph-reuse found no importer worth building) |
| Close | M9 Embeddings and hybrid ranking | | (no issues; embedding issues stay in Parked) |
| Close | M10 Remote MCP with OIDC | | (no issues; out of scope) |
| Close | General purpose | | after the moves in step 3 |
| Keep | Spec adapter (later) | | |
| Keep | Parked | | |

## 2. New issues

Open in this order. Each body ends with the acceptance criteria shown. "Depends
on" names another new issue by title; fill in its number when opening.

### Per-repo CLI

**`docs(design): rewrite goals, milestones and decisions for the per-repo CLI replan`**

Bring `docs/design.md` in line with the replan: summary and goals around
per-repo CLI use, the new non-goals and anti-goals, the milestone list in
the new order, and decision rows for one corpus per repository, optional
license classes and hooks that only add context. Fix the `ATTACH` sentence
(#253): cross-corpus search is a later phase, by fan-out and rank fusion.

- [ ] `docs/design.md` Summary, Goals, Non-goals and Milestones match the replan spec.
- [ ] Decision rows added for one corpus per repository and hooks never blocking.
- [ ] `docs/design.md` no longer promises `ATTACH`.
- [ ] README's first paragraph leads with CLI use in a repository.

Closes #253.

**`test(bench): codecite against rg, git grep and CodeGraph on small and large repositories, warm and cold`**

Nothing measures `rg` at Linux, Kubernetes or Keycloak scale, or any small
repository cold. Add `experiments/cli-vs-rg/`: the same questions answered by
`rg -n`, `rg -l`, `git grep -n`, `codecite search`, `codecite grep`,
`codecite def` and CodeGraph's CLI, on the five history repositories plus
Keycloak, Kubernetes and Linux at the `experiments/fts-tuning/corpora.toml`
pins.

- [ ] One script reruns the whole matrix; results and per-call data are committed.
- [ ] Warm and cold for every tool; cold evicts both the checkout's files and the corpus file (`posix_fadvise(DONTNEED)`, as `cold-cache-search` does).
- [ ] A table per repository: p50 and p95 wall ms, process start included, and output bytes per tool and state.
- [ ] The README answers whether small repositories lose cold to `rg`, and names each case where `rg` or `git grep` beats codecite.
- [ ] `docs/design.md`'s performance paragraph cites the results.

**`refactor(manifest): make license and use optional`**

Licensing is out of scope. A source without `use` has no license class: no
class in the human output and no `instruction`. A source that sets
`approach_only` or `quote` behaves as today, so the identity corpus and the
evals are unchanged. `add` keeps detecting `license` and stops writing `use`.

- [ ] A manifest with no `use` or `license` on any source parses and indexes.
- [ ] Results from such a source print no class and carry no `instruction`; JSON leaves `license_class` out.
- [ ] Sources with `approach_only` or `quote` give the same output as before, byte for byte.
- [ ] `docs/design.md` and `docs/usage.md` describe classes as optional.

**`feat(cli): index the current repository without a manifest`**

`codecite index` with no corpus argument, inside a git work tree, indexes the
tree as one `local` source; the corpus is named after the root directory. An
optional `.codecite.toml` at the root may set `name`, `include`, `exclude`
and `roles`. It cannot turn on a SCIP indexer: that switch lives only in
per-user config (#236). Named manifests keep working unchanged.

- [ ] In a fresh git repository with no manifest, `codecite index` builds a corpus and prints its name and path.
- [ ] `.codecite.toml` fields are applied; unknown keys are errors naming the field.
- [ ] A name already used by a corpus from another root is refused, saying to set `name`.
- [ ] A git worktree indexes into its own corpus, named after the worktree's root, and never collides with the main checkout's corpus (`.git` as a file is handled). A bare repository is an error that says there is no work tree; a submodule is indexed as its own repository, and the parent's corpus excludes it.
- [ ] A `scip` key in `.codecite.toml` is an error saying the switch is per-user config.
- [ ] Outside a git work tree, `codecite index` with no corpus is an error that says what to do.
- [ ] `docs/usage.md` leads Build a corpus with this path.

Depends on `refactor(manifest): make license and use optional`.

**`feat(cli): take the corpus from the current directory`**

Every query command (`search`, `grep`, `def`, `read`, `refs`, `graph`,
`context`) accepts its query alone and resolves the corpus from the current
directory, as `corpora --for` does. Two positionals keep today's meaning, so
scripts, hooks and evals don't change.

- [ ] Inside an indexed tree, `codecite search "retry backoff"` searches its corpus.
- [ ] `codecite search <corpus> <query>` behaves as before.
- [ ] An unquoted multi-word query is never misread: when the first of several positionals isn't a known corpus, all positionals are joined as the query, so `codecite search retry backoff` searches for "retry backoff" in the directory's corpus.
- [ ] With no corpus for the directory, the error suggests `codecite index`; with several, it lists them.
- [ ] `-h` and `--help` examples show the short form.

Depends on `feat(cli): index the current repository without a manifest`.

**`feat(index): judge a local source's freshness by its changes, not its age`**

A 30-day age limit means nothing for a checkout. Record HEAD and a
fingerprint of the dirty set when a local source is indexed; the fingerprint
covers each dirty or untracked file's path, size and mtime (or content hash),
not only the set of paths. Queries on a
corpus whose sources are all local never refuse on age; they print one
`stale` line, and JSON carries `stale_reason`, when HEAD moved or the working
tree changed. Git sources keep `max_age_days`. In a corpus that mixes the two, each source
is judged by its own rule and the corpus is stale when any source is. A
source with no freshness record yet (indexed before this change) is stale.

- [ ] A commit, a checkout, an edit or a new untracked file after indexing each produce the `stale` line; reindexing clears it.
- [ ] Editing a file that was already dirty when indexed produces the `stale` line.
- [ ] A local source with no freshness record is reported stale; a mixed corpus is stale when any source is.
- [ ] A local-only corpus older than `max_age_days` answers without `--allow-stale`.
- [ ] The check adds at most 10% to median search time on the history repositories; its cost on Linux is measured and reported in the PR.
- [ ] `corpora` reports the same staleness.

**`feat(cli): codecite index --if-stale for git hooks`**

So a post-commit, post-checkout or post-merge hook can keep a corpus current:
`--if-stale` exits at once when the freshness check finds nothing changed,
and exits 0 with a one-line note when another run holds the lock. A run that
finds the lock held leaves a rerun marker; the lock holder rechecks freshness
when it finishes and indexes again while the marker is set, so a commit made
during an index is never lost. Hook runs never run a SCIP indexer unless the
repository is trusted in per-user config (#236). A source with no freshness
record counts as stale.

- [ ] With nothing changed, `codecite index --if-stale` writes nothing and exits 0.
- [ ] With the lock held, it exits 0, says another run is indexing, and leaves the rerun marker.
- [ ] A commit made while an index is in flight ends with a fresh corpus once the in-flight run finishes.
- [ ] With no freshness record, `--if-stale` indexes.
- [ ] `docs/usage.md` has a hook recipe that runs it in the background.

Depends on `feat(index): judge a local source's freshness by its changes, not its age`.

**`test(hook): codecite hook claude never blocks or rewrites a tool call`**

Hooks may only add context. Pin it: for every tool and event the hook
handles, including a missing corpus, a timeout and malformed input, the
output never denies, asks, or changes the tool's input.

- [ ] Tests feed each event and failure case and assert no `permissionDecision` of `deny` or `ask`, no `updatedInput`, and exit 0.
- [ ] `docs/design.md` states the rule as a decision.

### Search speed

**`perf(search): cut phase 1's per-candidate chunk and docsize reads`**

After #308, a cold search still reads one `chunk` leaf and one
`chunk_fts_docsize` leaf per candidate (Linux exact-symbol cold 3.2 s p50,
5.4 s p95). Try keeping the ranking columns where phase 1 reads them
together, and pre-cutting to FTS5's own rank before weighting (#251's fourth
step), and keep what the benchmarks accept.

- [ ] `experiments/cold-cache-search/profile.py` shows fewer page reads per query on Linux and FHIR.
- [ ] Cold exact-symbol p95 on Linux falls, reported with `compare.py`.
- [ ] Ranked citations are identical, or the history and retrieval benchmarks show no loss on any repository.
- [ ] No warm class rises more than 10% at p50 in `warm_ab.py`.

Depends on `test(bench): codecite against rg, git grep and CodeGraph on small and large repositories, warm and cold`.

## 3. Existing issues

| Issue | Title | From | To | Note |
| --- | --- | --- | --- | --- |
| #250 | feat(index): handle minified, generated and vendored files | none | Per-repo CLI | Daily index size and noise |
| #253 | docs(design): drop the ATTACH promise and decide on cross-corpus search | none | Per-repo CLI | Closed by the design.md rewrite |
| #256 | feat(grep): trigram candidate index when corpora pass about 5M lines | Parked | Search speed | Add "Depends on" the benchmark issue; work it only if `codecite grep` loses to `rg` at scale |
| #237 | feat: approximate call and import edges from tree-sitter | M6 | M6 | First in M6 |
| #236 | feat: run a SCIP indexer for a trusted source at its pinned commit | M6 | M6 | Retitle `feat: run a SCIP indexer for a trusted source during index`; scope covers a local source's working tree as well as a git pin. Off by default: trust is opt-in per repository in per-user config the repository can't set, never `~/repos` wholesale; a committed `.codecite.toml` alone can't turn on indexer execution; hook-driven `--if-stale` runs skip SCIP unless the repository was trusted that way |
| #243 | refactor(store): integer symbol keys, per-source symbols and provider runs for the graph tables | M6 | M6 | After #236 |
| #235 | feat: impact and path graph tools | M6 | M6 | Last in M6 |
| #191 | refactor(spec): move the spec layer into a codecite-spec crate behind adapter = "spec" | Spec adapter (later) | Spec out of core | Starts fresh from `main` |
| #244 | fix(cite): cite check mis-reads pip VCS pins and Markdown link text as citations | M5 | Hardening | |
| #245 | fix(release): keep SHA256SUMS consistent when repairing a published release | none | Hardening | |
| #265 | fix(store): keep the ROLLBACK error when reopening also fails in fail_run_with | none | Hardening | |
| #266 | fix(store): harden the stored manifest path and fix a stale migration note | none | Hardening | |
| #267 | chore(deps): drop chrono once rmcp no longer needs it | none | Hardening | |
| #270 | feat(corpus): audit and expand OAuth and OpenID coverage by capability | none | Spec adapter (later) | Spec corpus work |
| #259 | fix(cli): harden the plain-text instruction line and license failure naming | M5 | Parked | Matters only for sources that set a class |
| #246 | fix(evals): tighten the replay miner's interface section and prompt sanitising | none | Parked | No new replay tasks planned |
| #263 | fix(evals): close the remaining house-rules scorer gaps | none | Parked | Needs a re-freeze; no change to the gate planned |
| #306 | feat(plugin): pi package with the skill, session note and hooks | General purpose | Parked | Agent integration after the CLI work |
| #307 | docs(usage): lead with the plugin once the eval shows no loss | General purpose | Parked | Usage now leads with CLI use |
| #226, #227, #228, #229, #230, #231, #232, #233, #247 | M7 issues | M7 | LSP live provider (later) | Move with the rename, unchanged |
| #35, #36, #170 | spec features | Spec adapter (later) | Spec adapter (later) | Unchanged |
| #85, #93, #95, #109, #159, #254, #257 | | Parked | Parked | Unchanged |

### Close

| Issue | Title | Reason (comment to post, close as not planned) |
| --- | --- | --- |
| #258 | feat(manifest): per-path license override for vendored code | Licensing is out of scope after the 2026-11-28 replan; a license ACL belongs in a layer above codecite. |
| #37 | docs: wire codecite into Claude Code for identity-model work | Superseded by the Claude Code plugin (#320), which wires codecite in without hand-edited config. |
| #73 | chore(evals): run round one and post the scorecard | Superseded: evals moved to Inspect, and the quick-tier gate on the `eval` label replaced round one. |

## 4. Branches to delete

Remote branches only; `feat/site-landing` (PR #328) and the dependabot
branches stay.

| Branch | State | Before deleting |
| --- | --- | --- |
| `ci/disable-claude-review` | PR #286 closed unmerged; Claude review is on | |
| `docs/diagrams` | PR #329 merged | |
| `docs/docusaurus-site` | PR #317 merged | |
| `docs/polish` | PR #321 merged | |
| `feat/plugin-hooks` | PR #320 merged | |
| `fix/missed-definitions` | PR #316 merged | |
| `perf/cold-cache-search` | PR #319 merged | |
| `fix/client-auth-recall` | No PR, last commit 2026-10-29 | Comment on #170 naming its tip `a0caeec` (requirements ordering and the client-auth-uri replay) |
| `fix/requirements-using-first` | No PR, last commit 2026-10-29 | Comment on #170 naming its tip `f85934f` |
| `refactor/spec-crate` | No PR, idle since 2026-10-30; only an empty crate (`26490b7`) and a plan (`500061e`) beyond merged work | Comment on #191 naming both commits |

## 5. Ralph

Set `ORDER` in `ralph/PROMPT.md` to the Per-repo CLI issues in this order,
by their new numbers: the design.md rewrite, the benchmark, optional license
classes, index without a manifest, corpus from the current directory,
freshness by changes, `--if-stale`, the hook test, then #250. The current
`ORDER` (300 299 312 308 305) lists only closed issues.
