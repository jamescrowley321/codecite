# Describe benchmark

Queries that describe a behaviour in plain words without naming it, so a
search has to match meaning, not identifiers. They are scored like the history
benchmark's.

- Format: the history benchmark's `queries.toml` (`[[query]]` with `id`,
  `class = "describe"`, `text`, `answers`), one directory per repo.
- Corpus and pinned commit: each repo's `evals/history/<repo>/manifest.toml`,
  reused as is, not copied. The `corpus` line of a describe `queries.toml` is
  that manifest's `name`. Clones live in `~/.cache/codecite/history/<repo>`.
- Name check: `uv run python -m codecite_evals.describe check ~/.cache/codecite/history`
  reads every answer file at the pinned commit and exits non-zero, listing each
  query whose text uses a word (four letters or more, split on case changes,
  `_`, `-`, `.` and `/`) that names the answers. A word names them when it is
  (a) a word of a path component of a labelled file, (b) a word of a compound
  identifier in the file (one with `_` or a case change, comments included), or
  (c) a name that follows a definition keyword (`def`, `fn`, `func`,
  `function`, `class`, `struct`, `enum`, `trait`, `interface`, `type`, `impl`,
  `const`, `let`, `var`, `resource`, `module`, `macro`, `package`) on a line
  that is not a comment. Plain words in comments or prose, and single-word
  names that are not definitions, are free, as are common function words
  (`what`, `does`, `into`, ...). A query that leaks must be reworded. A
  missing answer file or clone also fails the check.
