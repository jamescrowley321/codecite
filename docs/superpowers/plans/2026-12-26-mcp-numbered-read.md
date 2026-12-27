# Plan: let `read` return numbered text over MCP and `--json` (#539)

## Goal

An agent on MCP that needs `path:line` evidence for one line inside a range
gets bare `text` and `start_line`, and has to count. #537 numbered the CLI's
human form only. This adds a way to ask for the numbered form in the JSON.

## Decisions

- **One optional boolean, `numbered`.** On the MCP `read` tool and as
  `--numbered` on `codecite read`. Off by default, and then the result is
  what it was, byte for byte: the new result field is left out.
- **Same form as the human output.** The text goes through `write_numbered`,
  so it is `41: text`, right-aligned, an empty line `41:`, and a line that
  starts with `instruction:` stays defused. Lines are joined with `\n` and
  the text has no final newline.
- **The result says so.** `numbered: true` sits beside `start_line` when the
  text holds numbers; the field is absent otherwise. With it, `text` is no
  longer an exact prefix of the file.
- **A transform on the result, not a read option.** `ReadResult::number`
  rewrites a result already read and capped, so `max_lines` and the 64 KiB
  cap count the bare text exactly as they do now, and `lines`,
  `total_lines` and `next` are the same either way. `cite`, the hooks and
  `requirements` read through `ReadOptions` and can never get numbered
  text.
- **A spec section or step ignores it.** It has no `start_line`, so
  `number` leaves it alone and `numbered` stays absent.
- **The human form is unchanged.** It is numbered already; `--numbered`
  without `--json` prints what `read` prints today. `Display` of a result
  whose text is numbered prints the text as it is and never numbers twice.
- **MCP is still the CLI's JSON.** `read` with `numbered: true` equals
  `codecite read --json --numbered` for the same arguments.

## Steps

1. Core tests in `crates/codecite-core/src/store/read.rs`: numbered text of
   a range, an empty line, a defused line, a cut read (same counts and
   `next`), the byte budget, a spec section left alone, the default JSON
   keys unchanged, `Display` of a numbered result.
2. `ReadResult::numbered` field and `ReadResult::number`.
3. MCP: `numbered` on `ReadParams`, the schema test, a server test, the tool
   description.
4. CLI: `--numbered`, its parse test, help text, `tests/read.rs`, and two
   rows in `tests/mcp.rs`'s CLI comparison (a code range and a spec
   section).
5. Docs: `docs/design.md`, `docs/reference/queries.md`,
   `docs/reference/agents.md`, `docs/usage.md` where `read`'s JSON is
   described, the plugin skill. The agent snippet is not lengthened.
