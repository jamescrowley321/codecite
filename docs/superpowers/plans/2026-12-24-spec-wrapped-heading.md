# spec: keep the body of an RFC section whose heading wraps (#506)

An older RFC is published as its plain text inside `<pre>`, with a
`<span class="h3">` around each heading. A heading too long for one line of
the RFC wraps, and rfc-editor.org puts each line in its own span. Only the
first has the section's link:

```html
<span class="h3"><a class="selflink" id="section-4.5" href="#section-4.5">4.5</a>.  Client Sends the Authorization Code and the Code Verifier to the</span>
<span class="h3">      Token Endpoint</span>
```

## Cause

`html::heading` takes every `h1`–`h6` span of an older RFC as a heading, and
one without a `selflink` as an unnumbered heading. `parse::split` ends a
section at the next heading, numbered or not. So the second span ends the
section it belongs to after one line, and the lines up to the next numbered
heading fall under an unnumbered heading, which is no section.

## Decisions

- **Fix where the heading is read,** in `html::render`. A heading span with
  no link continues the numbered heading above it when it is on the very
  next line and is indented. Its words join the title, and no heading is
  recorded for it, so the section runs on to the next real heading.
- **The text keeps both lines.** The section's text is its line range of the
  page, as before, so the heading reads as the RFC prints it. Only the title
  is joined into one line.
- **An unnumbered heading still ends a section.** It starts in the first
  column, or follows a blank line; a test holds both.
- **Chunker version 9 → 10.** The same page now splits into different
  chunks, so every corpus re-splits its documents on its next `index`.
- **The identity corpus test** reads the chunk table after indexing and
  fails on a section that is one line long with lines after it in no
  section: more than one blank line before the next section, or no next
  section at all. The rule is a function with its own test on made-up line
  ranges, so it is checked in CI though the corpus test is ignored there.

## The other gaps

The issue counted 32 more gaps between neighbouring sections. They, and the
lines after each document's last section, are compared with the documents by
splitting every pinned page of `corpora/identity.toml` and listing the lines
between sections. What is found there decides the rest:

- references, acknowledgements with no number, authors' addresses, an index
  and copyright notices are left out on purpose (`SpecDocument::sections`);
- anything else is spec content, and is indexed here if the fix is small.

One kind is spec content: an earlier xml2rfc v3 anchors an appendix as
`section-appendix.a` and what is under it as `section-a.1`, where later
pages have `appendix-A` and `appendix-A.1`. `section_number` reads neither,
so RFC 8693's Appendix A with its 11 subsections, RFC 8705's Appendices A
and B and JARM's Appendices A and B are no sections. `rfc_v3_number` reads
both forms and writes the number as the heading does (`A.1`). The anchor
stays the page's own.

## Steps

1. Fixtures cut from the real pages: RFC 7636 §4.5–§4.6 and RFC 6749
   §10.16–§11.1, the second across a page break.
2. Failing tests in `parse.rs`: both sections keep their full title and
   their body; an unnumbered heading span is not a continuation.
3. `is_wrapped_heading` in `html.rs`.
4. Failing test, then `rfc_v3_number`, for the lowercase appendix anchors.
5. `requirements` end to end in `crates/codecite/tests/requirements.rs`: RFC
   7636 §4.5 from the fixture, RFC 6749 §10.16 from the whole pinned page.
6. The corpus rule and its ignored test in
   `crates/codecite/tests/identity.rs`.
7. `CHUNKER_VERSION` 10.
8. `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked --
   -D warnings`, `cargo test --workspace --locked`, and the ignored identity
   tests.
