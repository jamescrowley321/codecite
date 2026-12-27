# One freshness warning: HEAD moved (#544)

**Goal:** a query compares a local checkout's HEAD with the commit it was
indexed at. If it moved, the query answers and says once to run
`codecite index`. Nothing else about an index's freshness reaches a query.

**Decisions**

- The indexed commit is already stored as `source.revision`, the commit every
  citation names, so a query compares HEAD with that. The separate quick record
  in `meta`, with its checksum and digest of git's index file, is deleted. No
  schema change: an older corpus holds everything a query needs.
- A checkout whose HEAD can't be read says nothing: nothing shows it moved, and
  indexing again could not clear a warning. `codecite index --if-stale` still
  counts it as stale, so the run reports the error.
- `codecite index --if-stale` keeps the per-file snapshot. It also indexed a
  corpus holding a git, document or guidance source once the index passed
  `max_age_days`; that stays with a fixed 30 days, the old default. Staging
  content that is already indexed no longer triggers it.
- `max_age_days` and `freshness_check` stay parseable in a manifest, and
  `freshness_check` in `.codecite.toml`. `codecite index` prints one line per
  field saying it does nothing. No other compatibility is kept.

**Steps**

1. Write the command-line tests of the new rule and see them fail.
2. `codecite-core`: replace the quick check, the age refusal and the
   `freshness_check` record with `Store::stale_reason`; reduce the full check to
   `Store::needs_index`; drop `allow_stale` from every query.
3. `codecite-index`: ignore the two fields, naming those that were set.
4. CLI, hooks and MCP server: drop the options and the refusal handling.
5. Callers in `experiments/`, `scripts/` and the benchmark crate.
6. Docs: `docs/design.md`, the guides, the references and the plugin's skill.
7. Run the gates, the docs examples and the search-speed comparison.
