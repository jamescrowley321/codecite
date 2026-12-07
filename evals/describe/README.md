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
  `_`, `-`, `.` and `/`) found in the identifiers or paths of its answers. A
  query that leaks must be reworded to paraphrase. The read covers whole
  files, comments too, so common function words (`what`, `does`, `into`,
  `each`, ...) are exempt; every content word is checked. A missing answer
  file or clone also fails the check.
