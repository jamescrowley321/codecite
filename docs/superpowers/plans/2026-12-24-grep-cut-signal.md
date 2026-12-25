# grep: say when matches were left out, and how many (#507)

`codecite grep` prints 5 matches by default and at most the corpus's
`max_results`. Its header gives only the number printed, so a partial list
reads as a full one: in an audit the header said `50 matches` where `rg`
found several hundred lines, and the file that mattered was past the cut.
The JSON and the MCP `grep` tool have the same gap.

## Where the limit is applied

`Store::grep` (`crates/codecite-core/src/store/grep.rs`) walks the documents
in index order and stops scanning at `query.limit` matches. It returns a
bare `Vec<GrepMatch>`; the CLI (`grep`, `write_matches`, `human_matches` in
`crates/codecite/src/main.rs`) and the MCP tool
(`crates/codecite-mcp/src/server.rs`) wrap it in `GrepResults { matches }`.
Nothing past the limit is ever read, so nothing knows more exist.

## Decisions

- **Count past the limit, within a budget.** An exact total needs a full
  scan on every call. Timed warm on the prepared search-speed corpora, a
  grep that stops at 5 matches against one that scans everything: Keycloak
  0.02 s against 0.13 s, Kubernetes 0.03 s against 0.34 s, Linux 0.10 s
  against 1.9 s (11 s cold). So the scan goes on past the limit only to
  count, through at most 32 MiB of text (`GREP_COUNT_BYTES`), then stops.
  A corpus that fits gets an exact total; a larger one gets a lower bound.
- **JSON adds two fields** beside `matches`, which is unchanged:
  `total` (matching lines counted, those in `matches` included) and
  `total_is_lower_bound` (the count stopped at its budget).
  `Store::grep` returns `GrepResults`, so the CLI and MCP print one shape.
- **The header keeps its parts.** `N match(es)` still starts it and
  ` · indexed <at>` still follows. A cut list adds ` of <total>` or
  ` of at least <total>` after the count, and a last part saying how many
  were left out and how to get them: a `--limit` that holds them all when
  `max_results` allows it, otherwise `rg`. A list that holds every match
  prints the header it always did.
- **No paging.** codecite still returns at most `max_results` a call. The
  docs say so and name `rg` for the full list. Nothing blocks or rewrites
  the reader's own grep.
- **`search` is left alone.** Its header counts a ranked top-N: with a dense
  ranking every chunk is a candidate, and BM25 matches any query word, so
  there is no total that means "the rest of the answer". That is a
  different question from grep's and goes to a follow-up issue.
- **A brace glob is an error.** `--path '{a,b}.py'` reaches SQLite's `GLOB`,
  which reads braces as themselves, so it matches nothing and prints
  `no matches`. `search` has the same filter in three statements. Both now
  refuse a glob with `{a,b}` alternatives (`Error::BadPath`, kind
  `bad_path`), naming the fix: one call per path, or `[{]` for a literal
  brace. A brace with no comma inside, or inside a `[...]` class, passes.

## Steps

1. Core, test first: `GrepResults` gains the two fields; `Store::grep`
   returns it and counts through a `Scan` that keeps matches up to the
   limit and charges the budget after it. A private `grep_within` takes the
   budget so tests can make it small.
2. Core: `check_path_glob` in `store/search.rs`, called by `grep` and both
   search entry points; `Error::BadPath`.
3. CLI: `human_matches` takes the results and the corpus's `max_results`;
   help text for `grep`, `--json` and `--path`.
4. MCP: the tool returns the store's results; its description says how to
   read `total` and what to do past `max_results`; `path` says braces are
   refused.
5. Docs: `docs/usage.md`, `docs/reference/queries.md`,
   `docs/reference/agents.md`, `docs/how-it-works.md`, `docs/design.md`, the
   agent snippet, the plugin skill and the eval's instruction file, all of
   which said `grep` gives every matching line.
6. Time the new binary against `main`'s on the Linux corpus and put the
   numbers in the PR.

The generated docs examples are unchanged: `grep-preadv2` lists both of its
two matches, so its header is the same.
