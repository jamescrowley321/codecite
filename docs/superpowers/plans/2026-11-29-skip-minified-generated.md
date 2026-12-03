# Skip minified, generated and vendored files (#250) — plan

**Goal:** one vendored bundle can no longer swell a corpus. On `fhir.db`,
`crates/ui/assets/vendor/codemirror.bundle.js` (436 KiB on 46 lines) became
1,931 nested function chunks holding 818 MiB of chunk text, about 80% of the
corpus. After this change the walk and the index skip minified files,
`.gitattributes` generated and vendored files and lockfiles with a reported
reason, and no code file's chunks hold more than 4 × its size.

**Settled by `docs/design.md`:** the Per-repo CLI milestone lists "skipping
minified, generated and vendored files (#250)", which answers the issue's open
question (skip by default, not flat windows at low weight). The override the
issue names, `include_generated = true`, keeps them.

## Shape

- **New skip reasons** on `SkipReason` (`walk.rs`): `Generated`
  (`linguist-generated` set), `Vendored` (`linguist-vendored` set), `Lockfile`
  (a known lockfile name) and `Minified` (found by indexing, which reads the
  whole file, as `NonUtf8Content` is). Labels `generated`, `vendored`,
  `lockfile`, `minified`. The summary's `skipped:` line already prints every
  reason with its count.
- **`.gitattributes`.** After the per-path checks, the walk runs
  `git check-attr -z linguist-generated linguist-vendored -- <paths>` over the
  kept files in batches of 500 (as `hash_files` does). Output records are
  `<path> NUL <attribute> NUL <info> NUL`; `set` or `true` marks the path,
  `unset` or `false` exempts it from the default rules (lockfile and
  minified), `unspecified` leaves it to them. Generated wins over vendored when
  both are set. A git source's checkout is walked the same way, so its
  `.gitattributes` at the pinned commit applies.
- **Lockfiles** by file name, matched exactly: `Cargo.lock`, `uv.lock`,
  `poetry.lock`, `Pipfile.lock`, `pdm.lock`, `package-lock.json`,
  `npm-shrinkwrap.json`, `yarn.lock`, `pnpm-lock.yaml`, `bun.lock`,
  `deno.lock`, `composer.lock`, `Gemfile.lock`, `go.sum`, `flake.lock`,
  `Podfile.lock`, `pubspec.lock`, `mix.lock`, `packages.lock.json`,
  `gradle.lockfile`, `Package.resolved`. The history miner's `LOCKFILES`
  (`evals/src/codecite_evals/history.py`) is a subset, so no history answer
  file is skipped.
- **Minified.** A file is minified when any line is over 4 KiB, or it is over
  1 KiB and its mean line length is over 300 bytes, unless that text reads
  as prose (one byte in ten a space; minified JavaScript, CSS and HTML run at
  1 to 9 per cent). Prose formats (`md`, `markdown`, `rst`, `txt`, `adoc`,
  `tex`, `org`, `mdx`) are exempt outright: an unwrapped paragraph is not
  minified code and splits into sections or windows with no nesting. Checked in `index_tree` right after the read, before the content
  hash short-circuit, so a stored file that becomes minified is removed like
  any newly skipped file. A file `.gitattributes` exempts is never checked.
- **`include_generated`.** A boolean on `GitSource`, `LocalSource` and
  `RepoConfig` (`.codecite.toml`), default `false`. `true` turns off all four
  rules. It reaches the walk through `LocalSource` (`walk_git` copies it into
  its checkout source) and the minified check through a new
  `LocalFile::exempt: bool`.
- **Chunk-byte cap.** In `CodeChunker::chunk` (`chunk/code.rs`), a budget of
  4 × the file's bytes is spent by each chunk's text in definition order
  (parents first). A nested definition whose chunk would overrun it stays
  inside its parent, and so does everything nested in it; a top-level
  definition is always kept, since top-level chunks don't overlap and so sum
  to about the file's size. The chunker reports whether it dropped any, and
  the summary gains `flattened: <n> files past the chunk-byte cap` (only when
  non-zero). `CHUNKER_VERSION` goes 8 → 9 so stored files are chunked again
  under the cap.
- **Freshness.** A `.gitattributes` or `.codecite.toml` edit already reads as
  stale (#338, #339), so no change there.

## Tasks

### Task 1: skip reasons, lockfiles and `include_generated` in the walk

Files: `crates/codecite-index/src/walk.rs`, `manifest.rs`, `repo.rs`,
`index.rs` (`walk_git`, `RepoCorpus` building its `LocalSource`), every
`LocalSource`/`GitSource` literal (tests included; grep `scip_sha256: None`).

1. Test first in `walk.rs`: a repo with `Cargo.lock`, `web/yarn.lock` and
   `src/lib.rs` → the lockfiles are skipped as `Lockfile`, `src/lib.rs` kept;
   with `include_generated: true` all three are kept.
2. Add the four `SkipReason` variants and labels, the `LOCKFILES` array and an
   `is_lockfile(name)` check after the deny-list check in `check`.
3. Add `include_generated: bool` (`#[serde(default)]`) to `GitSource`,
   `LocalSource` and `RepoConfig`; thread it through. A manifest test parses
   it; `deny_unknown_fields` keeps rejecting misspellings.

Learn: `#[serde(default)]` on a `bool` field fills `false` when the key is
absent, which keeps every existing manifest valid; `#[non_exhaustive]` on
`SkipReason` means adding variants breaks no caller outside the crate.

### Task 2: `.gitattributes` generated and vendored

Files: `walk.rs`, `walk/git.rs`.

1. Test first: `.gitattributes` with `dist/** linguist-generated`,
   `third_party/** linguist-vendored` and `Cargo.lock -linguist-generated` →
   `dist/app.js` is `Generated`, `third_party/x.c` is `Vendored`, `Cargo.lock`
   is kept and `exempt`; `include_generated: true` keeps all.
2. `git::attributes(root, paths) -> HashMap<String, Linguist>` parsing the
   `-z` triples, batched; a unit test on a hand-written byte string covers the
   parser (a path holding a space or newline).
3. In `walk_local`, after the per-path loop and before `mark_dirty`, move
   marked files to `skipped` and set `exempt` on the rest; then re-sort
   `skipped` so listed paths stay in path order.

Learn: `Vec::retain_mut` keeps the kept files in place while moving others
out, without a second allocation per file.

### Task 3: the minified check at index time

Files: `walk.rs` (pure `is_minified(path, bytes) -> bool`), `index.rs`.

1. Tests first: unit tests for `is_minified` (one 5 KiB line; 46 lines of
   9 KiB; 2 KiB on 4 lines; a 600-byte one-liner is not; an `.md` with long
   lines is not; an HTML page with an unwrapped paragraph and JSON holding
   sentences are not, while minified HTML and dense JSON are). An `index.rs` test: `assets/app.min.js` of one 5 KiB line is
   skipped as `Minified` and counted in the summary; a stored file rewritten
   minified is removed on reindex; with `exempt` (via `include_generated`) it
   is indexed.
2. Implement with `bytes.split(|&b| b == b'\n')` (`memchr`-fast enough at
   1 MiB max) before the hash check in `index_tree`.

Learn: slice `split` on a byte predicate iterates lines without decoding
UTF-8 or allocating.

### Task 4: the chunk-byte cap

Files: `chunk/code.rs`, `chunk.rs`, `index.rs`, any other `Chunker::chunk`
caller (grep).

1. Test first in `chunk.rs`: a JavaScript file of one long line holding 200
   nested functions gives chunks whose text sums to at most 4 × its size plus
   one top-level chunk, and reports flattened; the existing fixtures report
   not flattened and keep their outlines.
2. In `CodeChunker::chunk`, a `budget` of `4 * text.len()` and a `dropped`
   flag per definition; a nested definition whose span overruns the budget, or
   whose parent was dropped, pushes `None` to `full` and no chunk. A child's
   parent index must then point at the nearest kept ancestor for its
   descriptor: simplest is dropping the whole subtree, which the "stays
   inside its parent" rule gives.
3. `Chunker::chunk` returns `Chunks<'a> { chunks, flattened }` (or a
   `(Vec, bool)`); `IndexSummary::flattened` counts files; Display prints the
   line. Bump `CHUNKER_VERSION` to 9.

Learn: returning a small struct instead of a tuple names each part at the
call site, and a struct can grow a field without breaking destructuring
callers that use `..`.

### Task 5: end to end through the CLI

Files: `crates/codecite/tests/` (the index command tests).

1. A work tree with a lockfile, a `.gitattributes`-generated file and a
   minified bundle: `codecite index` prints `skipped:` with `1 generated`,
   `1 lockfile`, `1 minified`; `search` finds none of them; adding
   `include_generated = true` to `.codecite.toml` and reindexing finds them.
2. Adversarial: a `.gitattributes` line with odd spacing and a path with a
   space still parses.

### Task 6: docs

`docs/design.md`: the Walk step (and the mermaid node) lists the new skips;
the Chunk step states the 4× cap and that past it nested definitions stay in
their parent; a Decisions row for skipping by default. `docs/usage.md`:
`include_generated` in the manifest key table and the `.codecite.toml`
example, the summary's new reasons and `flattened` line. README if it lists
what is skipped.

### Task 7: measure

1. Build release, run `evals/history/run.sh` (exports `RG`), commit
   `evals/history/results/`, compare each repository's pooled `all` row with
   `origin/test/hook-never-blocks`'s `scorecard.md`. Any loss parks the issue.
2. `fhir.db` size before and after: copy the current file's size (3.1 GB on
   2026-11-15), index `corpora/fhir.toml` with the new binary into a scratch
   data dir (detached, `systemd-run --user --setenv=PATH="$PATH"`), record
   size, chunk count and chunk text bytes for the PR. If the git sources
   can't be fetched offline, report what was measured.
3. The retrieval benchmark runs in CI on the PR. The loop does not add the
   `eval` label; the PR says the change needs one and the owner runs it.
