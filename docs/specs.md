# Specs

> **Experimental.** The spec features read two layouts, RFCs and OpenID
> specifications, and find rules by the keywords MUST and SHOULD. Specs that
> are written another way, or kept in another format, need an ingestion
> format codecite doesn't have yet ([#492](https://github.com/jamescrowley321/codecite/issues/492)). Expect the commands and their
> output on this page to change when it lands.

codecite treats specs, such as RFCs and OpenID specifications, as a special
kind of document. You don't need any of this to index and search your own
code. A corpus can pin spec pages beside the code that implements them, and
codecite then:

- splits an RFC or OpenID page into its numbered sections and steps, and
  cites them by section: `rfc9449@sha256:2d8657f07291#section-4.3`;
- reads the citations people write: `RFC 9449 §4.3`,
  `OIDC Core §3.1.3.7 step 13`, `openid-connect-core-1_0 §3.1.3.7` (the
  document by its alias or its own name), or a spec URL with its anchor (the
  [read reference](reference/queries.md#read) lists every form);
- cites an appendix by its letter, as `rfc8693@sha256:cad0eccfa08d#section-A.1`,
  and reads it as `RFC 8693 §A.1`, `RFC 8693 Appendix A` or
  `RFC 8693 appendix A.1`;
- lists a section's MUST and SHOULD rules (`requirements`), and what changed
  between two pinned versions of a spec (`diff`).

Pin a spec as a `document` source with `adapter = "spec"`
(without the adapter a page is a generic document), as the
[manifest reference](reference/manifest.md#write-a-manifest) shows. `search --only spec`
and `grep --only spec` keep spec results only.

## Search a spec in its own terms

Search matches words, not meaning, so a question asked in plain words finds
nothing in a spec that says it differently. Search with the terms the spec would use (protocol, parameter,
claim, endpoint and error names) instead: `token endpoint client
authentication public client`, not `must a public client log in to get a
token`. Search the original wording too only when it already holds spec
terms; on the retrieval benchmark, the rewrite alone found more than the
rewrite and the original together.

## List a section's requirements

`requirements` lists the normative statements that govern a spec section,
each with its pinned citation, grouped by the section that states it. Run it
before implementing or fixing anything a spec governs. It finds only what the
rules below match: uppercase BCP 14 keywords, never `must` in lowercase or
other wording, and only sections of the same document, so `read` a section
when you need all of it.

```sh
codecite requirements identity "Back-Channel Logout §2.6"
codecite requirements identity "RFC 6749 §2.3" --json
codecite requirements identity "OIDC Core §3.1.3.7" --related
codecite requirements identity --topic "logout token validation" --document "Back-Channel Logout"
```

It takes a spec section or step citation in any form `read` does (a step asks
about its section), or `--topic` and `--document` (a name, an alias or `RFC 6749`), where the
first of the top ten spec search hits in that document's current version that
is a numbered section (a topic never picks an appendix; a citation asks for
one by name) picks the section. It
reads only what `index` stored. A rule is:

- a sentence with MUST, MUST NOT, REQUIRED, SHALL, SHALL NOT, SHOULD, SHOULD
  NOT, RECOMMENDED or NOT RECOMMENDED (MAY and OPTIONAL permit, so they don't
  count);
- a row of a claim or parameter list whose value starts REQUIRED or
  PROHIBITED, or holds one of those keywords, printed as `term: value`;
- a sentence with one of those keywords in a longer definition or a table
  row, printed with its term, since the sentence seldom repeats it:
  OpenID Connect Core §2 defines `auth_time` and then says only "this Claim
  is REQUIRED", which is listed as `auth_time: When a max_age request is
  made …, then this Claim is REQUIRED; …`. A term is one word (`auth_time`,
  `invalid_request`); under a term of several words a sentence stays as it
  is;
- a step: every step of the section and its subsections, and elsewhere a step
  with one of those keywords.

The sections it spans, each once, are the one asked about (`asked`), its
subsections (`subsection`), the sections of the same document it or a
subsection names (`referenced`: `Section 2.4`, but not a reference into
another document such as `Section 2 of [JWT]`, `Section 7.1 in [RFC7519]`,
`[RFC6749], Section 4.1` or `RFC 7519 Section 4`,
or a section whose title of two or more words its title holds, as §2.6
"Logout Token Validation" holds §2.4 "Logout Token"; the same title is no
reference, since specs reuse headings across flows), the sections that name
it or a subsection (`referring`), and the enclosing section of each referring
subsection (`context`: RFC 6749 §3.2.1 names §2.3, so §3.2 Token Endpoint
comes too). A subsection's enclosing sections, short of the top-level one,
come too (`enclosing`), and their links count as its own: asking for RFC 6749
§2.3.1 brings §2.3 and, through §3.2.1's reference to §2.3, §3.2. A top-level
section's links are a whole chapter's, so they don't count. An appendix
section counts as any other does: `RFC 8693 §A.1` asks about one, and a
reference to one is read as a reference to a section is, written `Appendix A`,
`Appendix A.1`, `Appendices A and B` or `Section A.1`.
Each group lists MUST-level rules first, then its steps in order, then
SHOULD-level rules. The section asked about, its subsections and its
enclosing sections print their rules. The related sections (`referenced`,
`referring` and `context`) come last, one line each with how many rules it
has, so they are there to ask about next; `--related` prints their rules
too. A reference reads as the spec writes it (`[RFC3629]`), without the
bibliography entry an OpenID page shows on hover:

```text
$ codecite requirements identity "Back-Channel Logout §2.6"
openid-connect-backchannel-1_0@sha256:3b5c933d5269#section-2.6 · Logout Token Validation · indexed 2026-10-28T04:36:10Z

openid-connect-backchannel-1_0@sha256:3b5c933d5269#section-2.6 · Logout Token Validation (asked)
  [MUST] Upon receiving a logout request at the back-channel logout URI, the RP MUST validate the Logout Token as follows:
  [SHOULD] 1. If the Logout Token is encrypted, decrypt it …
  - 2. Validate the Logout Token signature in the same way that an ID Token signature is validated, with the following refinements.
  …

Related sections (--related prints their rules):
openid-connect-backchannel-1_0@sha256:3b5c933d5269#section-2.4 · Logout Token (referenced) · 13 rules
```

With `--related`, each related section is a group like the first:

```text
$ codecite requirements identity "Back-Channel Logout §2.6" --related
…
openid-connect-backchannel-1_0@sha256:3b5c933d5269#section-2.4 · Logout Token (referenced)
  [REQUIRED] exp: REQUIRED. Expiration time, as specified in Section 2 of [OpenID.Core] …
  [MUST, REQUIRED, SHOULD] events: REQUIRED. Claim whose value is a JSON object … The corresponding member value MUST be a JSON object and SHOULD be the empty JSON object {}.
  [MUST NOT, PROHIBITED] nonce: PROHIBITED. A nonce Claim MUST NOT be present. …
  …
```

`--json` prints `{"citation", "title", "indexed_at", "sections",
"truncated"}`; each section has `citation`, `title`,
`relation`, `statement_count` and `statements`, and each statement `citation`
(its section or step), `kind` (`sentence`, `row` or `step`), `keywords` and
`text`. A related section's `statements` is empty without `--related`
(`related: true` for the MCP tool), and its `statement_count` says how many
it has. The
statements' text is capped at 64 KiB; past it the rest is left out and
`truncated` is `true`. A citation `read` refuses is the same error, a code
citation is an error, and a topic the document has no section on is
`no_section_on_topic`.

## Diff a spec's versions

A corpus can pin several versions of one document, such as Back-Channel Logout
1.0 before and after errata set 1. Code and models may follow either. `diff`
lists the rules that differ between two versions: by default the current one
against the older one pinned last.

```sh
codecite diff identity openid-connect-backchannel-1_0
codecite diff identity "Back-Channel Logout" --section 2.4 --json
codecite diff identity "OIDC Core" --section 3.1.3.7 --from sha256:c9a06af238e2
```

The document is a name or an alias; `--section` takes a number (`2.4`, or
`§2.4`) or an appendix's (`A.1`, or `Appendix A`); `--from` and `--to` take a version's hash, with or without `sha256:`, or a
pinned version as `older_versions` and errors list it
(`openid-connect-backchannel-1_0@sha256:02343424f9e5`). With `--to` alone,
`--from` is the version pinned before it.

```text
$ codecite diff identity "Back-Channel Logout"
openid-connect-backchannel-1_0@sha256:02343424f9e5 → openid-connect-backchannel-1_0@sha256:3b5c933d5269
2 normative changes · indexed 2026-10-22T17:11:46Z

1. added · section 2.4 · REQUIRED
   from openid-connect-backchannel-1_0@sha256:02343424f9e5#section-2.4
   to   openid-connect-backchannel-1_0@sha256:3b5c933d5269#section-2.4
   + exp
   +     REQUIRED. Expiration time, as specified in Section 2 of [OpenID.Core].

2. changed · section 2.6 · no keyword
   from openid-connect-backchannel-1_0@sha256:02343424f9e5#section-2.6/step-4
   to   openid-connect-backchannel-1_0@sha256:3b5c933d5269#section-2.6/step-4
   - 4. Validate the iss, aud, and iat Claims in the same way they are validated in ID Tokens.
   + 4. Validate the iss, aud, iat, and exp Claims in the same way they are validated in ID Tokens.

1 reworded, with no normative change:
  openid-connect-backchannel-1_0@sha256:3b5c933d5269#section-2.8 · If the logout request was invalid or the logout failed, the RP MUST respond with …
```

A statement is normative when it holds a requirement keyword or is a numbered
step. Each change is `added`, `removed`, `changed`, or `strength_changed` (its
keywords differ: OPTIONAL → REQUIRED, SHOULD → MUST), with the statement's
citation in each version (or, for one added or removed, the section it is
missing from), its text and its keywords. Statements whose wording changed but
not their content, such as a spelling fix, are listed
apart as `reworded`; prose without a keyword is left out. At most the corpus's
`max_results` (default 50) of each are listed, with their texts held to 64 KiB in all and 4 KiB each; `total` and
`reworded_total` count them all, `truncated` says a list was cut, and a cut
text sets its change's `text_truncated`: `read` its citation for the whole
statement. A document with no older version,
or a version or section it doesn't have, is an error with candidates.

`--json` prints `{"document", "from", "to", "section", "changes", "reworded",
"total", "reworded_total", "truncated", "indexed_at"}`, the
`diff` tool's JSON.

## Example corpora

Two manifests in `corpora/` index public code and specs, and make good test
beds.

### The identity corpus

`corpora/identity.toml` indexes identity-model from `~/repos/auth/identity-model`
and 58 spec documents: the OAuth, OpenID, FAPI, JOSE and URI documents
identity-model cites, with the older versions it has cited pinned beside the current ones,
and the final FAPI 2.0 Attacker Model, FAPI 1.0 Baseline and Advanced, CIBA
Core, JARM and OpenID Identity Assurance specs (Identity Assurance 1.0, its
Schema Definition and its Claims Registration), each at its final version.
Drafts, such as OAuth 2.1, stay out until they are published. Clone
identity-model there, then from a codecite checkout:

```sh
codecite index identity
cargo test -p codecite --test identity -- --ignored --nocapture   # its lookup check
```

### The fhir corpus

`corpora/fhir.toml` indexes eight open-source FHIR projects at pinned commits
(HAPI FHIR, Helios hfs, HasteHealth, octofhir's server-rs and fhirpath-rs,
WSO2's fhir-server, Blaze and Medplum) and 19 pages of the FHIR R4 (4.0.1)
specification from hl7.org: the RESTful API, search, JSON, data types,
Bundle and the pages around them. From a codecite checkout:

```sh
codecite index fhir
codecite search fhir "conditional create" --path "fhir-r4-*"
```

The first run clones about 4 GB into the cache and takes a few minutes; the
corpus file is about 3 GB. HAPI FHIR, Helios hfs and HasteHealth leave out
their JSON and XML, which is almost all FHIR fixtures and definitions. HAPI FHIR’s Java definitions are indexed by name. Blaze’s Clojure files
are cited as 60-line windows, not by definition.
