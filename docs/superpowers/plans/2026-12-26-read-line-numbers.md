# Plan: number the lines `read` prints, and read a citation with no commit (#534)

## Goal

Two things sent readers from `codecite read` back to `cat -n`:

1. A code range prints with no line numbers, so citing one line inside it
   means counting.
2. `<source>:path#L1-L330`, with no `@<commit>`, is refused as not a
   citation, though the reader wants the indexed version.

## Decisions

- **Form.** `41: text`: the number right-aligned to the width of the last
  number printed, `: `, the line. An empty line is `41:`, so no line ends in
  a space. It is `grep`'s `<citation>: <line>` with the citation shortened to
  its line number. A tab (`cat -n`) loses the column when the text itself
  has tabs; no space (`rg -n`) runs the number into code that starts with a
  digit.
- **What is numbered.** Whatever is cited by line: lines of a file, lines of
  a fetched document, and a heading read by its anchor, which answers with
  lines. A spec section or step is cited whole and prints as it did.
- **Where the numbers live.** In `ReadResult`'s `Display` only. `text` stays
  the exact text; a new `start_line` field gives the first line's number.
- **Caps.** `max_lines` and the 64 KiB cap count the text, so the human form
  and the JSON are cut at the same place and the truncation line's counts
  and `next` hold for both. The prefixes add at most 500 short strings.
- **MCP.** Not numbered. The tool's result is the CLI's JSON byte for byte
  (`docs/design.md`, Architecture), and `text` is specified as an exact
  prefix of the cited lines. It gains `start_line`.
- **No commit.** `Store::read` tries the form after the canonical and anchor
  forms fail: the fragment after the last `#` must name lines, and the text
  must start with the name of a repository source of the corpus and `:`.
  The longest such name wins. `repository_file` takes an optional commit and
  with none picks the source's current version. The result goes through
  `read_lines`, so the header and every error carry the full commit.
  Anything else falls through to what it got before: `NotACitation` from
  core, then the written spec forms in `codecite-spec`.
- **Whole files.** `<source>@<commit>:path` with no lines is not a citation
  today, so `<source>:path` is not one either.

## Steps

1. Core tests in `store/read.rs`: numbers and alignment, the empty line, the
   instruction defusing, a cut read's numbers against its counts and `next`,
   the byte cap, spec reads unchanged, the form with no commit and what it
   must not claim, names and paths with `:` and `@`.
2. `ReadResult::start_line`, `write_numbered`, `Store::read_unpinned`,
   `repository_file` with an optional commit.
3. CLI tests in `crates/codecite/tests/read.rs`; help text; the MCP tool's
   description and parameter doc; the `NotACitation` message.
4. Docs: `docs/design.md`, `docs/usage.md`, `docs/reference/queries.md`,
   `docs/reference/agents.md`, the plugin skill. Regenerate the docs
   examples.
5. `cargo fmt --check`, clippy, the workspace tests, `evals` pytest.
