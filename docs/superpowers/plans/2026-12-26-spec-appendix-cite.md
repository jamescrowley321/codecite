# spec: cite and read an appendix section (#513)

#510 indexed the appendix sections of an xml2rfc v3 page that anchors them
`section-appendix.a` and `section-a.1`. The index holds an appendix as any
section, with its letter where a section has its first number: `A`, `A.1`,
`A.1.1`. That is so for every layout the spec adapter reads: a v3 page
(`appendix-A.1` or `section-a.1`), an older plain-text RFC in one `<pre>`
(`appendix-A.1`) and an OpenID page (`rfc.section.A`, `rfc.appendix.A`).

`search` already prints `rfc8693@sha256:…#section-A.1` for such a section.
Nothing reads it back, because a section number is one or more numbers.

## Cause

`SectionNumber` in `codecite-core/src/citation/spec.rs` parses digits and
dots only. Every place that asks "can a citation name this section?" asks
it by parsing the stored number: `read` refuses the section, `grep`,
`requirements` and `diff` leave it out. The written forms
(`codecite-spec/src/written.rs`) stop a locator at the first character that
is not a digit or a dot.

## Decisions

- **One fix, in the type.** A `SectionNumber` is an optional appendix
  letter, `A` to `Z`, then numbers: `A`, `A.1`, `B.2.10`. The canonical
  citation is `doc@sha256:<hash>#section-A.1`, which is what `search` prints
  today, so nothing printed changes its spelling. Only the capital is
  canonical.
- **The written forms take the letter in either case** and answer with the
  capital: `RFC 8693 §A.1`, `RFC 8693 Appendix A`, `RFC 8693 appendix A.1`,
  `RFC 8693 Section A.1`, `§ Appendix A`, and the bare `§A.1` when one
  current document has it. `Appendix 3` is a bad citation, not §3. The letter
  stands alone: `§Abstract` is still a bad section.
- **An RFC URL takes the earlier v3 anchors too:** `…/rfc8693.html#section-a.1`
  and `#section-appendix.a`, as a reader copies them from such a page, name
  `A.1` and `A`. The URL is read by section number, not by the page's
  anchor, so it resolves however the indexed page spells the anchor, and a
  missing one is `no_such_section` with the nearest sections. Anything else
  after `section-` is a bad section, as before.
- **A missing appendix is `no_such_section`,** with the nearest sections.
  For nearness the letter counts as a first number past every numbered
  section's, so `§A.9` offers `A` and `A.1` first and `§4.9` still offers
  `4.x` first.
- **What follows from the type.** `grep` matches appendix sections, `diff`
  lists their changes, and `requirements` spans them: asked about by name,
  or as a section that names the one asked about.
- **A reference to an appendix is read as one to a section is.**
  `requirements` finds `Appendix A`, `Appendix A.1`, `Appendices A and B`
  and `Section A.1` in a section's text, under the same guards that leave
  out a reference into another document (`Appendix A of [RFC6749]`). A lone
  capital counts only right after `Appendix`, or in a list after
  `Appendices`; after `Section` an appendix needs a number below it, so
  `Section 2 and A token` names §2 alone.
- **`diff --section` takes what a citation writes:** `A.1`, `a.1`,
  `Appendix A`, `§ Appendix A`.
- **`requirements --topic` still picks a numbered section.** An appendix
  holds examples and history; asking for one by name is the way in.
- **House rules keep plain numbers.** A rule heading `A note on style` is
  not rule `A`, and a manifest's `rules` key `A` is refused as before.
- **No chunker version change.** No page splits differently; the index
  already holds these sections under these numbers.

## Tests

- `citation/spec.rs`: appendix citations round-trip; malformed ones are bad
  sections; appendices order after numbered sections.
- `written.rs`: each written form, and the malformed ones.
- `codecite-spec/src/read.rs` and `store/read.rs`: an appendix reads by
  letter, anchor and URL; a missing one names the nearest; a number that is
  neither kind is still `uncitable_section`.
- `crates/codecite/tests/appendix.rs`, through the binary: an xml2rfc v3
  page and a plain-text page, each with a top-level appendix and a nested
  one. `read` takes each form; a citation `search` or `grep` prints reads
  back; a missing appendix is `no_such_section` in `read` and
  `requirements`; `requirements` takes an appendix citation.
- `guidance.rs`, `manifest.rs`: a rule number has no letter.

## Docs

`docs/specs.md` shows the form; `docs/reference/queries.md` lists it under
`read` and no longer says `grep` skips appendices; `docs/design.md` names it
beside the canonical spelling.
