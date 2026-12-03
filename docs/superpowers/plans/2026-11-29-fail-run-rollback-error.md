# Keep the ROLLBACK error when reopening also fails (#265) — plan

**Goal:** when `Store::fail_run_with` can't roll back the run's transaction
and then can't reopen the corpus either, the error it returns carries the
rollback error, with the reopen error as context. Today
`rollback(&self.conn).or_else(|e| { self.reopen()?; Err(e.into()) })` returns
the reopen error early through `?` and drops `e`, which contradicts the doc
comment ("the first error of the two steps is returned").

**Settled by the issue:** the rollback error is the error; the reopen error
is context. No design question is open.

## Shape

- A new `Error` variant in `crates/codecite-core/src/error.rs`:

  ```rust
  /// Rolling back a failed index run's transaction failed, and reopening
  /// the corpus to drop the transaction failed too.
  #[error("could not roll back the index run, and reopening the corpus failed too: {}", chain(reopen))]
  RollbackFailed {
      /// Why `ROLLBACK` failed: the error's source.
      source: rusqlite::Error,
      /// Why reopening the corpus failed.
      reopen: Box<Error>,
  },
  ```

  `kind()` gains `Error::RollbackFailed { .. } => "rollback_failed"`.
  `source` is the rollback error, so the CLI's `Caused by:` list (which
  walks `Error::source`) shows it; the reopen error, with its own causes
  joined by `: `, sits in the message, since `Error::Sqlite` displays only
  "SQLite error" and its detail lives in its source.
  - Learn: thiserror treats a field named `source` as the error's
    `std::error::Error::source()`, so callers that walk the chain reach it
    without a `#[source]` attribute.
  - Learn: `Box<Error>` is needed because an enum can't hold itself by
    value: its size would be infinite.
- `fail_run_with` matches instead of using `?` inside the closure:

  ```rust
  rollback(&self.conn).or_else(|source| match self.reopen() {
      Ok(()) => Err(source.into()),
      Err(reopen) => Err(Error::RollbackFailed { source, reopen: Box::new(reopen) }),
  })
  ```

  - Learn: `?` inside a closure returns from the closure, not the outer
    function, which is how the early return here dropped `e`.
- The doc comment on `fail_run` says what comes back when both fail.

## Tasks

### Task 1: test both failures, then fix

Files: `crates/codecite-core/src/store/run.rs`,
`crates/codecite-core/src/error.rs`.

1. Write the failing test `a_failed_reopen_keeps_the_rollback_error` in
   `run.rs`'s tests, next to `a_failed_rollback_closes_the_connection`:
   open for index in a temp dir, start a run, `begin_publish`, upsert a
   source, then point `store.path` at a file in a directory that doesn't
   exist (so `Store::open_read_write` fails), and call `fail_run_with` with
   a rollback that returns `rusqlite::Error::SqliteFailure(ffi::Error::new(
   SQLITE_IOERR), Some("rollback refused".into()))`.
   Assert: the error is `Error::RollbackFailed`; `err.source()` displays
   the rollback error (contains "rollback refused"); `err.to_string()`
   names the reopen failure (contains "reopening the corpus" and SQLite's
   "unable to open" text); `kind()` is `rollback_failed`. Run it and see
   it fail to compile (no variant), then on the old code it would return
   `Error::Sqlite` from the reopen.
2. Add the variant, its `kind`, and a `chain` helper in `error.rs` that
   joins an error's `Display` and its sources' with `": "`, escaping
   control characters as the other messages do (the path in the reopen
   error may come from a manifest).
3. Change `fail_run_with` as above, and update the doc comment on
   `fail_run`.
4. Run `cargo test -p codecite-core --locked run::` and the full gates
   (`cargo fmt --check`, `cargo clippy --workspace --all-targets --locked
   -- -D warnings`, `cargo test --workspace --locked`, `cargo deny check`).
5. Commit: `fix(store): keep the ROLLBACK error when reopening also fails (#265)`.

No change to indexing, search, ranking or the CLI's output on a normal
run, so the history benchmark doesn't apply. `docs/design.md` describes
the reopen path only in prose that stays true; check it for a sentence
saying the first error is returned and update it in the same commit if so.
