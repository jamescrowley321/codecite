# Lean output and the policy crate: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task by task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** By default, every query answers without license or index-time noise, and today's detail is behind `--verbose`. Then licensing moves out of the core into an opt-in `codecite-policy` crate that acts only at index time.

**Architecture:**
- A `Lean` trait in `codecite-core` clears the noisy fields of each result type before the CLI prints or serialises it, or the MCP returns it. Verbose means "don't call `lean()`".
- `indexed_at` becomes `Option<String>` on every result type, so a leaned result serialises without it and the MCP output schema stays valid.
- In the second PR, the license columns, fields and instructions leave the core.
- `codecite-policy`:
  - parses the manifest's `[policy]` and its per-source `use` and `license`;
  - gives indexing the set of sources to skip;
  - gives `add` a license detection function.
- `codecite-index` takes both as plain data and never depends on the policy crate.

**Tech Stack:** Rust workspace (clap, serde, schemars, rmcp, rusqlite, toml). The Python harnesses use uv.

**Spec:** `docs/superpowers/specs/2026-12-04-lean-output-design.md`

## Global Constraints

- Two PRs, in order, never stacked:
  - **PR 1** is Tasks 1–4, on `feat/lean-output`, which already holds the spec and this plan.
  - **PR 2** is Tasks 5–8, on `refactor/policy-crate`, cut from `main` after PR 1 merges, in its own worktree under `~/repos/codecite-worktrees/`.
- Before every push, run `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked`.
- Test-first. Every commit is conventional and ends with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- No new third-party dependencies (`deny` gate). `codecite-policy` uses only workspace dependencies already in `Cargo.toml` (`toml`, `serde`, `thiserror`).
- Default output keeps every precision signal:
  - citations (code commits abbreviated to 12 characters in text, as today) and line ranges;
  - kind, symbol and section title;
  - `ambiguous` and every candidate;
  - `dirty` and `older version pinned`;
  - `stale_reason`, freshness errors and every typed error;
  - snippets, `read` text and truncation marks.
- "Verbose" means the same in CLI text, `--json` and MCP. No configuration file or environment variable controls it.
- No change to ranking, snippet sizes, limits or citation forms. In PR 2, the retrieval and history benchmarks must give identical recall.
- Never edit `evals/tasks/replay-*/hidden/**`. Those tasks are frozen.
- PR bodies carry `Closes`/context, the acceptance criteria, and an AI provenance section with `- [x] A human has reviewed this change and is accountable for it`.

## Review Focus

1. **A corpus with a mix of license classes or index times** (results from two sources): the default prints no per-line license or time. `--verbose` prints them per line, as today.
2. **`def` where every row shares a role, against rows that mix `source` and `test`:** the role is hidden in the first case and shown in the second.
3. **MCP structured output validated against the advertised output schema** after `indexed_at` becomes optional, in both modes. A client that validates must accept both.
4. **A stale corpus:** `stale_reason` and the stale errors still appear by default. `lean()` must never touch them.
5. **PR 2:** a manifest that still has `use` or `license` but no `[policy]` fails with a message naming `[policy] license = true`. It must not silently index an `excluded` source.

---

## PR 1: lean output and `--verbose`

### Task 1: `Lean` and optional `indexed_at` in the core

**Files:**
- Create: `crates/codecite-core/src/store/lean.rs` (the trait, its implementations for core types, and tests)
- Modify:
  - `crates/codecite-core/src/store.rs` (module declaration and `pub use`)
  - `crates/codecite-core/src/lib.rs` (re-export `Lean`)
  - `crates/codecite-core/src/store/{search,grep,definition,graph,read,context}.rs`: `indexed_at: String` becomes `Option<String>` with `#[serde(skip_serializing_if = "Option::is_none")]` on `SearchResult`, `GrepMatch`, `Definition`, `Reference`, `ReadResult` and `Rule`. `GraphNode` and `CiteResult` are already optional.
  - `crates/codecite-spec/src/{requirements,diff}.rs`: the same on `Requirements` and `DiffResult`, plus `impl Lean` for both.
  - Every constructor and test fixture that sets `indexed_at`, as `Some(...)`.
  - `crates/codecite/src/main.rs`, `crates/codecite/src/graph.rs`: `provenance` takes `indexed_at: Option<&str>` and prints ` · indexed <t>` only when it is `Some`. The output stays byte-identical, because nothing calls `lean()` yet.

**Interfaces:**
- Produces: `pub trait Lean { fn lean(&mut self); }`, exported as `codecite_core::Lean`.
- Implemented for:
  - leaves: `SearchResult`, `GrepMatch`, `Definition`, `Reference`, `GraphNode`, `ReadResult`, `CiteResult`, `Rule`, `Requirements`, `DiffResult`. A leaf's `lean()` sets `license_class`, `instruction` and `indexed_at` to `None`.
  - containers: `SearchResults`, `GrepResults`, `Definitions`, `References`, `Graph`, `Context`. A container's `lean()` calls `lean()` on each item.
  - `Answer<T: Lean>`: leans `result` and leaves `stale_reason` untouched.

- [ ] **Step 1: Write the failing tests** in `lean.rs`:
  - `lean_clears_license_instruction_and_time_on_a_search_result`: build a `SearchResult` with `license_class: Some("approach_only")`, `instruction: Some(APPROACH_ONLY_INSTRUCTION.into())` and `indexed_at: Some("2026-12-03T04:36:24Z")`. After `lean()`, all three are `None`, and `citation`, `kind`, `symbol`, `snippet` and `dirty` are unchanged.
  - `leaned_json_has_no_license_instruction_or_time_keys`: `serde_json::to_value(&leaned)` has no `license_class`, `instruction` or `indexed_at` key.
  - `answer_lean_keeps_stale_reason`: `Answer { result: SearchResults{..}, stale_reason: Some("app: src/lib.rs changed") }.lean()` keeps `stale_reason`.
  - `definitions_lean_keeps_ambiguous_and_every_result`: two definitions with `ambiguous: true`. After `lean()`, `ambiguous` is true, `results.len()` is 2 and `total` is unchanged.
- [ ] **Step 2:** `cargo test -p codecite-core lean` fails, because `Lean` doesn't exist.
- [ ] **Step 3: Implement** the trait, the optional `indexed_at` and the `provenance` change.
- [ ] **Step 4:** `cargo test --workspace --locked` passes. Every existing output test still passes unchanged, which proves the output is byte-identical.
- [ ] **Step 5: Commit** `refactor(core): add Lean and make indexed_at optional on results`.

### Task 2: `--verbose` in the CLI

**Files:**
- Modify:
  - `crates/codecite/src/main.rs`: the `Search`, `Grep`, `Def`, `Read`, `Cite`, `Context`, `Diff` and `Requirements` variants, and the functions `search`, `grep`, `def`, `read`, `cite`, `diff` (lines ~135–430 and ~1053–1230); `human_definitions`; `ReadResult`'s human form.
  - `crates/codecite/src/graph.rs`: `RefsArgs` and the graph args (`json: bool` at lines ~64 and ~117), `human_references` and `human_graph`.
  - `crates/codecite-core/src/store/read.rs`: `impl Display for ReadResult` (line ~116).
  - The help text that documents output (main.rs ~121–224) mentions `--verbose`.

**Interfaces:**
- Consumes: `codecite_core::Lean` (Task 1).
- Produces:
  - A `verbose: bool` field, `#[arg(long, short = 'v')]`, on each of those commands.
  - Each command function gains `verbose: bool`. When it is false, it calls `answer.lean()` before printing, for the text and for `--json` alike.
  - `fn human_definitions(found: &Definitions, verbose: bool) -> String`.

- [ ] **Step 1: Write the failing tests** in `main.rs`'s test module, next to `the_human_form_puts_shared_fields_in_one_header`:
  - `default_search_output_names_no_license_or_time`: leaned results from two sources with different classes and times. `human(&results)` contains no `approach_only`, `adapt`, `indexed`, or line starting `instruction:`, and still contains each citation, `function vfs_read`, and the snippet line.
  - `verbose_search_output_is_todays`: the same results, not leaned. Same output as before this PR. Reuse the existing expected strings from `the_human_forms_print_an_approach_only_results_instruction`.
  - `def_hides_a_role_every_row_shares`: two definitions, both `role: "source"`. `human_definitions(&d, false)` has no ` · source`.
  - `def_shows_roles_when_rows_differ`: one `source` and one `test`. Both roles are shown, with `verbose` false.
  - `def_verbose_shows_every_role`: both `source`, with `verbose` true. ` · source` is on each row.
  - `read_default_has_no_kind_time_line`: a leaned `ReadResult`'s `to_string()` is the citation line, a blank line, then the text (no `code · …` line). Not leaned, it is today's form.
  - `stale_answer_still_reports_stale_by_default`: with the existing stale-corpus fixture used by the stale tests in `main.rs`, the default search output still carries the stale warning.
- [ ] **Step 2:** `cargo test -p codecite` fails as expected.
- [ ] **Step 3: Implement.**
  - `ReadResult::fmt` writes the `<kind> · …` line only when `indexed_at.is_some()`.
  - `human_definitions` writes `· <role>` on a row when `verbose` is set, or when the rows don't all share one role.
- [ ] **Step 4:** `cargo test --workspace --locked` passes. Existing tests that pinned today's output either feed un-leaned data (and stay) or are switched to the verbose path.
- [ ] **Step 5: Commit** `feat(cli): lean default output, with today's under --verbose`.

### Task 3: `verbose` on the MCP tools

**Files:**
- Modify: `crates/codecite-mcp/src/server.rs`:
  - the params structs `SearchParams`, `GrepParams`, `ReadParams`, `DefinitionParams`, `ReferencesParams`, `GraphParams`, `ContextParams`, `DiffParams` and `RequirementsParams` (lines ~25–260);
  - the tool bodies (lines ~479–720);
  - the tool `description` strings.

**Interfaces:**
- Consumes: `Lean` (Task 1).
- Produces:
  - On each params struct listed: `#[serde(default)] pub verbose: bool`, documented "Also return `indexed_at`, the license class and any license instruction."
  - Each tool calls `.lean()` on its `Answer` unless `verbose` is set.

- [ ] **Step 1: Write the failing tests** in the server's test module, using the existing `Session` helper (`ok`):
  - `search_omits_license_and_time_by_default`: `ok("search", json!({"query": ...}))`. No result object has `license_class`, `instruction` or `indexed_at`.
  - `search_verbose_returns_them`: with `"verbose": true`, each result has `indexed_at`, and `license_class` where the fixture sets one.
  - `definition_default_keeps_ambiguous_and_candidates`.
  - `default_and_verbose_output_validate_against_the_output_schema`: for `search`, `definition` and `read`, validate the structured content against the tool's advertised `outputSchema`, in both modes. Reuse the schema check the existing tests use, if one exists. Otherwise compare the content's keys against the schema's `properties` and `required`, and assert `indexed_at` is not in `required`.
- [ ] **Step 2:** `cargo test -p codecite-mcp` fails.
- [ ] **Step 3: Implement.** In each tool description, replace "license class, indexed_at" with a closing sentence: "`verbose` adds indexed_at, the license class and any license instruction." `read`'s sentences about `quote` and `approach_only` instructions are kept, prefixed with "With `verbose`, ".
- [ ] **Step 4:** `cargo test --workspace --locked` passes.
- [ ] **Step 5: Commit** `feat(mcp): lean tool results, with today's under verbose`.

### Task 4: docs, docs examples and the byte measurement

**Files:**
- Modify:
  - `docs/reference.md`: every command's output description, and the MCP tools' parameters.
  - `docs/usage.md`.
  - `docs/design.md`: the rule "Every result carries its license class" (~line 521). Results carry it only with `--verbose`/`verbose`.
  - `docs/how-it-works.md`, where it shows output.
  - `website/src/pages/index.tsx`: the caption under the hero terminal names `approach_only`. Drop that sentence.
  - `scripts/docs-examples/output/*`, `website/src/data/examples.json` (regenerated).

- [ ] **Step 1: Measure before.** In the primary checkout at `main`, run detached:
  `cd experiments/cli-vs-rg && uv run cli-vs-rg run --detach --repo codecite --repo identity-model --repo linux --state warm --state hot`.
  Then record each tool's `median bytes` from `results/summary.md` into the PR body's draft, in this worktree (`.pr-body.md`, not committed).
- [ ] **Step 2: Update the prose docs** listed above. Every output sample in them matches the new default. A sample that shows license or time is marked as `--verbose` output.
- [ ] **Step 3: Regenerate the docs examples:**
  `cd scripts/docs-examples && uv run docs_examples.py build && uv run docs_examples.py run`.
  Then paste the new outputs under their `<!-- example: … -->` markers. `uv run docs_examples.py check` must print no mismatch, and `uv run pytest -q` must pass.
- [ ] **Step 4: Measure after** on this branch with the same command. Rerun `cd experiments/cli-vs-rg && uv run cli-vs-rg docs` if #393 has merged, otherwise skip it. Add the before/after byte table to `.pr-body.md`.
- [ ] **Step 5: Check the site build.** `cd website && npm ci --ignore-scripts && npm run build` succeeds, with no broken anchors.
- [ ] **Step 6: Commit** `docs: describe the lean output and --verbose, and regenerate the examples`.
- [ ] **Step 7: Open PR 1** with `gh pr create --base main --title "feat: lean query output, with today's detail under --verbose" --body-file .pr-body.md`. The body links the spec and lists the byte deltas.

---

## PR 2: `codecite-policy`

Branch `refactor/policy-crate` from `main` after PR 1 merges, in `~/repos/codecite-worktrees/policy-crate`.

### Task 5: the `codecite-policy` crate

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

### Task 6: index and CLI use the policy; the index crate forgets licenses

**Files:**
- Modify:
  - `crates/codecite-index/src/manifest.rs`: remove `license` and `license_class` from `GitSource`, `LocalSource`, `DocumentSource` and `GuidanceSource` (lines ~51–193), the accessors `license()` and `license_class()` (~262–285), `excluded()` (~290), the adapt check (~590), the `LicenseClass` enum (~227) and the `AdaptForbidden` error variant (~367). Each source struct, which keeps `#[serde(deny_unknown_fields)]`, gains `#[serde(default, rename = "use")] _use: Option<serde::de::IgnoredAny>` and `#[serde(default, rename = "license")] _license: Option<serde::de::IgnoredAny>`. `Manifest` gains `#[serde(default)] _policy: Option<IgnoredAny>` under the name `policy`.
  - `crates/codecite-index/src/index.rs`:
    - `index_corpus` and `index_sources` gain `skip: &BTreeSet<String>`. Every `excluded(x.license_class)` test (lines ~150–435) becomes `skip.contains(name)`.
    - Source records write `license_spdx: None, license_class: None`. The columns go in Task 7.
  - `crates/codecite-index/src/add.rs`: `add_sources(path, corpus, urls, clones, detect: Option<fn(&Path) -> io::Result<Option<String>>>)`. It writes `license = "<spdx>"` only when `detect` is `Some` and it finds one. `Added::license` stays `Option<String>`.
  - `crates/codecite-index/src/lib.rs`: drop `mod license`, its re-exports and `LicenseClass`. Delete `crates/codecite-index/src/license.rs`.
  - `crates/codecite/Cargo.toml`: depend on `codecite-policy`.
  - `crates/codecite/src/main.rs`:
    - add `fn load_policy(manifest_path: &Path) -> anyhow::Result<codecite_policy::Policy>`, which reads the file and calls `Policy::from_manifest`;
    - call it on every path that runs `index_corpus` (lines ~851, ~2209, ~2297) and `add_sources`, passing `&policy.skipped()` and `policy.detector()`;
    - `add`'s message (~1031–1035) prints the license only when there is one, and the "check each license" line only under the policy.
  - Every other manifest consumer that sets `use` or `license`. Find them with `rg -n 'license_class|LicenseClass|detect_license' crates --glob '!crates/codecite-core/**' --glob '!crates/codecite-policy/**'`.

**Interfaces:**
- Consumes: `Policy`, `skipped()` and `detector()` (Task 5).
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

### Task 7: the core forgets licenses

**Files:**
- Create: `crates/codecite-core/migrations/0019_drop_license.sql`. It rebuilds `source` without `license_spdx` and `license_class`, following `0017_optional_license_class.sql`'s create, copy, drop and rename pattern and keeping both unique indexes.
- Modify:
  - `crates/codecite-core/src/store.rs`: append the migration with `read_compatible: false`. An older binary would still select the dropped columns. Update the `INSERT INTO source` statements (~805, ~1062, ~1122).
  - `store/write.rs`: remove `SourceRecord::license_spdx` and `license_class`.
  - `store/{search,grep,definition,graph,read,context,cite,corpora,run,staleness,scip}.rs` and `codecite-spec/src/{requirements,diff,cite,read}.rs`:
    - remove every `license_class` and `instruction` field, every `s.license_class` in a SELECT, `fn instruction`, `fn copy_instruction`, `APPROACH_ONLY_INSTRUCTION`, `QUOTE_INSTRUCTION` and `QUOTE_TRUNCATED_INSTRUCTION`, and the `instruction:`-escaping code in `read.rs` (~940) if nothing else needs it;
    - `Lean` now clears only `indexed_at`.
  - `crates/codecite/src/main.rs` and `graph.rs`: `provenance(indexed_at: Option<&str>)`, delete `write_instruction`, and remove the license from the `index`/`corpora` output.
  - `crates/codecite/src/hook.rs`: its fixtures.
  - `crates/codecite-mcp/src/server.rs`: drop every license sentence from the tool descriptions. `verbose` is now documented "Also return `indexed_at`."

**Interfaces:**
- Produces: `SCHEMA_VERSION == 19`. Result types have no `license_class` or `instruction`.

- [ ] **Step 1: Write the failing tests.**
  - `store.rs`: `a_v18_file_migrates_to_a_source_without_license_columns`. Open a file at version 18, using the existing older-version fixture pattern in `store.rs`. After opening, `PRAGMA table_info(source)` lists neither `license_spdx` nor `license_class`, and every source row and name is kept.
  - `lean.rs`: `verbose_json_has_no_license_or_instruction`. Serialise an un-leaned `SearchResult`: it has `indexed_at` and no `license_class` or `instruction`.
  - In `crates/codecite/tests/` (or `main.rs` tests): `no_license_reaches_the_core`. This is a source scan: `rg -l 'license_class|LicenseClass|APPROACH_ONLY' crates --glob '!crates/codecite-policy/**' --glob '!crates/codecite-core/migrations/**'` is empty. Write it as a Rust test that walks `crates/*/src` with `std::fs`, to avoid a process dependency.
- [ ] **Step 2:** `cargo test --workspace` fails.
- [ ] **Step 3: Implement.** Let the compiler guide the removals.
- [ ] **Step 4:** `cargo test --workspace --locked` passes.
- [ ] **Step 5: Commit** `refactor(core): drop license columns, fields and instructions`.

### Task 8: docs, examples and the recall check

**Files:**
- Modify:
  - `docs/reference.md`: the manifest fields table (`use` and `license` move under a new `[policy]` section that says they apply only with `license = true`), the `add` section (~line 186) and every output sample.
  - `docs/design.md`:
    - the License section (~515–521) is replaced by a short "Policy (opt-in)" section;
    - the non-goal line 34 is reworded to say licensing is an opt-in crate;
    - a row is added to the decisions table: "Licensing | An opt-in `codecite-policy` crate, index time only | Most corpora (research, own repos) need none; it kept output and the core heavier | A corpus needs answer-time policy";
    - the schema diagram (~185) loses the license columns.
  - `docs/usage.md`, `docs/how-it-works.md` and `README.md`, wherever they mention `use` or license classes.
  - `scripts/docs-examples/examples.toml` and its manifests, if any set `use`; then the regenerated outputs.

- [ ] **Step 1: Update the docs** listed above, then run `rg -n 'approach_only|license class|license_class|instruction:' docs README.md website/src`. Only the policy section and the historical specs and plans under `docs/superpowers/` should match.
- [ ] **Step 2: Regenerate the docs examples**: `build`, `run`, paste, `check`, `pytest`, as in Task 4 Step 3.
- [ ] **Step 3: Recall unchanged.**
  - Build the release binary, then run `cargo run -p codecite-bench --release -- …`, exactly as the CI `bench` job runs it (copy the command from `.github/workflows/ci.yml`'s bench job). Compare recall@1, recall@10 and MRR per class with main's latest CI bench log (`gh run view --job <id> --log`). They must be identical.
  - Do the same for the history benchmark command in that job.
  - Record both in `.pr-body.md`.
- [ ] **Step 4: Check the site build** as in Task 4 Step 5.
- [ ] **Step 5: Commit** `docs: describe the opt-in policy crate and regenerate the examples`.
- [ ] **Step 6: Open PR 2** with the title `refactor: move licensing into an opt-in codecite-policy crate`. Its body links the spec, carries the recall table and the provenance section.
