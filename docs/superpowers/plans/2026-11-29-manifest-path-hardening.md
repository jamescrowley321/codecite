# Harden the stored manifest path — plan (#266)

**Goal:** three SHOULD FIX items from the fourth review of #264: `manifest_pins` can no longer block on a FIFO swapped in after its check, `meta.manifest_path` is written in the run's one transaction, and `docs/design.md` stops claiming migration 5 refills full-text rows.

**Architecture:** `manifest_pins` (`crates/codecite-index/src/index.rs`) keeps its path pre-check, so a FIFO or device is never opened, then opens with `O_NONBLOCK | O_NOCTTY` on Unix and checks the opened handle's metadata, which decides, so a FIFO swapped in between can't block the open. `IndexRun` (`crates/codecite-core/src/store/run.rs`) gains `manifest_path: Option<&Path>`, which `Store::publish_run` writes (or deletes, for `None`) beside `manifest_hash`, before its `COMMIT`. `index_corpus` takes the path as a new argument and passes it on; the CLI passes `Some(canonical path)` for a manifest and `None` for a work tree, and stops calling `set_manifest_path` / `clear_manifest_path` after the run.

**Tech stack:** Rust, `rusqlite`, `std::os::unix::fs::OpenOptionsExt`, `libc` (already in `Cargo.lock` through other crates; becomes a direct dependency of `codecite-index`).

---

### Task 1: open the manifest without blocking

**Files:** `crates/codecite-index/Cargo.toml`, `Cargo.toml` (workspace dependency), `Cargo.lock`, `crates/codecite-index/src/index.rs`.

1. Test first, in `index.rs` tests: `manifest_pins_never_waits_on_a_fifo`. Make a FIFO with `mkfifo` (no writer), call `manifest_pins` on it on a spawned thread, and `recv_timeout(Duration::from_secs(5))` on a channel: it must answer `None` in time. With today's code the pre-check hides the open, so also add a helper-level test: call the new `open_regular(path)` directly on the FIFO, which today's blocking `File::open` would hang on. Run it and watch it hang/fail (time out) before the fix.
2. Add `libc` as a workspace dependency (the version already locked) and to `codecite-index` under `[target.'cfg(unix)'.dependencies]`.
3. Split out `fn open_regular(path: &Path) -> Option<File>`: `OpenOptions::new().read(true)`, plus `.custom_flags(libc::O_NONBLOCK)` under `#[cfg(unix)]`, then `file.metadata()?.is_file()` on the handle, else `None`. `manifest_pins` keeps the absolute-path check and reads through `open_regular`. `open_regular` keeps the `std::fs::metadata(path).is_file()` pre-check before the open, then calls `open_checked` (the open and the handle check; review round 2): opening acts on what a path names (it releases a writer waiting on a FIFO, can make a tty the controlling terminal, rewinds a tape), so a path that names no regular file is never opened. The open also takes `O_NOCTTY`. Test: `manifest_pins_never_opens_a_fifo` holds a writer blocked on a FIFO and checks `manifest_pins` doesn't release it.
   - **Learn:** `OpenOptionsExt` is an extension trait: importing `std::os::unix::fs::OpenOptionsExt` adds `custom_flags` to `OpenOptions`, and `#[cfg(unix)]` compiles that line only on Unix. `File::metadata` is `fstat` on the open descriptor, so it describes the file actually opened, not whatever the path names a moment later (the TOCTOU fix, CWE-367).
   - `O_NONBLOCK` makes `open(2)` of a FIFO return at once; on a regular file it changes nothing for reads.
4. Update the doc comment on `manifest_pins` (open first, check the handle).
5. CLI test in `crates/codecite/tests/index.rs`: index a corpus from a manifest, replace the manifest with a FIFO, run `codecite corpora --json` with a timeout; it returns promptly and leaves `pins_stale` out.
6. `cargo test -p codecite-index manifest_pins` and the CLI test pass; commit `fix(index): open the manifest without blocking before checking it (#266)`.

### Task 2: write `meta.manifest_path` in the run's transaction

**Files:** `crates/codecite-core/src/store/run.rs`, `crates/codecite-core/src/store/corpora.rs` (doc comments), `crates/codecite-index/src/index.rs`, `crates/codecite-index/src/repo.rs`, `crates/codecite/src/main.rs`.

1. Tests first, in `run.rs`:
   - `publish_writes_the_manifest_path_with_the_run`: a run with `manifest_path: Some("/m/app.toml")` published → `store.manifest_path()` is that path; a later run with `None` published → `None`.
   - `a_failed_publish_keeps_the_old_manifest_path`: publish once with `/m/old.toml`; start a second run with `/m/new.toml`, `begin_publish`, create a `TEMP TRIGGER` that `RAISE(ABORT)`s on the `index_run` status update so `publish_run` fails after writing the path, then `fail_run`: `manifest_path()` is still `/m/old.toml`, and the run is `failed`.
   Run them: they fail to compile (no field yet).
2. Add `pub manifest_path: Option<&'a Path>` to `IndexRun`, documented as the manifest file the run read (`None` for a run that read none, such as a work tree's). In `publish_run`, after `manifest_hash`, upsert `meta.manifest_path` when it is `Some` and UTF-8, else delete the row, the same rule as `set_manifest_path`. `publish_run` needs the path, so `start_run`'s `IndexRun` is passed to it too, or the path alone: pass `manifest_path: Option<&Path>` as a `publish_run` argument and keep `IndexRun` unchanged if that reads more simply. Pick one in implementation; either way the write sits before `COMMIT`.
   - **Learn:** `Option<&Path>` borrows; `Option::and_then(Path::to_str)` turns a non-UTF-8 path into `None` without a `match`.
3. `index_corpus` gains `manifest_path: Option<&Path>` and passes it through. Update every caller: `main.rs` (`IndexFrom::Manifest(p)` → `Some(p)`, `WorkTree` → `None`), the `index_until_settled` test in `main.rs`, `repo.rs` and `index.rs` tests (`None`). Delete the `set_manifest_path` / `clear_manifest_path` calls after the run in `run_index`.
4. `set_manifest_path` stays (the MCP tests seed a fixture with it); `clear_manifest_path` loses its last caller: delete it and its test, or keep it only if something still calls it.
5. `cargo test -p codecite-core run` and `-p codecite` pass; commit `fix(store): write the manifest path in the run's transaction (#266)`.

### Task 3: fix the doc

**Files:** `docs/design.md`.

1. Indexing step 5: replace "versions 5 and 8 refill full-text rows by splitting each chunk's text again" with "version 8 refills `chunk_fts` through `fts_row`".
2. Freshness bullet (around line 475): say the run writes `meta.manifest_path` in its one transaction with the rest of the run, and that `corpora` opens the manifest without blocking and checks the opened file.
3. Commit `docs(design): fix the migration note and describe the manifest path's write (#266)`.

### Task 4: gates

`cargo fmt --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && cargo deny check`. No indexing, search or ranking output changes, so the history benchmark does not apply.
