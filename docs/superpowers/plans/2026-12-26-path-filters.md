# search and grep: several paths, `--exclude` on search, and no test code (#535)

`--path` takes one glob, so narrowing to three files is three calls. `search`
has no `--exclude`, which `grep` has (#514). And a path can't name the tests
written inside a source file, which on a Rust crate were half of a grep's
matches; the index knows which chunks those are since #528.

## Where the filters are applied

- `Store::grep` (`crates/codecite-core/src/store/grep.rs`) picks its
  documents with one statement and scans their stored text line by line.
- `Store::search` (`store/search.rs`) ranks in phase 1 with one of six
  statements built from one text (`rank_sql!`), and on a corpus with
  embeddings also with `DENSE`; the fused ranking runs both. Each has its
  own path clause.
- A chunk's role is `coalesce(c.role, d.role)`: its own when the chunker
  marked it as a test inside another file (migration 0022), its document's
  otherwise.

## Decisions

- **`path` is a list in both queries.** `SearchQuery.path` and
  `GrepQuery.path` become `&[String]`; a document passes when any glob
  matches. `SearchQuery` gains `exclude`, and both gain `no_tests`.
- **One path is bound, several are written.** Each statement keeps its
  clause `(?n IS NULL OR d.path GLOB ?n)`. With exactly one path that
  parameter carries it, so the statement text, its plan and its cached
  handle are the ones a single `--path` always had. With several the
  parameter is NULL and ` AND (d.path GLOB ? OR d.path GLOB ? …)` is written
  after it.
- **Excludes and no-tests are clauses, written only when used.** ` AND
  d.path NOT GLOB ?` per exclude; for tests ` AND coalesce(c.role, d.role)
  IS NOT 'test'` in search's statements and ` AND d.role IS NOT 'test'` in
  grep's. All read columns of rows the statement already reads: no join and
  no statement is added. `Store::narrowed` returns the statement untouched
  for a query that uses none of them, which a test holds it to.
- **A narrowed search skips the pre-cut,** as a filtered one already does:
  the pre-cut reads only the full-text index and can't apply a filter.
- **Ranking of what passes is unchanged.** The clauses only drop rows; the
  score expression and the order are the statement's own.
- **grep skips test lines with one lookup per scanned file.** A grep scans
  a file's text, not its chunks. With `no_tests`, and only then, it reads
  the line spans of the file's chunks whose role is `test` (by the
  `chunk_document` index), merges them and skips those lines before they
  are matched or counted, so the total counts only what passes.
- **A corpus from before chunk roles.** Such a file has no `chunk.role`
  column: search reads `d.role` there and grep makes no lookup, so test
  files are still left out and nothing claims the in-file tests were.
- **One cap.** `MAX_GREP_EXCLUDES` becomes `MAX_PATH_GLOBS` (32), for the
  paths and for the excludes of either command. More is `bad_path`, as is a
  glob with `{a,b}` alternatives. The path error's advice changes from "run
  one call per path" to giving the path once per alternative.
- **`path_keeps_no_file` covers several paths and search's excludes.** The
  `EXISTS` takes the same clauses. `no_tests` plays no part: a path holding
  only tests is a plain empty result.
- **The header names the options given.** `--path matches no indexed
  file`, `--exclude leaves out every indexed file` or `--path and --exclude
  keep no indexed file`, for `search` and `grep` alike. The CLI passes which
  were given beside `max_results`.
- **`--no-tests`.** No other flag negates, so there is no convention to
  follow; the name says what is left out.
- **MCP: `path` takes a string or an array.** One field, so a caller that
  sends a string is served as before and no second field can disagree with
  it. Its schema is `anyOf` a string and an array of at most 32 strings.
  `search` gains `exclude` and both tools gain `no_tests`.

## Steps

1. Core: the query fields, `check_paths`, `glob_clauses`, `Store::narrowed`
   in the rank and dense statements, `path_keeps_no_file`; tests for several
   paths, excludes in every ranking, no tests, an old schema, the caps, and
   that an unnarrowed query's statements are untouched.
2. grep: the document statement, the test-span lookup; tests for the lines
   skipped, the total, an old schema and the lookup's plan.
3. CLI: repeatable `--path`, `--exclude` on search, `--no-tests`, the header
   wording; unit and end-to-end tests, one over a real Rust file with a
   test module.
4. MCP: the `path` forms, `exclude`, `no_tests`, descriptions and schema
   tests.
5. Docs: `docs/reference/queries.md`, `docs/reference/agents.md`,
   `docs/usage.md`, `docs/design.md`, the plugin skill and the CLI help. The
   agent snippet stays as it is: no line in it becomes false, and it has a
   length budget.
