# Optional license and use (#340) Implementation Plan

**Goal:** A manifest source may leave out `use` (and `license`). Such a
source has no license class: the human output prints none, results carry no
`instruction`, and the JSON leaves `license_class` out. Sources that set
`adapt`, `approach_only`, `quote` or `excluded` behave exactly as today.
`codecite add` keeps detecting `license` and stops writing `use`.

**Architecture:** The class becomes `Option` end to end. The manifest reads
`use` as `Option<LicenseClass>`; the store keeps a missing class as SQL
`NULL` in `source.license_class`, which a new migration makes nullable; each
result type holds `Option<String>` and skips it in JSON when `None`. The
instruction helpers take `Option<&str>` and return `None` for a missing
class, as they already do for `adapt`.

**Tech stack:** Rust (serde, rusqlite), SQLite migrations in
`crates/codecite-core/migrations/`.

**Decision:** `NULL` in the store, not a sentinel string such as `""` or
`"none"`: a sentinel would leak
into every query and test that reads the column, while `NULL` maps straight
onto Rust's `Option`.

---

## Task 1: the store accepts a source with no class

Files: `crates/codecite-core/migrations/0017_optional_license_class.sql`
(new), `crates/codecite-core/src/store.rs`,
`crates/codecite-core/src/store/write.rs`.

1. Test first (`store.rs` tests): open a fresh store and insert a source
   with `license_class` `NULL`; it fails today on `NOT NULL`. Also a test
   that a file at version 16 reads without the migration (it is
   read-compatible: every value an old file holds is still valid).
2. Write `0017_optional_license_class.sql`: rebuild `source` as `0003`
   does (`CREATE TABLE new_source`, copy, `DROP`, `RENAME`, recreate the
   `source_name` and `source_version` indexes), with every column the table
   has at version 16 (read it with `sqlite3 <corpus> .schema source` from a
   freshly indexed corpus) and `license_class TEXT` without `NOT NULL`.
   Foreign keys are off while migrating, so the tables that reference
   `source(id)` keep their rows.
3. Register it in `MIGRATIONS` with `read_compatible: true` and a comment
   saying why.
4. `SourceRecord::license_class` becomes `Option<&'a str>`; the insert binds
   it as is (rusqlite binds `None` as `NULL`). Update the struct literals in
   tests (`Some("adapt")`, `Some("quote")`).

Learn: `Option<&str>` implements rusqlite's `ToSql`, so `None` is written as
`NULL` with no special case; `row.get::<_, Option<String>>` reads it back.

## Task 2: results carry an optional class

Files: `crates/codecite-core/src/store/{read,search,grep,definition,graph,
context,requirements,diff,cite}.rs`, `crates/codecite-core/src/store/
{corpora,run,scip}.rs` (test literals), `crates/codecite/src/hook.rs`.

1. Tests first: in `definition.rs`'s licence test (the one looping over
   classes), add a source with no class: `search`, `grep`, `def`, `read`
   and `cite` give `instruction: None`, and their JSON has no
   `license_class` key. In `read.rs`, the human form of a result with no
   class prints ` · indexed <at>` with no class before it.
2. Change `instruction` and `copy_instruction` in `read.rs` to take
   `Option<&str>`; `None` gives `None`.
3. Every result field `license_class: String` becomes `Option<String>`
   with `#[serde(skip_serializing_if = "Option::is_none")]`; row reads use
   `Option<String>`. `graph.rs` and `cite.rs` already hold
   `Option<String>`; their reads of the column change only.
4. Human forms (`read.rs` and `requirements.rs` Display, `diff.rs`
   header): print ` · <class>` only when there is one.
5. `diff.rs` `stricter`: takes `Option<&str>`; a missing class ranks below
   `adapt`, so a diff between a classed and an unclassed version keeps the
   class.

Learn: `#[serde(skip_serializing_if = "Option::is_none")]` leaves the key out
instead of writing `null`; `Option::as_deref` turns `&Option<String>` into
`Option<&str>` for the helpers.

## Task 3: the manifest and the index runs

Files: `crates/codecite-index/src/{manifest,index,walk,fetch,spec,clone,
add}.rs`, `crates/codecite-index/tests/*`.

1. Tests first (`manifest.rs`): a manifest whose sources set neither `use`
   nor `license` parses, each source's class is `None`; one that sets
   `license = "GPL-3.0-only"` and no `use` parses (only `adapt` is judged).
   In `index.rs`, indexing such a manifest stores `license_class` `NULL`.
2. `license_class: Option<LicenseClass>` on every source type
   (`#[serde(rename = "use", default)]`); `Source::license_class` returns
   `Option<LicenseClass>`.
3. Add `Source::is_excluded` (and the same on each source struct, or a
   free `fn excluded(Option<LicenseClass>) -> bool`) so the many
   `!= LicenseClass::Excluded` checks in `index.rs` read as one call;
   the copyleft check compares with `Some(LicenseClass::Adapt)`.
4. The walk and record builders pass `class.map(LicenseClass::as_str)`.
5. The unknown-key error message lists the same keys; only `use`'s
   requiredness changes.

Learn: serde already treats a missing `Option` field as `None`; `default`
makes that explicit next to `rename`. `Option::map(LicenseClass::as_str)`
passes a method as a function.

## Task 4: the CLI and MCP output

Files: `crates/codecite/src/{main,graph}.rs`,
`crates/codecite-mcp/src/server.rs`.

1. Tests first (`main.rs` tests): a search, grep, def and refs group whose
   results have no class prints a header `<n> result(s) · indexed <at>`
   and no class on each line; mixed classes still print per line.
2. The shared-provenance headers compare `Option<String>` and print
   ` · <class>` only for `Some`; `escape_controls` takes the inner `&str`.
3. MCP: the field it builds from a class takes the option; the JSON tests
   for classed sources stay byte for byte.
4. `codecite add` (`add.rs`, `main.rs`): stop writing `use`; keep
   `license` when detected. Print `added <url> @ <commit> · <license>` and
   `check each license, then run: codecite index <corpus>`. The add tests
   that read the written manifest assert no `use` line; the clone helper
   that built a `GitSource` with `LicenseClass::Adapt` passes `None`.

## Task 5: docs and gates

Files: `docs/design.md`, `docs/usage.md`.

1. `docs/usage.md`: the manifest table says `use` is optional, what a
   source without it gets (no class, no `instruction`, no `license_class`
   in JSON), the human-form templates mark the class optional (they
   already bracket the provenance suffix), and `add` no longer proposes
   `use`.
2. `docs/design.md`: the schema line (`license_class TEXT`), "Each source
   needs `use`" becomes optional, "Every result carries its license class"
   becomes "a result from a classed source", detection no longer writes
   `use`, the manifest example comment.
3. Run the gates: `cargo fmt --check`, `cargo clippy --workspace
   --all-targets --locked -- -D warnings`, `cargo test --workspace
   --locked`, `cargo deny check`. The identity, FHIR and CLI tests over
   classed sources must pass unchanged: that is the byte-for-byte check.
4. Exercise the real CLI: a scratch git repo (`git init` + commit), a
   manifest with a local source and no `use`, `codecite index`, then
   `search`, `grep`, `def`, `read` in human and `--json` forms; then add
   `use = "approach_only"` and see the class and instruction come back.
5. History benchmark: this changes indexing and the CLI's output, so build
   release and run `evals/history/run.sh`; its manifests set
   `use = "adapt"`, so the `all` rows must match `origin/<base>`'s
   scorecard.
