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
  query that names an identifier of its answers. Ignoring case, `_` and `-`, a
  query leaks when (i) one of its words (four letters or more) equals a whole
  definition name, a name after `def`, `fn`, `func`, `function`, `class`,
  `struct`, `enum`, `trait`, `interface`, `type`, `impl`, `const`, `let`, `var`,
  `resource`, `module`, `macro` or `package` (also inside Go `type (`, `const (`
  and `var (` groups) on a line that is not a comment, (ii) consecutive words
  join into a compound identifier (one with `_` or a case change, comments
  included) or a definition name, so "refresh token" leaks if `refresh_token` or
  `RefreshToken` is there, and "api key" or "SHA-256" leak the same way, whatever
  the length of the parts (the joined form must be four characters or more), or
  (iii) the query names a labelled file's stem, as one word of any length
  (`sso` for `sso.go`) or as joined words. A lone word that is only a part of a
  compound, a directory name, prose in a comment and the common function words
  (`what`, `does`, `into`, ...) are free. A missing answer file or clone also
  fails the check.
