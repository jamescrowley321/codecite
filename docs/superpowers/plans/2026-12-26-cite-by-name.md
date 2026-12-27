# Cite a document by its own name (#533)

## Problem

`codecite read <corpus> "openid-connect-discovery-1_0 §4.3"` is refused with
`the corpus has no source or document …`, while the error's `known:` list
holds that very name. `OIDC Discovery §4.3` (an alias) and `RFC 8414 §3.3`
resolve.

## Cause

`resolve_doc` in `crates/codecite-spec/src/written.rs` turns the text before
`§`, `Section` or `Appendix` into a document in two ways only: a lookup in
the alias table, then `RFC <n>` as `rfc<n>`. Anything else is
`CitationError::UnknownDocument`, before the store is asked whether a
document has that name. The alias table a query passes in
(`spec_aliases` in `crates/codecite-spec/src/read.rs`) holds the manifest's
aliases alone; the `known:` list comes from `Store::document_names`. An RFC
resolves by its name only because `rfc<n>` has its own rule.

It is not a regression: `resolve_doc` has had these two rules since the
written forms were first parsed (8e9b998, #45), and #510, #516 and #532 did
not touch them.

## Fix

`spec_aliases` hands the table each name from `Store::document_names`
(`SpecAliases::insert_documents`). A lookup tries an alias first, so an
alias keeps its meaning, then a document's name as written, then the name
in another ASCII case when exactly one document's name matches so: of
`Notes` and `notes`, `NOTES` names neither and is the present error.
`read`, `requirements` and `cite` (one citation, a link, `--check`) all parse
with that table, on the CLI and over MCP. `diff` and `requirements --topic
--document` take their document through the same table, so a name ignores
case there too. The `RFC` prefix ignores ASCII case as well (`Rfc 9449`).

## Steps

1. A unit test in `crates/codecite-spec/src/read.rs`: a corpus of
   `openid-connect-core-1_0` at two versions, one current, with and without
   aliases; `§`, `Section`, `Appendix`, a step and the bare form read the
   current version; a name the corpus lacks gives the present error.
2. The fix in `spec_aliases`.
3. Integration tests: `cite` and `requirements` by name on the CLI, `read`
   and `requirements` by name over MCP against the CLI.
4. Docs: the written forms in `docs/reference/queries.md` and
   `docs/specs.md`.
5. Unit tests in `written.rs`: names that differ only in case, an alias
   spelled as another document's name, the `RFC` prefix in any case.
