# A limit over the cap is served at the cap, and a path that keeps no file says so

Plan for #525.

## Goal

1. `search` and `grep` serve a `--limit` (MCP `limit`) over the corpus's
   `max_results` at the cap and say the limit was lowered, in the header,
   the JSON and the MCP result. A limit of 0 or a non-number stays an error.
2. `search` and `grep` tell a `--path` (with any `--exclude`) that keeps no
   indexed file apart from no match in files that were searched, in the
   header, the JSON and the MCP result, at no cost to a query whose path
   matches.

## Decisions

- **Lower, don't refuse.** A caller asking for more than the cap wants the
  cap's worth; the error cost it a second call. `Error::LimitTooLarge` and
  its `limit_too_large` kind go, since nothing raises them.
- **Any limit from 1 up.** The CLI and the MCP schema no longer stop at 500:
  501 on a corpus capped at 50 is as much "over the cap" as 51 is.
- **JSON: `limit_lowered_to`.** The limit the call ran with, present only
  when it was lowered. It sits beside `more` and `total` and says what
  happened without the caller comparing numbers. Left out otherwise, so
  every existing output is byte for byte what it was.
- **JSON: `path_keeps_no_file`.** `true` only when the result is empty and
  no indexed file of any current source passes `path` and every `exclude`.
  Language and `only` are not part of it: the signal is a wrong glob.
- **Cost.** The existence check is one `SELECT NOT EXISTS` over
  `document.path`, run only when the call found nothing and a path or an
  exclude was given.
- **Headers**, in the voice of `one call prints at most N`:
  - `N results · indexed … · --limit lowered to 50, the most one call prints[ · more left out]`
  - `N matches[ of T] · indexed … · --limit lowered to 50, the most one call prints[ · K left out; run rg in the checkout for every match]`
  - `no results · --path matches no indexed file, so nothing was searched`
  - `no matches · --path and --exclude keep no indexed file, so nothing was searched`
- Internal lookups (`search_internal`) keep running uncapped.

## Steps

1. Core tests in `store/search.rs` and `store/grep.rs`: a limit over the
   cap returns the list a limit of exactly the cap returns, with
   `limit_lowered_to`; a path that keeps no file sets `path_keeps_no_file`,
   one that keeps a file with no match does not; a superseded source's
   files don't count; the JSON leaves both fields out when unset.
2. Core: `Store::lowered_limit` replaces `check_limit`;
   `Store::path_keeps_no_file`; the two fields on `SearchResults` and
   `GrepResults`; remove `Error::LimitTooLarge`.
3. CLI tests, then `human` and `human_matches` print the notes; `--limit`
   takes any number from 1; help text.
4. MCP tests, then the `limit` schema loses its maximum and the `search`,
   `grep` and `corpora` descriptions say the new behaviour.
5. Docs: `docs/design.md` (Output is bounded; grep's path filter),
   `docs/reference/queries.md`, `docs/reference/agents.md`,
   `docs/reference/manifest.md`, `docs/usage.md`, the plugin skill.
6. `cargo fmt --check`, `cargo clippy`, `cargo test`.
