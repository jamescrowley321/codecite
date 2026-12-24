# Freshness: a quick check per query

Issue #491. The diagnosis is in #490.

## Goal

A query on a local checkout asks only whether the checkout moved: HEAD
against the indexed commit, and git's index file for staged changes. It
visits no file of the work tree and never reads the per-file snapshot. It
warns and still answers. A manifest field and `--allow-stale` turn the check
off. `codecite index --if-stale` keeps the per-file check.

## Decisions

- **Warn, not stop.** A query on a moved checkout answers and says so, as
  before. `Store::check_fresh` is the one place every query passes with its
  `allow_stale`; refusing instead would be an error returned there when
  `Store::query_staleness` is stale.
- **Two records.** `freshness::Quick` (HEAD, the size and closing checksum of git's index file, a
  digest of what it stages) goes to `meta` as `local_freshness:<source id>`,
  one small row. `freshness::Snapshot` stays in `source_freshness` for
  `--if-stale`. No schema migration: `meta` already exists.
- **A refresh is not a change.** git rewrites its index file to refresh
  cached stat data (`git status`). The check compares the checksum git
  ends the file with first; when it moved it reads the file and compares a SHA-256
  of each entry's mode, object id, stage, intent-to-add and skip-worktree
  flags and path. Index versions 2, 3 and 4 and SHA-1 or SHA-256 object ids
  are read; a split index or anything else has no digest, so any write to it
  counts as a change.
- **Old corpora.** A corpus with no quick record is stale to a query
  (`no freshness record`) and to `--if-stale`, whose run records one.
- **The bypass.** `freshness_check = false` in a manifest or
  `.codecite.toml`, recorded in `meta` by the index run and reported by
  `corpora`. `--allow-stale` and the MCP tools' `allow_stale` skip the local
  check for one call. Neither touches the age rule or `--if-stale`.
- **`corpora` and the hooks report what a query reports**, so one word,
  stale, means one thing.

## Steps

1. `codecite-core/src/freshness.rs`: `Quick` (take, check, encode, decode),
   `entries_digest` for git's index file, `Taken` holding both records,
   `Change::IndexChanged`. Tests first: what the quick check sees and
   misses, a refresh, each index version, a split index, a SHA-256
   repository, a linked worktree, malformed bytes, and that it visits no
   file.
2. `codecite-core/src/store/staleness.rs`: `query_staleness` (quick),
   `full_staleness` (per file), `staleness_after`, `freshness_check`. The
   check runs on the query's thread, after it; the thread and the serial
   snapshot read go.
3. `store/write.rs`: `set_freshness` writes both records and
   `delete_sources_except` drops both; the run records `freshness_check`.
4. `codecite-index`: `freshness_check` in the manifest and `.codecite.toml`.
5. `codecite` and `codecite-mcp`: pass `allow_stale` to the check;
   `index --if-stale` calls `full_staleness`; `corpora` reports
   `freshness_check` when it is off.
6. Tests through the binary in `crates/codecite/tests/freshness.rs`.
7. Docs: `docs/design.md`, `docs/how-it-works.md`,
   `docs/reference/indexing.md`, `manifest.md`, `agents.md`,
   `docs/usage.md`, and the harness READMEs that describe the old check.
8. Measure: `search-speed compare` on Keycloak and Kubernetes, one `def`
   in the server on Linux, `strace -c` of one `def`.
