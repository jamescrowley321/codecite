# Search says when the limit cut its list

Issue: #511.

## Decision

`search` says that the limit cut the list and claims nothing about a total.

- `grep`'s total is the number of lines that match, which means something.
  A ranked list has no such number: BM25 matches a chunk holding any word
  of the query, so a count is mostly the commonest word's chunks, and on a
  corpus with embeddings every chunk is a candidate.
- A reader of a cut search wants to know whether the list goes on below
  the cut. One bit answers that.

## What changes

1. `SearchResults` gains `more: bool`: at least one more result ranks below
   the last one returned, so a larger limit would return more.
2. `Store::search_results(query, model)` returns the `SearchResults`.
   `search`, `search_with_model` and their internal forms keep returning the
   list alone, so their callers don't change.
3. The human header ends `· more left out; --limit prints up to <max_results>`,
   or `· more left out; one call prints at most <max_results>` when the list
   is already as long as the corpus's cap. Every existing part stays.
4. `codecite search --json` and the MCP `search` tool carry `more`.

## How `more` is found

The list must be the one `main` returns, and the signal must not cost a
second pass.

- **BM25.** Each phase 1 statement is asked for `limit + 1` rows and the
  extra row is dropped. The statements order by score, then citation, so
  the first `limit` rows are the rows a `LIMIT limit` returns. The pre-cut
  keeps its size and its proof, which reads the row at `limit` as before.
  One case moves: candidates that hold exactly `limit` rows while matches
  were left out can't say whether one of those passes the filters, so the
  full statement runs, as it already does for fewer rows.
- **Fused.** The fusion already holds every chunk of both lists before it
  is cut: `more` is set when it holds more than `limit`, or when either list
  was itself cut. A cut list is at least as long as the limit, and the chunk
  it left out is in neither list, so a larger limit brings it in.
- **Dense.** The scan visits every candidate vector and counts them; `more`
  is set when the shortlist is longer than the limit or the scan saw more
  than the shortlist holds.

## Tests

- Core: at every limit around the result count, on BM25, fused and dense
  corpora, with filters, `more` equals "one more than the limit returns a
  longer list", and the list is a prefix of the longer one. The pre-cut
  tests check `more` against the full statement's on random corpora. A
  260-chunk embedded corpus checks limits on both sides of the fusion
  lists' lengths (50 and 200).
- CLI: the header's two endings, the unchanged header of an uncut list, the
  JSON field, a filter, and the corpus's cap.
- MCP: `more` in the result and the output schema; the description says
  what it means.

## Left from #512

"32 MiB" stands beside `GREP_COUNT_BYTES` in the MCP `grep` description and
in `GrepResults::total_is_lower_bound`'s doc comment. A tool description is
a literal that can't read a constant, so a test in `codecite-mcp` checks
both against the constant's value. The docs that state it are named in the
constant's doc comment.

## Docs

`docs/design.md` (the decision and its reason), `docs/reference/queries.md`,
`docs/reference/agents.md`, `docs/usage.md`, the CLI's help, and the docs
examples that a limit of 3 cuts.
