# grep routes to rg on an unchanged local checkout (#462)

## The question

codecite is meant to be the one search tool, running whatever answers a query
best underneath. `codecite grep` scans the index's stored text one document at
a time, in index order, stopping at the limit. That is fast when an early
document matches, and slow when nothing does: a miss on Kubernetes takes 328 ms
warm, `rg` 37 ms. #458 linked ripgrep's crates with parallel workers (about
1,300 lines) and made every early-match grep slower, because it listed every
document and decoded every file's freshness record before scanning. How should
codecite use rg instead?

## Decision: rg as a prefilter, codecite's scan as the answer

For a local source whose checkout is unchanged since the index run, codecite
runs `rg --files-with-matches` on the checkout, in parallel, and scans the
stored text of only the files it lists, in index order, with today's matcher,
stopping at the limit. Everything else is scanned as today.

- **Identical output by construction.** The matches, their order, citations,
  truncation and spec handling come from the same code as today. rg only
  decides which documents to skip. That holds as long as rg lists every file
  whose stored text has a matching line: rg's file set must be a superset.
- **Why the stored text, not rg's lines.** The stored text is what `read`
  cites, so a match and its citation can't disagree, and the cases #458 had
  to special-case (CRLF and `$`, `\A`/`\z`, non-UTF-8 lines, racy files)
  never reach the answer. On an unchanged checkout the files are the stored
  text, so the scan reads a handful of documents.
- **Why the checkout must be unchanged.** A file edited since indexing could
  have lost a line its stored text still matches, and rg would skip it. The
  check that already runs beside every query (`Store::staleness_alongside`,
  every file statted, racy files hashed) says whether each local source
  changed. rg runs while that check runs, and its list is used only for
  sources the check calls unchanged. A changed source is scanned whole from
  stored text, as today.

## Keeping rg's file set a superset

rg is run with:

- `--files-with-matches --no-messages --null`, and `--no-config` so a user's
  `RIPGREPRC` can't change it.
- `--no-ignore --hidden`: the index's scope, not rg's, decides which files
  count; matches in files the index doesn't hold are dropped by path.
- `--text`: never skip a file as binary; the index decides.
- `--no-follow` by default and no `--max-filesize`.
- `-F` or the pattern, `-i` when asked, and `--crlf` so `$` matches before a
  `\r\n` as the stored-text scan's line split does.
- One pattern, passed after `-e`, so a pattern starting with `-` is a pattern.

A pattern rg can't take the same way falls back to the stored scan: one that
rg rejects (a non-zero exit other than 1, "no match"), and the line-boundary
constructs `\A`, `\z` and `(?-m)`, which a whole-file searcher reads
differently. The fallback is per call and silent except in `--json`.

The check is tested two ways: the existing grep tests run with and without rg
and must agree, and a property test generates patterns and texts (the shapes
#458's exhaustive test used: anchors, case folding, `\r`, a BOM, Unicode) and
checks that every file the stored scan matches is in rg's list.

## Which rg

`rg` from `PATH`, or the manifest's top-level `grep_rg` field: a path, or
`false` to never use it. A missing or failing rg falls back to the stored scan.
No environment variable.

## What changes for callers

Nothing in the output except one field: `--json` and the MCP `grep` tool add
`engine`, `"rg+stored"` or `"stored"`, so a benchmark can tell which path
answered. The CLI's text output is unchanged.

## Not in scope

- Reading lines from the checkout (#458's approach).
- `git grep` for git sources at a pinned revision whose clone is on disk: the
  same routing pattern, a later issue.
- Changed local sources: scanned whole from stored text. A later step could
  prefilter their unchanged files.

## How it is measured

`search-speed compare` with `main` as base: no grep line slower, and misses and
rare terms on Keycloak and Kubernetes within 2× of rg's warm p50.
