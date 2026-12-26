# read and def say what they left out and how to get it (#526)

## Goal

A cut `read` says how much it printed and how to print the rest. `def` says
how to print a body. Neither change costs more than one short line, and an
uncut read is byte for byte what it was.

## Decisions

- **`def` stays location-only.** `docs/design.md` (Output is bounded) has
  `def` stop at the corpus's `max_results` and send the agent to `read` for
  text. A body under a cap would make one call's size depend on the
  definition, and an ambiguous name would still print none. So the human form
  gains one last line with the `codecite read <corpus> '<citation>'` call for
  the first definition, and says the other citations read the same way when
  there are several. The call carries `--allow-stale` when `def` ran with
  it, and is left out when escaping changed the citation. The JSON is unchanged: it already has each `citation`
  and a `snippet`.
- **`next` continues from the last whole line printed**, not from line 501:
  a reader who follows it skips nothing whatever `--max-lines` was.
- **`next` appears only when `--max-lines` can't finish the job**: more than
  `MAX_READ_LINES` lines cited, or the byte cap cut the text. No citation
  reads further into a line, so when the cap cuts the first line `next`
  starts at the line after it, and a lone line over the cap has none.
- **A spec section has counts and no `next`**: it is cited whole, never by
  line.
- **New JSON fields are absent on an uncut read**, so its JSON is unchanged
  too.

## Steps

1. Core (`crates/codecite-core/src/store/read.rs`): `cap` returns how the
   text was cut; `ReadResult` gains `lines`, `total_lines`,
   `max_lines_ceiling` and `next`; `Display` writes them into the
   `… (truncated…)` line from the constants. Tests: a range past the hard
   cap, at the cap, a later start, a one-line remainder, within the cap, the
   byte cap, an uncut read's text and JSON keys.
2. Spec (`crates/codecite-spec/src/read.rs`): a cut section carries the
   counts and no `next`.
3. CLI (`crates/codecite/src/main.rs`): `def`'s last line, shell-quoted;
   `read` and `def` help. Tests in `tests/read.rs` and `tests/def.rs` run the
   hinted call.
4. MCP (`crates/codecite-mcp/src/server.rs`): the `read` tool's description
   and a test of the fields.
5. Docs: `docs/usage.md` (its agent snippet stays as it is: no line in it
   becomes false, and the evals hold its size against another arm's note),
   `docs/reference/queries.md`,
   `docs/reference/agents.md`, `docs/design.md`, the plugin skill, and the
   example outputs under `scripts/docs-examples/output/`.
