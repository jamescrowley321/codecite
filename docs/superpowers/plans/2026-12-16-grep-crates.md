# grep with ripgrep's crates, from the working tree where it is unchanged (#351)

Issue #351. `Store::grep` read one document's text at a time from SQLite, in index order,
on one thread, and ran `Regex::is_match` on each line. The spike on `test/search-speed-spikes`
(`experiments/grep-crates/spike`) showed `grep-searcher` over the working tree, in parallel,
matching `rg` warm. This plan covers the code; the benchmarks (cli-vs-rg classes, cold runs on
every repository, batch size and thread count) follow from a separate benchmark run.

## Decisions

- **Same answers, faster scan.** `grep-searcher` with a `grep-regex` matcher (multi-line,
  `\n` as the line terminator) finds candidate lines a whole text at a time. Each candidate
  line, without its line ending, is confirmed with the same `regex::Regex` as before, so a
  line matches exactly when it matched before: the searcher only skips lines faster. A
  pattern whose line-at-a-time meaning the searcher can't keep (`\A`, `\z`), or that
  `grep-regex` refuses, falls back to the old line-by-line scan, and so does a text holding a
  `\r` when the pattern has `$` (a CRLF line's `\r` sits before the `\n`). `regex`'s CRLF
  mode was tried and dropped: its `.` skips every `\r`, which loses lines with a `\r` inside.
- **Ordered parallel batches.** Workers claim batches of documents in index order and send
  each batch's matches back; the caller takes them in order and stops every worker once the
  ordered prefix reaches the limit. Workers stay at most a few batches ahead of the caller, so
  memory stays bounded. Each worker opens its own read-only connection, and only when it needs
  stored text. A spec's sections are still grepped on the caller's connection, in its turn.
- **Working tree where it is safe.** A local source's file is read from its checkout when the
  index run's freshness record (`source_freshness`) holds its size and mtime, the file was not
  racy (no recorded digest), it is a regular file (opened without following a symlink) whose
  size and mtime still match before and after the read, and its size is the stored text's.
  Anything else, and every git or document source, is read from stored text, so citations and
  `codecite read` keep agreeing. A matched line that isn't UTF-8 sends the whole file back to
  stored text.
- **Threads.** A top-level `grep_threads` in a manifest or `.codecite.toml`, recorded in the
  corpus by the index run like `retrieval`; without it, the machine's available parallelism.
  The index plan (#350) doesn't exist yet: when it lands, its thread count becomes the default
  and `grep_threads` stays the override.
- **Linking library crates.** `docs/design.md` records that codecite links library crates
  such as ripgrep's for search; "read provider outputs, never link their code" covers index
  providers.

## Steps

1. Tests first (`crates/codecite-core/src/store/grep.rs`): a file changed since indexing is
   grepped from stored text; an unchanged one from the tree; a symlink, a racy file and a
   fetched source from stored text; the parallel path (batch of one, several threads) returns
   the same ordered matches as one thread on every existing query; CRLF, `\A`/`\z`, lone `\r`
   and patterns `grep-regex` refuses keep today's answers.
2. Add `grep-searcher`, `grep-regex`, `grep-matcher`, `regex-syntax` and `memchr` to
   `codecite-core`; rewrite `Store::grep` as above.
3. `grep_threads` in the manifest, `.codecite.toml`, the index run and `Store`.
4. Equivalence on the codecite repository itself: the old and new binaries on a handful of
   patterns, compared output for output.
5. Docs: `docs/design.md` (grep paragraph, the linking decision), `docs/reference.md`
   (`grep_threads`).
