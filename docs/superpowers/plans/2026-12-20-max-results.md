# Plan: the most results per call as a manifest field (#481)

**Goal.** Replace the fixed `MAX_SEARCH_LIMIT = 50` with a per-corpus manifest
field, `max_results`, default 50, so a corpus owner can raise or lower the
most results one call returns without a flag or an environment variable.

## Decisions

- **Field.** `max_results` in a manifest and in `.codecite.toml`, an integer
  from 1 to 500. Left out, 50. Outside that range, the manifest is refused
  with an error naming the field and the range. 500 is the ceiling: at the
  4 KiB snippet cap, 500 results are at most 2 MiB of snippets, which keeps
  one call's output bounded; the pre-cut's candidate count (20 per result)
  stays at 10,000 rows.
- **Where queries read it.** Queries never read the manifest. Like
  `max_age_days` and `retrieval`, the index run records `max_results` in the
  corpus's `meta` table, and `Store::max_results` reads it back. A corpus
  with no record, or one this build can't read, has 50. A change to the
  field takes effect at the next index run, as a `retrieval` change does
  (the manifest's hash changes, so `--if-stale` runs).
- **Where it is enforced.** In `codecite-core`, so the CLI and the MCP
  server refuse alike. `search` and `grep` refuse a `limit` above the
  corpus's cap with a new error, `limit_too_large`, naming the limit, the
  corpus and its cap. `def`, `references`, `callers`, `callees`, `context`'s
  rules and `diff`'s changes cut at the cap, with `total` still counting
  all. The candidates an ambiguous symbol's error lists keep a fixed bound
  of 50, since the caller picks one of them, and the searches codecite
  runs on its own (a topic's section, the hook's lookups) are not held to
  the cap. A limit left out is 5, or the cap when that is less.
- **The CLI's `--limit`.** Clap's range becomes 1 to 500, the ceiling, since
  the corpus isn't known while arguments parse; the corpus's cap is checked
  when the store is open.
- **The MCP server.** One server serves several corpora and builds its tool
  schemas once, so no single per-corpus number is true in the schema. The
  `limit` schema's `maximum` is the ceiling, 500, which every corpus's cap
  is at most, so a schema-checking client never refuses a call the corpus
  would take. The descriptions say "at most the corpus's `max_results`
  (default 50)" and the call is refused against the corpus's own cap with
  the `limit_too_large` tool error. `corpora` reports each corpus's
  `max_results`, so an agent can read the cap before it asks.
- **The spec diff's cap.** It was `MAX_SEARCH_LIMIT` too: at most that many
  changes per list, within a 64 KiB budget of text. It follows the corpus's
  cap: a diff's changes are the results of one call, the 64 KiB budget
  still bounds the output whatever the cap, and two knobs for "how many
  results" would be one too many.
- **Unchanged.** The snippet caps (40 lines, 4 KiB), `read`'s (500 lines,
  64 KiB), `context`'s 64 KiB, the default `limit` (5) and the CodeGraph
  reader's own cap in `crates/codecite/src/codegraph.rs`, which bounds
  another tool's output and is not a corpus setting.

## Steps (test-first)

1. `codecite-index`: tests that a manifest and a `.codecite.toml` without
   `max_results` give 50, that 1, 500 and a raised and lowered value parse,
   and that 0 and 501 are refused naming the field. Then the field.
2. `codecite-core`: tests that `Store::max_results` is 50 with no record and
   for an out-of-range record, and round-trips a set value; that `search`
   and `grep` refuse a limit above a lowered cap and accept one up to a
   raised cap; that `definition`, `references`, `callers` and `callees` cut
   at a lowered and a raised cap with the full `total`. Then the meta
   record, `limit_too_large`, and the cap in place of the constant.
3. `codecite-index`: the index run records the manifest's `max_results`.
4. `codecite-spec`: `diff` cuts at the corpus's cap.
5. CLI and MCP: `--limit` and `limit` take 1 to 500; tests that a limit
   above a corpus's cap is refused naming it, the schema's maximum is 500,
   and the descriptions state no fixed cap. `corpora` reports the cap.
6. Docs: `docs/reference/manifest.md`, `queries.md`, `agents.md`,
   `house-rules.md`, `indexing.md`, `docs/design.md` (Output is bounded, the
   diff paragraph, the `meta` table), `docs/how-it-works.md`,
   `docs/usage.md` and `docs/specs.md`.
7. `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked --
   -D warnings`, `cargo test --workspace --locked`.
