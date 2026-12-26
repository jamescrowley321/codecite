# `requirements` names a rule's term and keeps related sections short

Issue #527. Three agents auditing a library against OpenID Connect Core
§3.1.3.7 found that a rule from a definition list drops its term
(`this Claim is REQUIRED` never says `auth_time`), that a rule citing
`[RFC3629]` prints the bibliography entry inline, and that about half the
output was the rules of other sections.

## What the code does now

- `crates/codecite-spec/src/html.rs` renders a page to lines. A `<dt>` and
  its `<dd>` are two lines at one indent, a table row is one line with its
  cells a space apart, and an OpenID page's `<a class='info'>` link writes
  its hover text (a bibliography entry, or a section's title) inline.
- `crates/codecite-spec/src/normative.rs` reads those lines. A row is a
  one-word term line followed by a line starting `REQUIRED.`, `OPTIONAL.`,
  … and prints `term: value`; that is how RFC 7636 §4.5 lists
  `code_verifier: REQUIRED. Code verifier`. A definition whose value starts
  with other words is plain paragraphs, so its sentences lose the term.
- `crates/codecite-spec/src/requirements.rs` lists every governing section
  with all its statements.

## Changes

1. **Rendering (spec layouts only; a generic page's text stays as it is).**
   - A `<dd>` is indented four spaces past its `<dt>`, per open `<dd>`, as
     an older RFC hangs a definition under its term.
   - A row's cells are apart by ` | `.
   - On an OpenID page, the spans inside an `a.info` link whose `href`
     names a bibliography entry (`td.author-text > a[name]`) are skipped. A
     link to a section keeps its title.
   - `CHUNKER_VERSION` goes to 11, since stored text changes.
2. **Statements.** One form, the existing `term: …` row:
   - a name-like one-word line (`auth_time`, or `alg:` as an xml2rfc v3
     page writes a term) followed by a deeper line is a definition;
     each normative sentence of its value is a row `term: sentence`. The
     value runs over its paragraphs to the next term or list item, and
     over an older RFC's page break.
   - a line `term | cell | …` is a table row; each normative sentence of
     its cells is `term: sentence`, or the whole row when a cell starts
     with `REQUIRED`, `OPTIONAL`, ….
   - the existing lead row is unchanged but stops at a nested term.
   - two list items at one indent are two paragraphs, since a list inside
     a `<dd>` is now indented.
3. **Related sections.** `RequirementsOptions::related`, `--related` and
   the MCP tool's `related` (all default false). Without it a `referenced`,
   `referring` or `context` section has `statement_count` and an empty
   `statements`, and the human form prints them last, one line each:
   `citation · title (relation) · N rules`. `asked`, `subsection` and
   `enclosing` sections are in full either way. With it the output is the
   one before this change, plus `statement_count`.

## Tests

- `html.rs`: the definition, table and tooltip rendering for a spec page,
  and a generic page unchanged.
- `normative.rs`: a definition without a lead keeps its term (OpenID and
  older RFC forms, a page break, a nested term, an xml2rfc v3 term
  ending in `:`; `{` is no term); a table row keeps its term; list items stay apart.
- `requirements.rs`: the default and `related` shapes and human forms.
- `crates/codecite/tests/requirements.rs` and `mcp.rs`: the CLI flag and
  the MCP parameter.
- `crates/codecite/tests/identity.rs` (real corpus, ignored by default):
  `auth_time` and `nonce` rules name their claim, `[RFC3629]` has no entry
  text, §2 is one counted line under §3.1.3.7.

## Checking against the real specs

Index the identity corpus's documents into a scratch corpus in the
worktree, list every section's rules with `main`'s binary and the
branch's, and read the difference: every changed rule should be the same
sentence with a term in front or without a bibliography entry.
