# `codecite index --if-stale` for git hooks (#339) — plan

**Goal:** a post-commit, post-checkout or post-merge hook runs
`codecite index --if-stale` in the background and the corpus stays current:
the run exits at once when nothing changed, exits 0 with one line when
another run holds the lock, and a commit made during an index is never lost.

**Settled by `docs/design.md`** (Decisions, "Freshness of a local corpus"):
`codecite index --if-stale` serves git hooks and there is no watcher. The
freshness check is #338's `Store::staleness`, which already counts a local
source with no freshness record as stale.

## Shape

- **What "stale" means for `--if-stale`.** The corpus file is missing, or
  it has no published run, or `meta.manifest_hash` differs from the
  manifest's sha256 (a work tree's is the sha256 of its `.codecite.toml`,
  so editing it reindexes), or `Store::staleness().stale`. The flag works
  with and without a corpus name; it conflicts with `--print-hashes`.
- **Check first, lock second.** The check opens the corpus read-only and
  takes no lock, so a fresh corpus costs one staleness check and the run
  exits 0 having written nothing (stdout empty, one `codecite: <corpus> is
  up to date` line on stderr).
- **The rerun marker.** `<corpus>.db.rerun`, beside `<corpus>.db.lock`.
  When `--if-stale` finds the lock held (`Error::CorpusLocked`), it creates
  the marker, then tries the lock once more: a holder that finished between
  the two would otherwise never see the marker. Still held → print
  `codecite: another run is indexing <corpus>; it will index again when it
  finishes` and exit 0. Taken → it is now the holder.
- **The holder loop.** Every run that holds the lock, with or without
  `--if-stale`, ends with: while the marker exists, remove it, then recheck
  staleness and index again if stale. Each recheck reads the manifest (a
  corpus's manifest file, or the work tree's `.codecite.toml`) again first,
  and the pass after it indexes from that copy, so an edit to it made
  mid-run is caught by its hash. Removing before rechecking means a
  marker set during the recheck or the reindex makes one more pass. A
  holder also removes a leftover marker when it takes the lock, since it is
  about to index anyway; an `--if-stale` holder then rechecks staleness
  under the lock (the run it raced may have just published) and exits if
  fresh. The snapshot is taken before the walk (#338), so a commit made
  mid-run always reads as stale on the recheck.
- **SCIP.** codecite runs no SCIP indexer yet (#236), so a hook run starts
  none. design.md and usage.md say a hook-driven run never starts one unless
  the repository is trusted in per-user config, so #236 inherits the rule.

## Tasks

### Task 1: the rerun marker in core

Files: `crates/codecite-core/src/store/run.rs`, `crates/codecite-core/src/error.rs`.

1. Test first (`run.rs` tests): `Store::mark_rerun(path)` creates
   `<corpus>.db.rerun`; `store.take_rerun()` returns `true` and removes it,
   then `false`; `take_rerun` on a store without a marker returns `false`.
2. Add `fn rerun_path(path)` beside `lock_path`, `pub fn mark_rerun(path:
   &Path) -> Result<()>` (an associated function: the caller holds no
   store) and `pub fn take_rerun(&self) -> Result<bool>`. A failure other
   than `NotFound` is a new `Error::RerunMarker { path, source }` with kind
   `rerun_marker`.
3. Add `pub fn manifest_hash(&self) -> Result<Option<String>>` reading
   `meta.manifest_hash`, with a test.

Learn: `match fs::remove_file(..) { Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false), .. }`
— a match guard turns one expected error into a value.

### Task 2: `--if-stale` on the CLI

Files: `crates/codecite/src/main.rs`.

1. Test first: `Cli::try_parse_from(["codecite", "index", "--if-stale"])`
   parses with and without a corpus; with `--print-hashes` it is an error
   (`let Err(err) = .. else { panic!() }`, since `Cli` has no `Debug`).
2. Add `if_stale: bool` to `Command::Index` (`conflicts_with =
   "print_hashes"`), thread it through `index_manifest` and `index_repo`
   to `run_index`.
3. `fn needs_index(path, manifest) -> anyhow::Result<bool>`: missing file,
   no published run, manifest hash differs, or `staleness().stale`.
4. In `run_index`: with `if_stale`, return early when `!needs_index`. Take
   the lock; on `CorpusLocked` (found with `err.downcast_ref::<codecite_core::Error>()`)
   and `if_stale`, mark, retry once, else print the note and return
   `Ok(())`. Without `if_stale` the error stays as it is.

Learn: `anyhow::Error::downcast_ref` reads the typed error back out of
an `anyhow` chain.

### Task 3: the holder loop

Files: `crates/codecite/src/main.rs`.

1. Factor the loop as `fn index_until_settled(store, stale: impl FnMut(&Store) -> Result<bool>, index: impl FnMut(&mut Store) -> Result<()>)`.
2. Test first with fakes: no marker → one index; marker set during the
   first index → a recheck, and a second index when the recheck says stale;
   marker set but fresh on recheck → no second index; marker removed at the
   end in every case.
3. Test with a real checkout (AC-3): a work tree indexed through the real
   `index_corpus`, where the first `index` call commits a change and marks
   the rerun before returning; after the loop, `staleness().stale` is false
   and the new file is searchable.
4. `run_index` calls it; each pass prints its summary.

Learn: `impl FnMut(..)` arguments let a test hand in closures that
count calls and mutate state, with no trait or mock crate.

### Task 4: end-to-end tests

Files: `crates/codecite/tests/freshness.rs` (or a new `tests/if_stale.rs`
sharing its helpers).

- AC-1: index, then `index --if-stale` → exit 0, empty stdout, `index_run`
  row count unchanged.
- AC-2: the test holds `<corpus>.db.lock` with `File::lock`, commits, runs
  `--if-stale` → exit 0, stderr says another run is indexing, marker
  exists. Releasing the lock and running plain `codecite index` removes
  the marker.
- AC-4: a corpus whose `source_freshness` rows are deleted → `--if-stale`
  indexes (a new `index_run` row, record back).
- A corpus never indexed → `--if-stale` indexes.

### Task 5: docs

- `docs/usage.md`, Index a repository: `--if-stale` and a hook recipe
  (`.git/hooks/post-commit`, linked from post-checkout and post-merge) that
  runs it in the background, `codecite index --if-stale >/dev/null 2>&1 &`;
  the lock note and the rerun marker under Index; SCIP never started by a
  hook.
- `docs/design.md`, Freshness: a bullet on `--if-stale`, the marker and
  the holder loop; the SCIP row notes hook runs.
- `--help` examples gain `codecite index --if-stale`.

### Task 6: gates

`cargo fmt --check`, clippy `-D warnings`, `cargo test --workspace
--locked`, `cargo deny check`. The change touches `codecite index`, so run
the history benchmark (`evals/history/run.sh` on a release build) and
commit `evals/history/results/`; every repository's `all` rows must match
the scorecard on the base branch, since the flag only decides whether a
run happens.
