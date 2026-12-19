# codecite codegraph: read a repository's CodeGraph index (#455)

Issue #455. `experiments/graph-reuse/` advised against importing CodeGraph's
graph into a corpus: its stored callers are trustworthy (precision 1.00,
recall 0.85), its callees and references are not, and its schema is its own.
This adds a reader instead: `codecite codegraph` opens
`.codegraph/codegraph.db` read-only at query time and copies nothing.

## Decisions

- **One module**, `crates/codecite/src/codegraph.rs`, with the `codegraph`
  subcommand wired in `main.rs`. `rusqlite` moves from a dev-dependency of
  the `codecite` crate to a dependency (it is already a workspace
  dependency).
- **Finding the index.** From `--path` (default: the current directory),
  each directory up to and including the git repository root (the first
  holding `.git`) is checked for `.codegraph/codegraph.db`. None is an
  error naming the directory, exit 1.
- **Read-only, three ways.** Opened with `SQLITE_OPEN_READ_ONLY`
  (`mode=ro`), then `PRAGMA query_only = ON`, and `SQLITE_LIMIT_ATTACHED`
  set to 0 so `ATTACH` fails. `sql` also refuses any statement SQLite does
  not report read-only (`sqlite3_stmt_readonly`), more than one statement,
  and anything that does not start with `SELECT`, `WITH`, `VALUES`,
  `EXPLAIN` or a pragma on a short list that only reads.
- **Pinned schema.** `max(version)` of `schema_versions` must be in
  `SUPPORTED = [9]`; anything else is refused naming both.
- **Symbols.** `callers` and `callees` take a node ID, else a qualified
  name or a name together, leaving out `import` and `file` nodes. Several
  matches is an error listing each candidate's ID, citation, kind and
  qualified name; nothing is merged.
- **Callees carry the caveat** from graph-reuse in every output, human and
  JSON.
- **Freshness.** Each cited file is checked against `files` (size, and
  `modified_at` in milliseconds within 1 ms); a changed, missing or unlisted
  file marks the result `stale`. `status` counts stale files.
- **Bounded output.** `--limit` on `search`, `callers`, `callees` (default
  50) and `sql` (default 100), with a "more" note when cut.
- **`--json`** on every subcommand.

## Steps

1. Tests first in `crates/codecite/tests/codegraph.rs`: a fixture database
   built with CodeGraph 1.6's schema-9 DDL; no index, unknown version, each
   subcommand, an ambiguous name, a stale file, each `sql` refusal, and the
   database's bytes and mtime unchanged after every subcommand.
2. `codegraph.rs`: find, open, check, then each subcommand.
3. Docs: `reference.md` (every subcommand and option), a short
   `usage.md` section, `design.md` (interfaces table, decision row).
4. By hand against a real CodeGraph index; results in the PR.
