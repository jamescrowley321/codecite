# Lean output and the policy crate: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Licensing leaves the core for an opt-in `codecite-policy` crate (#396). Then `indexed_at` leaves the result types and `--verbose` on the CLI text brings the index time back (#395). The output is lean because the data is: there is no field-stripping step.

**Architecture:**
- `codecite-policy` parses the manifest's `[policy]` and per-source `use` and `license`. It gives indexing the set of sources to skip and gives `add` a license detection function.
- `codecite-index` takes both as plain data and never depends on the policy crate.
- The core loses its license columns, fields and instructions.
- In the second PR, the result types lose `indexed_at`, and the CLI prints the corpus's index time once, from `Store::freshness()`, under `--verbose`.

**Tech Stack:** Rust workspace (clap, serde, schemars, rmcp, rusqlite, toml). The Python harnesses use uv.

**Spec:** `docs/superpowers/specs/2026-12-04-lean-output-design.md`

## Global Constraints

- Two PRs, in order, never stacked:
  - **PR 1** (#396) is Tasks 1–4, on `refactor/policy-crate`, the branch that holds the spec and this plan, in `~/repos/codecite-worktrees/lean-output`.
  - **PR 2** (#395) is Tasks 5–6, on `feat/lean-output`, cut from `main` after PR 1 merges, in its own worktree under `~/repos/codecite-worktrees/`.
- Before every push, run `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked`.
- Test-first. Every commit is conventional and ends with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- No new third-party dependencies (`deny` gate). `codecite-policy` uses only workspace dependencies already in `Cargo.toml` (`toml`, `serde`, `thiserror`).
- No trait or pass that strips fields before output. No verbose mode in `--json` or MCP. No policy table.
- Every precision signal stays:
  - citations (code commits abbreviated to 12 characters in text, as today) and line ranges;
  - kind, symbol and section title;
  - `ambiguous` and every candidate;
  - `dirty` and `older version pinned`;
  - `stale_reason`, freshness errors and every typed error;
  - snippets, `read` text and truncation marks.
- No change to ranking, snippet sizes, limits or citation forms. The retrieval and history benchmarks must give identical recall.
- Never edit `evals/tasks/replay-*/hidden/**`. Those tasks are frozen.
- PR bodies carry `Closes #<n>`, the issue's acceptance criteria, and an AI provenance section with `- [x] A human has reviewed this change and is accountable for it`.

## Review Focus

1. **A manifest that still has `use` or `license` but no `[policy]`** fails with a message naming `[policy] license = true`. It must never silently index an `excluded` source. (Task 2 tests it.)
2. **A stale corpus:** `stale_reason` and the stale errors still appear after the removals, in the text and in JSON. (Task 5 adds `stale_answer_still_reports_stale`.)
3. **`def` where every row shares a role, against rows that mix `source` and `test`:** the role is hidden in the first case and shown in the second. (Task 5.)
4. **MCP structured output validated against the advertised output schema** after fields leave the types. A client that validates must still accept it. (Task 5 adds `mcp_output_matches_its_schema`.)
5. **A corpus file indexed before migration 0019** opens and answers with the new binary. (Task 3.)

---

## PR 1: licensing out of the core (#396)

### Task 1: the `codecite-policy` crate

**Files:**
- Create:
  - `crates/codecite-policy/Cargo.toml` (workspace package fields, the `deny` metadata as in the other crates);
  - `crates/codecite-policy/src/lib.rs`;
  - `crates/codecite-policy/src/license.rs`, moved verbatim from `crates/codecite-index/src/license.rs` with its tests;
  - `crates/codecite-policy/src/manifest.rs`.
- Modify: root `Cargo.toml` (the workspace member).

**Interfaces:**
- Produces:
  - Moved unchanged: `pub enum LicenseClass { Adapt, ApproachOnly, Quote, Excluded }` (with `as_str` and serde as in `codecite-index/src/manifest.rs:227`), `pub struct DetectedLicense`, `pub fn detect_license(dir: &Path) -> io::Result<DetectedLicense>`, and `forbids_adapting` (kept `pub(crate)`).
  - `pub struct Policy { pub license: bool, pub sources: BTreeMap<String, SourcePolicy> }`.
  - `pub struct SourcePolicy { pub license: Option<String>, pub class: Option<LicenseClass> }`.
  - `pub fn Policy::from_manifest(text: &str) -> Result<Policy, PolicyError>`. It reads the top-level `[policy] license` and each `[[source]]` entry's `name`, `use` and `license`, and ignores every other key.
  - `pub fn Policy::skipped(&self) -> BTreeSet<String>`: the names whose class is `Excluded`.
  - `pub fn Policy::detector(&self) -> Option<fn(&Path) -> io::Result<Option<String>>>`: `Some` (a function that returns `detect_license(dir)?.spdx`) only when `license` is true.
  - `pub enum PolicyError`:
    - `NotOptedIn { source: String }`, displayed as `source {source}: \`use\` and \`license\` need \`[policy] license = true\` in the manifest`;
    - `AdaptForbidden { source, license, forbidding: Vec<String> }`, displayed with the same text `manifest.rs:367` uses today;
    - `Toml(String)`.

- [ ] **Step 1: Write the failing tests** in `manifest.rs`:
  - `no_policy_table_and_no_use_is_off`: `from_manifest("name = \"x\"\n[[source]]\nname = \"a\"\nkind = \"local\"\npath = \".\"\n")` gives `license == false`, `skipped()` empty, `detector()` `None`.
  - `use_without_policy_is_refused`: the same with `use = "quote"` gives `Err(NotOptedIn { source: "a" })`, and its message contains `[policy] license = true`.
  - `license_without_policy_is_refused`: likewise for `license = "MIT"`.
  - `excluded_sources_are_skipped`: with `[policy]\nlicense = true` and one source `use = "excluded"`, `skipped() == {"a"}`.
  - `adapt_forbidden_license_is_refused`: `use = "adapt"`, `license = "MIT AND GPL-3.0-only"` under the policy gives `AdaptForbidden`, with `forbidding == ["GPL-3.0-only"]`. Port the cases from `manifest.rs`'s existing adapt tests.
  - `detector_only_when_opted_in`.
- [ ] **Step 2:** `cargo test -p codecite-policy` fails.
- [ ] **Step 3: Implement.** Parse with `toml::from_str` into private structs: `#[serde(default)] policy: Option<PolicyTable>` and `#[serde(default)] source: Vec<RawSource>`, where `RawSource` has `name` and `#[serde(rename = "use")] class`. Don't `deny_unknown_fields`, because the index crate owns the rest of the schema.
- [ ] **Step 4:** `cargo test -p codecite-policy` passes, and `cargo deny check` passes if it's installed locally (CI runs it anyway).
- [ ] **Step 5: Commit** `feat(policy): add codecite-policy with the manifest's license settings`.

### Task 2: index and CLI use the policy; the index crate forgets licenses

**Files:**
- Modify:
  - `crates/codecite-index/src/manifest.rs`: remove `license` and `license_class` from `GitSource`, `LocalSource`, `DocumentSource` and `GuidanceSource` (lines ~51–193), the accessors `license()` and `license_class()` (~262–285), `excluded()` (~290), the adapt check (~590), the `LicenseClass` enum (~227) and the `AdaptForbidden` error variant (~367). Each source struct, which keeps `#[serde(deny_unknown_fields)]`, gains `#[serde(default, rename = "use")] _use: Option<serde::de::IgnoredAny>` and `#[serde(default, rename = "license")] _license: Option<serde::de::IgnoredAny>`. `Manifest` gains `#[serde(default)] _policy: Option<IgnoredAny>` under the name `policy`.
  - `crates/codecite-index/src/index.rs`:
    - `index_corpus` and `index_sources` gain `skip: &BTreeSet<String>`. Every `excluded(x.license_class)` test (lines ~150–435) becomes `skip.contains(name)`.
    - Source records write `license_spdx: None, license_class: None`. The columns go in Task 3.
  - `crates/codecite-index/src/add.rs`: `add_sources(path, corpus, urls, clones, detect: Option<fn(&Path) -> io::Result<Option<String>>>)`. It writes `license = "<spdx>"` only when `detect` is `Some` and it finds one. `Added::license` stays `Option<String>`.
  - `crates/codecite-index/src/lib.rs`: drop `mod license`, its re-exports and `LicenseClass`. Delete `crates/codecite-index/src/license.rs`.
  - `crates/codecite/Cargo.toml`: depend on `codecite-policy`.
  - `crates/codecite/src/main.rs`:
    - add `fn load_policy(manifest_path: &Path) -> anyhow::Result<codecite_policy::Policy>`, which reads the file and calls `Policy::from_manifest`;
    - call it on every path that runs `index_corpus` (lines ~851, ~2209, ~2297) and `add_sources`, passing `&policy.skipped()` and `policy.detector()`;
    - `add`'s message (~1031–1035) prints the license only when there is one, and the "check each license" line only under the policy.
  - Every other manifest consumer that sets `use` or `license`. Find them with `rg -n 'license_class|LicenseClass|detect_license' crates --glob '!crates/codecite-core/**' --glob '!crates/codecite-policy/**'`.

**Interfaces:**
- Consumes: `Policy`, `skipped()` and `detector()` (Task 1).
- Produces:
  - `index_corpus(store, manifest, manifest_path, options, fetcher, clones, skip: &BTreeSet<String>) -> Result<IndexSummary>`;
  - `add_sources(path, corpus, urls, clones, detect: Option<fn(&Path) -> io::Result<Option<String>>>) -> Result<Vec<Added>>`.

- [ ] **Step 1: Write the failing tests.**
  - `index.rs`: rename `excluded_documents_are_not_fetched` to `skipped_documents_are_not_fetched`. It passes `skip = {name}` instead of `use = "excluded"`, and the assertions are unchanged.
  - `index.rs`: `an_empty_skip_set_indexes_every_source`.
  - `manifest.rs`: `use_and_license_keys_are_ignored_by_the_index_parser`. `Manifest::parse` accepts `use = "quote"` and `license = "MIT"` on a source, and a `[policy]` table. An unknown key such as `colour = 1` is still refused.
  - `add.rs`: `add_without_a_detector_writes_no_license`, and `add_with_a_detector_writes_its_license` (stub detector returning `Some("MIT")`).
  - `main.rs`: `index_refuses_use_without_policy`. A temp manifest with `use = "quote"` and no `[policy]` makes the index command fail with `[policy] license = true` in the error.
- [ ] **Step 2:** `cargo test --workspace` fails as expected.
- [ ] **Step 3: Implement.**
- [ ] **Step 4: Strip the repo's manifests and generators.**
  - `rg -l --glob '*.toml' '^\s*(use|license)\s*=' . --glob '!evals/tasks/replay-*/**' --glob '!target/**'` lists them; expect the 15 under `corpora/`, `evals/` and `experiments/`.
  - Delete those lines with `sed -i -E '/^\s*(use|license)\s*=/d'`.
  - In each generator that writes `use` or `license`, remove the key: `experiments/cli-vs-rg/src/cli_vs_rg/bench.py` `write_manifest` (it passes `use=use`) and `local_uses`, `evals/src/codecite_evals/history.py`, `evals/inspect/prepare.sh`, `experiments/spec-crate/compare.py`, `experiments/missed-definitions/counts.py` and `experiments/codegraph-kernel/run.sh`.
  - Update their tests: `experiments/cli-vs-rg/tests/test_bench.py` and `evals/tests/test_history.py`. Run `uv run pytest -q` in `experiments/cli-vs-rg` and in `evals`.
- [ ] **Step 5:** `cargo test --workspace --locked` passes.
- [ ] **Step 6: Commit** `refactor(index): take skipped sources and license detection from codecite-policy`.

### Task 3: the core forgets licenses

**Files:**
- Create: `crates/codecite-core/migrations/0019_drop_license.sql`. It rebuilds `source` without `license_spdx` and `license_class`, following `0017_optional_license_class.sql`'s create, copy, drop and rename pattern and keeping both unique indexes.
- Modify:
  - `crates/codecite-core/src/store.rs`: append the migration with `read_compatible: false`. An older binary would still select the dropped columns. Update the `INSERT INTO source` statements (~805, ~1062, ~1122).
  - `store/write.rs`: remove `SourceRecord::license_spdx` and `license_class`.
  - `store/{search,grep,definition,graph,read,context,cite,corpora,run,staleness,scip}.rs` and `codecite-spec/src/{requirements,diff,cite,read}.rs`:
    - remove every `license_class` and `instruction` field, every `s.license_class` in a SELECT, `fn instruction`, `fn copy_instruction`, `APPROACH_ONLY_INSTRUCTION`, `QUOTE_INSTRUCTION` and `QUOTE_TRUNCATED_INSTRUCTION`, and the `instruction:`-escaping code in `read.rs` (~940) if nothing else needs it.
  - `crates/codecite/src/main.rs` and `graph.rs`: `provenance(indexed_at: &str)` loses its license parameter and prints ` · indexed <t>` as today; delete `write_instruction`; remove the license from the `index`/`corpora` output. Per-result `indexed_at` stays until Task 5.
  - `crates/codecite/src/hook.rs`: its fixtures.
  - `crates/codecite-mcp/src/server.rs`: drop every license and instruction sentence from the tool descriptions.

**Interfaces:**
- Produces: `SCHEMA_VERSION == 19`. Result types have no `license_class` or `instruction`.

- [ ] **Step 1: Write the failing tests.**
  - `store.rs`: `a_v18_file_migrates_to_a_source_without_license_columns`. Open a file at version 18, using the existing older-version fixture pattern in `store.rs`. After opening, `PRAGMA table_info(source)` lists neither `license_spdx` nor `license_class`, and every source row and name is kept.
  - `search.rs` tests: `search_json_has_no_license_or_instruction`. A serialised `SearchResult` from the test corpus has no `license_class` or `instruction` key.
  - In `crates/codecite/tests/` (or `main.rs` tests): `no_license_reaches_the_core`. This is a source scan: `rg -l 'license_class|LicenseClass|APPROACH_ONLY' crates --glob '!crates/codecite-policy/**' --glob '!crates/codecite-core/migrations/**'` is empty. Write it as a Rust test that walks `crates/*/src` with `std::fs`, to avoid a process dependency.
- [ ] **Step 2:** `cargo test --workspace` fails.
- [ ] **Step 3: Implement.** Let the compiler guide the removals.
- [ ] **Step 4:** `cargo test --workspace --locked` passes.
- [ ] **Step 5: Commit** `refactor(core): drop license columns, fields and instructions`.

### Task 4: docs, examples and the recall check

**Files:**
- Modify:
  - `docs/reference.md`: the manifest fields table (`use` and `license` move under a new `[policy]` section that says they apply only with `license = true`), the `add` section (~line 186) and every output sample.
  - `docs/design.md`:
    - the License section (~515–521) is replaced by a short "Policy (opt-in)" section;
    - the non-goal line 34 is reworded to say licensing is an opt-in crate;
    - a row is added to the decisions table: "Licensing | An opt-in `codecite-policy` crate, index time only | Most corpora (research, own repos) need none; it kept output and the core heavier | A corpus needs answer-time policy";
    - the schema diagram (~185) loses the license columns.
  - `docs/usage.md`, `docs/how-it-works.md` and `README.md`, wherever they mention `use` or license classes, and the output samples that showed a license.
  - `website/src/pages/index.tsx`: the hero caption that names `approach_only`.
  - `scripts/docs-examples/examples.toml` and its manifests, if any set `use`; then the regenerated outputs.

- [ ] **Step 1: Update the docs** listed above, then run `rg -n 'approach_only|license class|license_class|instruction:' docs README.md website/src`. Only the policy section and the historical specs and plans under `docs/superpowers/` should match.
- [ ] **Step 2: Regenerate the docs examples.** Run `cd scripts/docs-examples && uv run docs_examples.py build && uv run docs_examples.py run`, paste the new outputs under their `<!-- example: … -->` markers, then check that `uv run docs_examples.py check` shows no mismatch and `uv run pytest -q` passes.
- [ ] **Step 3: Recall unchanged.**
  - Build the release binary, then run `cargo run -p codecite-bench --release -- …`, exactly as the CI `bench` job runs it (copy the command from `.github/workflows/ci.yml`'s bench job). Compare recall@1, recall@10 and MRR per class with main's latest CI bench log (`gh run view --job <id> --log`). They must be identical.
  - Do the same for the history benchmark command in that job.
  - Record both in `.pr-body.md`.
- [ ] **Step 4: Check the site build.** `cd website && npm ci --ignore-scripts && npm run build` succeeds, with no broken anchors.
- [ ] **Step 5: Commit** `docs: describe the opt-in policy crate and regenerate the examples`.
- [ ] **Step 6: Open PR 1** with `gh pr create --base main --title "refactor: move licensing into an opt-in codecite-policy crate" --body-file .pr-body.md`. The body has `Closes #396`, the issue's acceptance criteria, the recall table and the provenance section.

---

## PR 2: `indexed_at` off results, and `--verbose` (#395)

Branch `feat/lean-output` from `main` after PR 1 merges, in `~/repos/codecite-worktrees/lean-output-2`.

### Task 5: results without `indexed_at`; `--verbose` on the CLI text

**Files:**
- Modify:
  - `crates/codecite-core/src/store/{search,grep,definition,graph,read,context,cite}.rs` and `crates/codecite-spec/src/{requirements,diff}.rs`: remove `indexed_at` from `SearchResult`, `GrepMatch`, `Definition`, `Reference`, `GraphNode`, `ReadResult`, `CiteResult`, `Rule`, `Requirements` and `DiffResult`, and the `s.indexed_at` in their SELECTs. `Freshness` and `corpora` keep theirs.
  - `crates/codecite-core/src/store/read.rs`: `impl Display for ReadResult` drops the `<kind> · indexed` line.
  - `crates/codecite/src/main.rs`:
    - add `#[arg(long, short = 'v')] verbose: bool` to the `Search`, `Grep`, `Def`, `Read`, `Cite`, `Context`, `Diff` and `Requirements` variants, and pass it to their functions (lines ~135–430 and ~1053–1230);
    - add `fn indexed_suffix(store: &Store) -> anyhow::Result<String>`, which returns ` · indexed <Freshness::indexed_at>`;
    - with `verbose` and without `--json`, append it to the header line; for `read`, print `<kind> · indexed <t>` as the second line;
    - delete `provenance`, and the shared-field logic in `human`, `human_matches` and `human_definitions`;
    - `fn human_definitions(found: &Definitions, verbose: bool) -> String`.
  - `crates/codecite/src/graph.rs`: the same `verbose` flag on `RefsArgs` and the graph args (`json: bool` at ~64 and ~117), with the header suffix.
  - `crates/codecite-mcp/src/server.rs`: drop `indexed_at` from the tool descriptions.
  - The help text that documents output (main.rs ~121–224).

**Interfaces:**
- Produces: `verbose: bool` on those CLI commands only. `--json` ignores it.

- [ ] **Step 1: Write the failing tests** in `main.rs`'s test module:
  - `search_output_names_no_license_or_time`: `human(&results)` for two results has no `indexed`, and still has each citation, `function vfs_read` and the snippet line.
  - `verbose_search_header_carries_the_index_time`: run the search command function on the test corpus with `verbose = true`. The first line ends with ` · indexed <time>` from `store.freshness()`.
  - `def_hides_a_role_every_row_shares`: two `source` definitions; `human_definitions(&d, false)` has no ` · source`.
  - `def_shows_roles_when_rows_differ`: one `source` and one `test`; both roles are shown, with `verbose` false.
  - `def_verbose_shows_every_role`.
  - `read_has_no_kind_time_line_by_default`: `ReadResult::to_string()` is the citation line, a blank line, then the text.
  - `stale_answer_still_reports_stale`: with the existing stale-corpus fixture, the default text output and `--json` both still carry the stale warning or `stale_reason`.
  - In `codecite-mcp` tests, `mcp_output_matches_its_schema`: for `search`, `definition` and `read`, every key of the structured content is in the tool's `outputSchema` `properties`, and every `required` key is present.
  - `json_has_no_indexed_at`: `--json` search output has no `indexed_at` key, with or without `verbose`.
- [ ] **Step 2:** `cargo test --workspace` fails as expected.
- [ ] **Step 3: Implement.** Let the compiler find every `indexed_at` use.
- [ ] **Step 4:** `cargo test --workspace --locked` passes.
- [ ] **Step 5: Commit** `feat(cli): drop indexed_at from results, with the index time under --verbose`.

### Task 6: docs, docs examples and the byte measurement

**Files:**
- Modify:
  - `docs/reference.md`: every command's output, and `--verbose`.
  - `docs/usage.md` and `docs/how-it-works.md`, where they show output.
  - `docs/design.md`: the output rules (~526) and the "every result carries … `indexed_at`" wording.
  - `website/src/pages/index.tsx`: the hero caption that names `approach_only`, if Task 4 left it.
  - `scripts/docs-examples/output/*` and `website/src/data/examples.json` (regenerated).

- [ ] **Step 1: Update the prose docs.** Every output sample matches the new default. A sample that shows the index time is marked as `--verbose` output.
- [ ] **Step 2: Measure after.** Run detached: `cd experiments/cli-vs-rg && uv run cli-vs-rg run --detach --repo codecite --repo identity-model --repo linux --state warm --state hot`. "Before" is `results/summary.md` as committed on main before PR 1 (measured 2026-12-03); read it with `git show <PR 1's base>:experiments/cli-vs-rg/results/summary.md`. Put a before/after `median bytes` table per tool in `.pr-body.md`. If `uv run cli-vs-rg docs` exists (from #393), run it.
- [ ] **Step 3: Regenerate the docs examples.**
  - Run `cd scripts/docs-examples && uv run docs_examples.py build && uv run docs_examples.py run`.
  - Paste the new outputs under their `<!-- example: … -->` markers.
  - `uv run docs_examples.py check` must show no mismatch, and `uv run pytest -q` must pass.
- [ ] **Step 4: Check the site build.** `cd website && npm ci --ignore-scripts && npm run build` succeeds, with no broken anchors.
- [ ] **Step 5: Commit** `docs: describe the lean output and --verbose, and regenerate the examples`.
- [ ] **Step 6: Open PR 2** with `gh pr create --base main --title "feat: lean query output, with the index time under --verbose" --body-file .pr-body.md`. The body has `Closes #395`, its acceptance criteria, the byte table and the provenance section.
