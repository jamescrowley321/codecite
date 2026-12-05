# Local source freshness by changes (#338) — plan

**Goal:** a corpus whose sources are local checkouts is never refused on
age. A query on it prints one `stale` line (and JSON carries
`stale_reason`) when HEAD moved or the working tree changed since the index
run. Git sources keep `max_age_days`; in a mixed corpus each source is
judged by its own rule and the corpus is stale when any source is.

**Settled by `docs/design.md`** (Decisions, "Freshness of a local corpus"):
a query never refuses a local corpus on age, it prints a `stale` line, it
stays read-only and bounded, and there is no watcher.

## The cost budget decides the shape

Warm `codecite search` answers in 3.8–4.9 ms p50 on the small repositories
(`experiments/cli-vs-rg/README.md`), so the acceptance budget of 10% is
about 0.4 ms. One `git` spawn costs about 1 ms (`git rev-parse HEAD`), and
`git ls-files --others --exclude-standard` about 6 ms on this repository.
So the common path spawns nothing:

1. **HEAD, in process.** Read `<gitdir>/HEAD`; for `ref: refs/heads/x`
   read `<commondir>/refs/heads/x`, else look it up in `packed-refs`. A
   `.git` file (`gitdir: …`, a linked worktree) and `commondir` are
   followed. Anything else (reftable, a symbolic ref chain, an unreadable
   file) falls back to `git rev-parse HEAD`.
2. **Every file, by stat.** The index run records, for every path git
   lists in the source (`git ls-files --cached --others --exclude-standard`,
   the walk's own list), its size and mtime in nanoseconds, or that it is
   missing; and the mtime of every directory git doesn't ignore and of
   every directory holding a listed file. One `git ls-files -t` call gives
   both the files and the untracked list; directories are statted before
   it and files after. A query lstats each. Any file whose size or mtime
   differs, or that appeared or vanished, makes the source stale. This
   covers the issue's fingerprint of the dirty set (each dirty or
   untracked file's path, size and mtime) and also a clean file edited
   after the run. A file whose mtime is within 2 s of the snapshot's time
   is racy, as in git: its content's SHA-256 is recorded too and compared
   whenever its stat still matches; a racy directory is recorded with no
   mtime, so the check always asks git. Only a regular file's content is
   hashed (opened with `O_NOFOLLOW`, streamed, at most 8 MiB, a larger one
   counting as changed); a symlink's digest is its target's text.
3. **Directories, confirmed by git.** A directory's mtime changes when an
   entry is added or removed, which is how a new untracked file shows. A
   build writing ignored files changes it too, so a directory mismatch
   alone runs the slow path: `git ls-files -z --others --exclude-standard`
   through the trusted git runner, and the source is stale only when the
   untracked set differs from the recorded one.

A source is stale with one reason, the first found in this order:
`no_record` (indexed before this change), `head_moved`, `files_changed`
(naming the first path in sort order), `untracked_added`,
`listing_changed` (git's index or `info/exclude` moved and its listing
differs: `git add -f`, `git rm --cached`). A git source past
`max_age_days` is `too_old`. The record is taken **before** the walk, so a
file edited during the run makes the corpus stale rather than fresh: the
check can be wrong only towards `stale`.

## Tasks

### Task 1 — a shared, trusted git command in core

- Move the environment of `codecite_index::walk::git::run` (fsmonitor off,
  `GIT_OPTIONAL_LOCKS=0`, empty `GIT_ALLOW_PROTOCOL`, `GIT_NO_LAZY_FETCH`,
  `LC_ALL=C`, `GIT_DIR`/`GIT_WORK_TREE`/`GIT_INDEX_FILE` removed) into
  `codecite_core::git::command(root) -> std::process::Command`, and have
  the walk's `run` build on it, so the query-time check and the walk can't
  drift apart.
- Test: the existing walk tests (`walk_never_runs_commands_from_the_repository_config`,
  `walk_never_fetches_missing_objects_from_a_promisor_remote`) still pass;
  a core unit test that `command` sets each variable.
- Learn: a function returning a `Command` builder lets callers add args
  and choose `.output()` or `.status()`; `Command` methods take `&mut self`
  and return it, so they chain.

### Task 2 — `codecite_core::freshness`: take and check a snapshot

- `Snapshot { head: String, files: Vec<FileStat>, dirs: Vec<DirStat>, untracked: Vec<String>, git_state: String }`
  with `Snapshot::take(root) -> Result<Snapshot>` and
  `Snapshot::check(&self, root) -> Result<Option<Change>>`, where `Change`
  is an enum (`HeadMoved { from, to }`, `FileChanged { path }`,
  `UntrackedAdded`, `ListingChanged`) with a `Display` giving the reason text and a
  `kind()` giving `head_moved` and so on.
- `head(root)` reads HEAD in process as above, falling back to
  `git rev-parse HEAD`.
- Encode `files`, `dirs` and `untracked` as compact blobs (`path\0size\0mtime_ns\0digest\0`,
  sorted by path) so an 80,000-file checkout reads back fast; decode
  rejects a malformed blob as `InvalidCorpus`.
- Tests (fixtures through `codecite-index`'s `test_repo` pattern, or a
  small `git init` helper in core's tests): fresh after take; a commit,
  a checkout of another branch, an edit to a clean file, an edit to an
  already-dirty file, a new untracked file, a deleted file each give the
  right `Change`; a new ignored file in a tracked directory stays fresh
  (slow path confirms); a linked worktree and a packed ref resolve HEAD
  without the fallback; a reftable-like unknown layout uses the fallback.
- Learn: `std::fs::symlink_metadata` is lstat; `MetadataExt::mtime_nsec`
  from `std::os::unix::fs` (and the portable `modified()` on other
  targets, behind `#[cfg(unix)]`).

### Task 3 — store the record

- Migration `0018_source_freshness.sql`, read-compatible:
  `CREATE TABLE source_freshness (source_id INTEGER PRIMARY KEY REFERENCES source(id) ON DELETE CASCADE, head TEXT NOT NULL, files BLOB NOT NULL, dirs BLOB NOT NULL, untracked BLOB NOT NULL)`.
  An older file opened read-only has no table: the reader treats that as no
  record (`no_record`), never as an error.
- `Store` write API to replace a source's record in the run's transaction.
  `codecite-index` takes the snapshot for each local source before
  `walk_local` and writes it with the source.
- Tests: an index run stores one row per local source and none for git or
  document sources; a reindex replaces it; removing the source removes it.
- Learn: `ON DELETE CASCADE` with foreign keys on; `rusqlite` blobs as
  `Vec<u8>` / `&[u8]`.

### Task 4 — judge the corpus

- `Store::staleness() -> Result<Staleness>`: per source, local by its
  snapshot (`no_record` when absent), git by age; `Staleness { stale, reason }`.
- `check_fresh(allow_stale)` refuses with `StaleIndex` only when a source
  judged by age is past `max_age_days`;
  a local-only corpus older than `max_age_days` answers. The local check
  runs only on demand (Task 5), so `check_fresh` stays cheap for corpora
  with no git source.
- `corpora` sets `stale` from `staleness()` and adds `stale_reason`.
- Tests: local-only and old answers without `allow_stale`; mixed with an
  old git source refuses; mixed with a changed local source is stale with
  its reason; `corpora` reports the same.

### Task 5 — say it: CLI and MCP

- CLI `open_corpus` callers for query commands print
  `codecite: stale: <corpus>: <reason>; run codecite index` on stderr (as
  the schema warning is), and `--json` output gains a top-level
  `stale_reason` (a string, left out when fresh).
- MCP tools add `stale_reason` to their JSON the same way; tool
  descriptions that say "a stale index is an error" say it of age only.
- Hook note (`hook.rs`): a stale local corpus says it is out of date and
  gives the index command, without "queries fail".
- Tests: `crates/codecite/tests/` CLI tests for each acceptance criterion:
  commit, checkout, edit, untracked file, already-dirty edit, no record,
  mixed, old local-only; reindex clears the line. MCP test asserting
  `stale_reason`.
- Learn: `serde_json::Value::as_object_mut` to add a field to serialized
  output; `#[serde(skip_serializing_if = "Option::is_none")]`.

### Task 6 — docs

- `docs/design.md`: Freshness section (age for git sources, snapshot for
  local ones, the order of reasons, the cost), the `source_freshness`
  table in Data model, the `corpora` row. `docs/usage.md`: the manifest's
  `max_age_days` comment, `corpora` JSON, the stale line.

### Task 7 — measure

- `experiments/local-freshness/`: a uv + Click script that times warm
  `codecite search` with the base and the new binary, alternating per
  call, on the five history repositories and on Linux, and a README with
  the medians and the overhead. The acceptance bar is at most 10% on the
  history repositories, judged on the warm CLI tier (the owner's ruling on
  #356; the hot MCP tier is out of scope for now); Linux is reported.
- Rerun the history benchmark (`evals/history/run.sh`) and commit
  `evals/history/results/`; compare with the base's scorecard.
