# Manifest

A manifest, `corpora/<corpus>.toml`, names a corpus and lists its sources.
This page covers every field, file roles, the license policy and
`codecite add`. Running the index is on [Indexing](indexing.md); the
[usage guide](../usage.md#index-a-repository) has the smallest useful
manifest.

## Write a manifest

This example shows every kind of source. `kind` is `git` when left out.

```toml
name = "mywork"
max_age_days = 30              # queries refuse an older index that holds any source but a local checkout, unless --allow-stale
retrieval = "bm25"             # optional: "bm25" (default), "hybrid" or "dense" (see Embed the chunks)
max_results = 50               # optional: the most results one call returns, 1 to 500 (see Set the most results per call)
freshness_check = true         # optional: false turns off the check a query makes of local checkouts (see Turn the freshness check off)

# A checkout on this machine, indexed as its HEAD plus uncommitted changes.
[[source]]
kind = "local"
path = "~/repos/myservice"
exclude = ["vendor/**"]
scip = "~/repos/myservice/index.scip"   # optional: a SCIP index, for refs and graph
scip_sha256 = "<64 hex characters>"     # optional: a changed index stops the run

# A git repository at a pinned commit, kept as a partial clone in the cache.
[[source]]
url = "https://github.com/panva/openid-client"
commit = "<40-character SHA>"
include = ["lib/**"]

# A spec page, pinned by the sha256 of its bytes.
[[source]]
kind = "document"
name = "rfc9449"
url = "https://www.rfc-editor.org/rfc/rfc9449.html"
sha256 = "<64 hex characters>"
current = true
adapter = "spec"                # split into numbered sections and steps
aliases = ["RFC 9449", "DPoP"]

# Your team's rules, in Markdown: each heading is a rule (see Write guidance).
[[source]]
kind = "guidance"
name = "house-rules"
path = "~/repos/myservice/docs/conventions.md"   # or url + sha256, pinned as a document is
sha256 = "<64 hex characters>"                   # optional with path: a changed file stops the run
aliases = ["House Rules"]
scope = { languages = ["python"] }               # for every rule without a scope of its own
[source.rules."4"]                               # wins over rule 4's own comment
imports = ["requests", "httpx"]
```

### Top-level keys

| Key | Default | Meaning |
| --- | --- | --- |
| `name` | | The corpus name |
| `max_age_days` | 30 | Queries refuse an index older than this when it holds any source other than a local checkout (git, document or guidance), unless `--allow-stale` |
| `retrieval` | `"bm25"` | How search ranks the corpus: `"bm25"`, `"hybrid"` or `"dense"` (see [Embed the chunks](indexing.md#embed-the-chunks)) |
| `max_results` | 50 | The most results one call returns, from 1 to 500 (see [Set the most results per call](#set-the-most-results-per-call)) |
| `freshness_check` | `true` | Whether a query checks the corpus's local checkouts for a change since the index run and says so (see [Turn the freshness check off](#turn-the-freshness-check-off)) |
| `[policy]` | | The license opt-in (see [Opt in to the license policy](#opt-in-to-the-license-policy)) |

### Set the most results per call

`max_results` is the most results one call on the corpus returns. Left out,
it is 50. It takes a whole number from 1 to 500; anything else is a manifest
error that names the field and the range, and nothing is indexed.

```toml
max_results = 200
```

- `search` and `grep` lower a `--limit` (the MCP tools' `limit`) above it
  to the cap, return that many and say so: in the header, and as
  `limit_lowered_to` in the JSON. With no `--limit` they return 5, or the
  cap when it is under 5: only a limit the caller set is reported as
  lowered.
- What codecite searches for on its own, such as `requirements` finding a
  topic's section or the hook's lookups, is not held to the cap: what those
  print has its own bounds.
- An ambiguous symbol's error lists up to 50 candidate IDs whatever the cap,
  since the caller picks one of them.
- `def`, `refs`, `graph callers`, `graph callees`, `context`'s rules and
  each of `diff`'s lists stop at it; `total` still counts everything.
- The index run records it in the corpus, so a change takes effect at the
  next `codecite index`. `codecite corpora` prints each corpus's
  `max_results`.
- A work tree's `.codecite.toml` takes the same field (see
  [Index a work tree without a manifest](indexing.md#index-a-work-tree-without-a-manifest)).
- 500 is the ceiling so that one call stays bounded: each result's text is
  still capped (a snippet at 40 lines and 4 KiB), which makes 500 results
  at most 2 MiB of snippets.

### Turn the freshness check off

Every query checks each local checkout in the corpus: whether HEAD or the
staged changes moved since the index run
([A stale local checkout](indexing.md#a-stale-local-checkout)). When one
did, the query prints a `stale` line and adds `stale_reason` to its JSON.
`freshness_check = false` turns the check and its warning off for the
corpus:

```toml
freshness_check = false
```

- It takes `true` (the default) or `false`; anything else is a manifest
  error.
- Queries then never say a local checkout changed, on stderr, in JSON or
  over MCP. Use it when something else keeps the index current, such as a
  [git hook](indexing.md#keep-it-current-from-git-hooks), or when the
  warning is noise.
- `codecite corpora` reports `"freshness_check": false` for such a corpus,
  and its `stale` no longer counts a local checkout.
- The age rule is unchanged: a corpus that holds a git, document or
  guidance source is still refused past its `max_age_days`.
- `codecite index --if-stale` is unchanged: it still finds every change
  and indexes.
- The index run records it in the corpus, so a change takes effect at the
  next `codecite index`.
- A work tree's `.codecite.toml` takes the same field (see
  [Index a work tree without a manifest](indexing.md#index-a-work-tree-without-a-manifest)).
- For one query, `--allow-stale` (the MCP tools' `allow_stale`) does the
  same, unless the index is past its `max_age_days`. Then it passes that
  rule, and the query still checks the local checkouts and says when one
  changed.

### Source fields

| Field | Sources | Meaning |
| --- | --- | --- |
| `name` | all; required for documents and guidance | Defaults to the checkout's directory or the URL's last segment |
| `path` | `local`, `guidance` | The top of a git work tree, or a guidance Markdown file (a relative one starts at the manifest's directory); `~` expands |
| `url`, `commit` | `git` | The repository and a 40-character lowercase commit |
| `include`, `exclude` | `local`, `git` | Globs over paths |
| `include_generated` | `local`, `git` | `true` indexes lockfiles, minified files and files `.gitattributes` marks generated or vendored; `false` (the default) skips them |
| `max_file_size` | `local`, `git` | Files larger than this are skipped as `oversized`: a number of bytes, or a size with a unit (`B`, `KB`, `MB`, `GB`, `KiB`, `MiB`, `GiB`) such as `"20 MB"`. Default and maximum 1 GB, the most SQLite stores in one value. SQLite counts the whole row against that limit, so a file within a few bytes of 1 GB is also skipped as `oversized` when it is written |
| `roles` | `local`, `git` | Globs for `test`, `example` and `docs` files, each replacing that role's path convention for the source. See [Set a source's roles](#set-a-sources-roles) |
| `scip` | `local`, `git` | A SCIP index of the source (a relative path starts at the manifest's directory); `~` expands. See [Find references and callers](queries.md#find-references-and-callers) |
| `scip_sha256` | `local`, `git` with `scip` | The 64-character lowercase hash the index must have; without it the run's summary names the source as unpinned |
| `url`, `sha256` | `document`, `guidance` | The page and the 64-character lowercase hash of its bytes; a guidance source has `url` and `sha256`, or `path` with an optional `sha256` |
| `current` | `document` | Exactly one pinned version of each name is current |
| `adapter` | `document` | `spec` splits a page in a spec layout into numbered sections and steps (see [Documents](#documents)); without it every page is a generic document |
| `aliases` | `document`, `guidance` | Names people write, such as `OIDC Core` |
| `scope` | `guidance` | `paths`, `languages` and `imports` for every rule with no scope of its own |
| `rules."<n>"` | `guidance` | A scope for rule `<n>`, which wins over the rule's own comment |
| `obsoleted_by`, `updated_by` | `document` | Hand-written relations to later documents |
| `use`, `license` | all | Read only under the [license policy](#opt-in-to-the-license-policy) |

### Errors

- Unknown keys are errors, and every error names the source and the field.
- A source's `use` and `license` are read only under the license policy;
  without it, a manifest that sets either is refused.

### Documents

A `document` source can be any page. How it is split depends on `adapter`
and the page:

| Page | Split into | Cited |
| --- | --- | --- |
| `adapter = "spec"`, page in a spec layout (an RFC on rfc-editor.org, an OpenID spec) | Numbered sections and steps | By section; `requirements`, `diff` and the written spec forms (`RFC 6749 §4.1`, an alias, a Markdown link to a spec section) work on it |
| `adapter = "spec"`, page in no spec layout | Its own headings | By lines of its text, `name@sha256:<12 hex>#L3-L9` |
| No adapter | Its own headings | By lines of its text, as above |

A page that isn't a spec is read by its type:

- HTML is rendered to text first.
- A URL ending `.md` or `.markdown` is read as Markdown.
- Anything else is plain text in 60-line windows.

`codecite index` names:

- each page with the adapter that is in no spec layout;
- each page it stored as a spec whose source has lost the adapter, as a
  manifest written before the key existed has. Add `adapter = "spec"` to
  keep its sections.

Repository files split the same way where they can:

- A repository's Markdown and HTML files split at their headings too.
- C (`.c`, `.h`) and Java (`.java`) are split at recognized definitions,
  with windows for uncovered lines.
- `.h` is treated as C, not C++; Java overloads are not resolved through a
  build.

### Pin a document

To pin a new or changed document, leave a placeholder hash and print the
hash each URL serves now:

```sh
codecite index mywork --print-hashes
```

## Set a source's roles

Every file has a role: `source`, `test`, `example` or `docs`. Results,
`grep`, `def` and `refs` show it, and search weighs a match by it:

| Role | Search weight | By default, from the path |
| --- | --- | --- |
| `source` | 1 | Anything else |
| `docs` | 0.8 | Markdown, reStructuredText, AsciiDoc and plain text |
| `example` | 0.6 | Files under an `example`, `examples`, `sample`, `samples`, `demo` or `demos` directory |
| `test` | 0.4 | Files under a `test`, `tests`, `__tests__`, `testdata` or `conformance` directory, and names such as `test_x.py`, `x_test.go`, `x.spec.ts` and `XTests.cs` |

The weight is the share of the same match in source: a match in a test
ranks at 0.4 of it.

Search also gives the role `test` to tests written inside a file of another
role, whatever the path and the globs below say: a Rust `#[cfg(test)]`
module or `#[test]` function (and `#[tokio::test]`, `#[rstest]` and the
like), a Java method annotated `@Test` or `@ParameterizedTest`, a C# method
or class with a test attribute such as `[Fact]`, `[Test]` or `[TestClass]`.
`grep`, `def` and `refs` show the file's role.

Only what is written in the file counts. A Rust module declared with
`#[cfg(test)] mod tests;` has its body in another file, `tests.rs` or
`tests/mod.rs`, and that file's role comes from its path like any other's:
`tests/mod.rs` is a test, and `tests.rs` is source unless a `test` glob below
names it, such as `"**/tests.rs"`.

A repository with other conventions says so under `[source.roles]`:

```toml
[[source]]
url = "https://github.com/acme/app.git"
commit = "<40-character SHA>"

[source.roles]
test = ["spec/**", "**/*_spec.rb"]
example = ["playground/**"]
docs = []
```

- A list that is given replaces that role's convention for this source:
  here `spec/` and `*_spec.rb` files are tests, and `tests/` no longer is.
- An empty list means no file has the role: here a README ranks as source.
- A role left out keeps its convention.
- A test wins over an example, and both over docs; everything else is
  source.
- Globs match paths from the top of the source, as `include` does: `*` stays
  in one directory and `**` crosses them.
- A glob that doesn't compile stops the run, naming the source and the role
  (`roles.test`).
- Changing or removing `roles` takes effect on the next `codecite index`,
  for every file in the source, changed or not.
- A `document` or `guidance` source has no `roles`.

## Opt in to the license policy

Most corpora need no licensing: your own repositories, a team's code, public
specs read for research. A corpus that does opts in under `[policy]`, and
only then does a source's `use` or `license` mean anything:

```toml
name = "mywork"

[policy]
license = true

[[source]]
name = "lib"
url = "https://github.com/acme/lib"
commit = "<40-character SHA>"
license = "MIT"        # an SPDX expression, or a name such as "IETF Trust"
use = "adapt"          # adapt, approach_only, quote or excluded

[[source]]
name = "secrets"
kind = "local"
path = "~/repos/secrets"
use = "excluded"       # never indexed
```

| Field | Sources | Meaning |
| --- | --- | --- |
| `license` (`[policy]`) | | `true` opts the manifest in; left out or `false`, a source that sets `use` or `license` is refused |
| `use` | all | `adapt`, `approach_only`, `quote` or `excluded` |
| `license` | all | The license, as people write it: an SPDX expression such as `MIT OR Apache-2.0`, or a name such as `IETF Trust` |

### What the policy does

The policy acts only when a manifest is indexed or added to. Nothing is
stored, and no result, `--json` field or MCP field carries a license or an
instruction from it.

| `use` | Effect |
| --- | --- |
| `excluded` | Not indexed (details below) |
| `adapt` | Refused with a license that keeps code from being adapted (details below) |
| `approach_only`, `quote` | Recorded for whoever reads the manifest; codecite doesn't act on them |

**`excluded`:**

- `codecite index` lists each such source as
  `source <name> not indexed: excluded by the manifest's policy`.
- A source is excluded by its `kind` and `name`. So excluding one version of
  a document skips every version with that name, and a source of another
  kind with the same name is still indexed.
- An `excluded` source with no `name` is refused.

**`adapt`** is refused when `license` is an SPDX expression that can't be
met without a copyleft or source-available license (GPL, AGPL, LGPL, MPL,
EPL, CDDL, SSPL, BUSL and the like):

```text
source `lib`: `use` is "adapt", but `license` "MIT AND GPL-3.0-only" needs GPL-3.0-only, which keeps code from being adapted; use "approach_only", or leave `license` out for a source you hold the rights to
```

- `MIT OR GPL-3.0-only` is fine, since MIT meets it.
- A `license` that isn't an SPDX expression is refused when any word in it
  is such a license's id, in any case (`GPL-3.0-only AND IETF Trust`,
  `gpl-3.0-only AND IETF Trust`).
- One that names none, such as `IETF Trust`, is not judged.

**`codecite add`** detects each repository's license and writes it as
`license` (see [Add repositories](#add-repositories)).

### Errors without the opt-in

Without the opt-in, a source that sets `use` or `license` stops the run.
One error names every such source, by `name`, else `url` or `path`, else
its place (`#3`):

```text
sources `lib`, `/src/app`: `use` and `license` need `[policy] license = true` in the manifest, or remove them
```

An unknown key under `[policy]`, such as `licence`, is refused too, as is
an unknown `use`, which names its source.

## Add repositories

```sh
codecite add mywork https://github.com/panva/openid-client https://github.com/panva/jose
codecite add mywork https://github.com/me/tool --manifest ~/m.toml
```

`add` appends each URL to the manifest as a git source:

- pinned at the commit the remote's default branch points to now;
- creating the manifest when it doesn't exist yet;
- cloning each repository into the cache, so the next `index` run starts
  from it.

```text
added https://github.com/panva/openid-client @ 3f1c9a0b7d2e
added https://github.com/panva/jose @ 8e04d5c1a9f3
run: codecite index mywork
```

Under the [license policy](#opt-in-to-the-license-policy), `add` also reads
each repository's license file and writes the `license` it proposes:

```text
added https://github.com/panva/openid-client @ 3f1c9a0b7d2e · MIT
added https://github.com/panva/jose @ 8e04d5c1a9f3 · MIT
check each license, then run: codecite index mywork
```

- `license` is a proposal: check it before you index.
- A repository with no license file it recognises gets no `license`
  (`no license detected`).
- `add` writes no `use`.
- A URL already in the manifest is kept at its pin
  (`kept <url> @ <commit>`); to move a pin, edit its `commit`.
- The rest of the manifest, comments included, is left as it was.
- If any URL can't be reached or cloned, nothing is written.
