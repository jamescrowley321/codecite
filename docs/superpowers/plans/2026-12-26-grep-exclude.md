# grep: leave out paths with a glob (#514)

`codecite grep` keeps matches under a glob with `--path` and has no way to
leave paths out. On a library whose tests repeat every term, test files fill
the page; a call prints at most `max_results` matches, so filtering its
output afterwards loses matches that were never printed.

## Where the path filter is applied

`Store::grep` (`crates/codecite-core/src/store/grep.rs`) picks its documents
with one SQL statement, `d.path GLOB ?2` for `--path`, and scans only those.
The matches kept and the count past the limit both come from that scan, so a
filter in the statement narrows the header's total with no other change.
`check_path_glob` (`store/search.rs`) refuses `{a,b}` alternatives, which
SQLite's `GLOB` would read as literal braces.

## Decisions

- **`--exclude <GLOB>`, repeatable.** `GrepQuery` gains `exclude`, a list of
  globs; the CLI takes `--exclude` any number of times and the MCP `grep`
  tool an `exclude` array. A file is left out when its path matches any of
  them. With `--path` a file must match `--path` and none of the excludes.
- **One glob syntax.** Each exclude becomes `AND d.path NOT GLOB ?` in the
  same statement, so it is SQLite's `GLOB` as `--path` is: `*` matches `/`,
  case matters, the whole path must match. No second matcher in Rust.
- **The same `bad_path` error.** Every exclude goes through
  `check_path_glob`. Its advice, "run one call per path", is wrong for an
  exclude, so the reason is reworded there: give the option once per path.
- **An unfiltered grep runs the statement it ran before.** The clauses are
  appended only when there are excludes, so the text of the statement, its
  plan and its cached handle are unchanged without them.
- **Excluding everything is no matches.** No document is selected, the scan
  finds nothing, and the CLI prints `no matches`; it is not an error.
- **A spec is matched by its document path** (its source's name), as
  `--path` matches it.
- **`search` is left alone.** Its path filter sits in three candidate
  statements (BM25, symbols, dense) that feed ranking, and its header and
  JSON are being changed elsewhere. It can take the same option in its own
  change.

## Steps

1. Tests in `store/grep.rs`: an exclude leaves files out; several excludes
   add up; `path` and `exclude` together; the total counts only what passes
   both, with a cut list; excluding everything is an empty result; a brace
   glob in an exclude is `bad_path` naming the glob; a `[{]` class passes.
2. `GrepQuery::exclude`, the statement and the check. Update the other
   places that build a `GrepQuery`.
3. CLI: `--exclude` on `grep`, in the help and its examples; tests in
   `crates/codecite/tests/search.rs` for the header total, `no matches` and
   the error.
4. MCP: `exclude` on `GrepParams`, the tool description, the schema test and
   a call test.
5. Docs: `docs/reference/queries.md`, `docs/reference/agents.md`,
   `docs/usage.md` with the agent snippet, `docs/design.md`, the plugin
   skill.
