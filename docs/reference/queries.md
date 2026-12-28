# Queries

Every command that reads a corpus: `search`, `grep`, `read`, `def`, `refs`,
`graph`, and `codegraph` for a CodeGraph index. Spec-only commands are on
[Specs](../specs.md).

## Leave the corpus out

Inside a repository you have indexed, leave the corpus out:

```sh
cd ~/repos/myservice/src
codecite search "verify proof"
codecite def validate
codecite read "myservice@9458d60:src/dpop/proof.rs#L207-L212"
```

`search`, `grep`, `def`, `read`, `refs`, `graph callers|callees` and
`context` find the corpus from the current directory: the one whose local
source holds it, as `codecite corpora --for .` lists them.

| Corpora holding the directory | What happens |
| --- | --- |
| None | The command stops and says to run `codecite index` there or name a corpus |
| One | It is used |
| Several | The command lists them and asks you to name one |

Naming the corpus first always works, from anywhere.

How the positionals are read:

- `def`, `read`, `refs`, `graph` and `context` take one query word, so two
  positionals are a corpus and the query.
- `search` and `grep` join their words into one query
  (`codecite search verify proof` searches `verify proof`), unless the first
  word names a corpus that exists, which is then the corpus. Quote a query
  whose first word is a corpus name, or name the corpus too.
- A first word that could be a corpus name but names none joins the query
  with a note on stderr, so a misspelt corpus, or one not indexed yet, never
  silently searches the directory's corpus instead. Outside every corpus the
  command stops, saying the word is not a corpus and listing the ones that
  exist.
- A corpus file that can't be read is named in the error when no corpus
  matches the directory, and in a note when one does.

## Search

```sh
codecite search identity "DPoP proof jti replay"
codecite search identity "verify proof" --language rust --limit 5
codecite search identity "nonce" --path "py/src/*" --json
codecite search identity "nonce" --path "py/src/*" --path "rust/src/*" --exclude "*gen/*" --no-tests
codecite search identity "token_type_hint" --only spec
```

### Matching and ranking

- A query matches identifiers however they are written: `validate token`
  finds `validateToken`, `validate_token` and `validate-token`.
- Results rank by BM25, weighting symbol names over paths over body text.
- `--limit` is how many results print: 5 when left out, or the corpus's cap
  when that is under 5. The most it takes is the
  corpus's `max_results`: 50 unless the manifest sets it, from 1 to 500
  (see [Set the most results per call](manifest.md#set-the-most-results-per-call)).
  A larger `--limit` is lowered to that cap, and the header says so (see
  [Search output](#search-output)). A `--limit` of 0, or one that is no
  number, is an error.
- `--path` takes a glob in which `*` matches any run of characters, `/`
  included, `?` one character and `[...]` a class. It has no `{a,b}`
  alternatives: such a glob is refused with an error (`bad_path`), since it
  would match nothing. `[{]` matches a literal brace.
- `--path` can be repeated, 32 times at most: a file passes when any of the
  globs matches, so three files take one call, not three. One `--path`
  runs the query it always did.
- `--exclude <glob>` leaves out files whose path matches the glob, written
  as `--path`'s is and repeated the same way, 32 at most. With `--path`, a
  file must match one `--path` and no `--exclude`. It is the same option
  [`grep` has](#grep).
- `--no-tests` leaves out test code: files whose role is `test`, and the
  tests written inside other files, such as a Rust `#[test]` function or
  anything under `#[cfg(test)]` (the chunks search already ranks as tests).
  A corpus indexed before codecite marked those leaves out only the test
  files, until `codecite index` runs again.
- None of the three changes the ranking of what is left: a result that
  passes has the score and the place among the others it had without them.
- A chunk's score triples when a word of the query, or the whole query, is
  its symbol's name, when at most 3 definitions share that name. Java
  same-name methods, including constructors, count with their enclosing
  class.
- Code, prose and specs are ranked together, in one score order, so a spec
  section comes above a code chunk only when it scores higher. `--only spec`
  or `--only code` keeps one kind and leaves the order as it is.
- Spec results come from each document's current version. One whose
  document also has an older version pinned carries
  `· older version pinned` on its line, and its JSON lists them in
  `older_versions` (see
  [Diff a spec's versions](../specs.md#diff-a-specs-versions)).

How a query becomes ranked results:

```mermaid
flowchart TD
  q["query text"] --> terms["terms, split as the index splits them<br/>validateToken → validate, token, validatetoken"]
  terms --> fts["FTS5 match on any term, current sources,<br/>--language, --path and --only filters"]
  fts --> bm25["bm25 with column weights<br/>symbol 10 · path 5 · text 1"]
  bm25 --> role["× the role weight: the document's, or test<br/>for a test inside a source file<br/>source and spec 1 · docs 0.8<br/>examples 0.6 · tests 0.4"]
  q --> names["names: each word, and<br/>all the words run together"]
  names --> few{"shared by 1 to 3<br/>definitions?"}
  few -- yes --> boost["× 3 for chunks of that symbol"]
  role --> boost
  boost --> top["best --limit first, ties ordered by citation<br/>→ one cited line per result"]
```

### Search output

```text
2 results · indexed 2026-10-20T22:56:30Z
rfc9449@sha256:2d8657f07291#section-11.1 · section · 11.1. DPoP Proof Replay
rfc9449@sha256:2d8657f07291#section-4.3/step-2 · step · Check that the jti has not been used before.
```

- **Header:** how many results there are, or `no results` when no chunk
  holds a word of the query. On a corpus with embeddings, results can come
  from meaning alone: see [With embeddings](#with-embeddings).
- **When the limit cut the list,** the header ends
  `· more left out; --limit prints up to 50`: at least one more result
  ranks below the last one printed, and 50 is the corpus's `max_results`.
  When the list is already that long it ends
  `· more left out; one call prints at most 50`. A header without it lists
  every result.
- **When `--limit` was over the corpus's `max_results`,** the call prints
  that many and the header says
  `· --limit lowered to 50, the most one call prints`, then `· more left out`
  when the list was cut there. The JSON carries `"limit_lowered_to": 50`.
- **When `--path` and `--exclude` keep no indexed file,** the header says
  so, naming the options that were given:
  `no results · --path matches no indexed file, so nothing was searched`,
  `· --exclude leaves out every indexed file, …` or
  `· --path and --exclude keep no indexed file, …`.
  The JSON carries `"path_keeps_no_file": true`. The globs are wrong for
  this corpus, which is not the same as no result in files that exist: `*`
  matches `/` too, and the whole path must match. `--no-tests` plays no
  part in it: a path that holds only tests is a plain `no results`. Both
  JSON fields are left out when they have nothing to say.
- **There is no total.** `grep` counts the lines that match, and a ranked
  list has no count that means as much: a chunk matches when it holds any
  word of the query, so most of a total would be the commonest word's
  chunks, and on a corpus with embeddings every chunk is a candidate. The
  header says only that the list goes on. To see further down, raise
  `--limit`; to see less noise, add a word or a `--path`.
- **One line per result,** best first: its citation, then its kind
  (`function`, `class`, `variable`, `type_alias`, `section`, `step` or
  `window`) and symbol, or a heading's title, then the first line of its
  text.
- **`· dirty`** marks a result from a file that differed from `HEAD` when it
  was indexed, so its commit alone doesn't hold that text. The JSON says
  `"dirty": true`. `grep`, `read`, `def` and `refs` mark theirs too.
- **`--json`** prints `{"results", "more"}`. Each result adds its score,
  and a heading section's `title` and `anchor`, which `read` takes in place
  of the lines. `more` is `true` when the limit cut the list, as the header
  says, and `false` when `results` holds every result.
- **Index time:** when the results share one, the header gives it once;
  otherwise each line carries its own, before the text:

```text
2 results
rfc9449@sha256:2d8657f07291#section-4.3/step-2 · step · indexed 2026-10-20T22:56:30Z · Check that the jti has not been used before.
app@0123456789ab:src/dpop.rs#L40-L58 · function check_jti · indexed 2026-10-20T22:56:30Z · pub fn check_jti(&self, jti: &str) -> bool {
```

To search a spec, see [Specs](../specs.md#search-a-spec-in-its-own-terms).

### With embeddings

A corpus [embedded](indexing.md#embed-the-chunks) with the model this
codecite embeds with is searched the way its `retrieval` says.

| `retrieval` | Results | Score |
| --- | --- | --- |
| `dense` | The dense ranking below alone; a chunk without a vector is not in it | `1/(60 + its dense rank)` |
| `hybrid` | The BM25 and dense rankings below, fused | `1/(60 + its BM25 rank) + 0.5/(60 + its dense rank)` |

The two rankings:

- **BM25:** the first 50 results in the order above, role weights and name
  boosts applied.
- **Dense:** the 200 current chunks whose vectors are nearest the query's,
  by dot product, among those `--language`, `--path` and `--only` keep.
  The query is embedded with the model's query prefix.

How `hybrid` fuses them:

- Ranks are counted from 1; a ranking a chunk isn't in adds nothing.
- The best `--limit` come first. A `--limit` above 50 widens BM25's
  shortlist to as many, and one above 200 widens the dense shortlist to as
  many, so a corpus with a raised `max_results` still gets what it asks
  for.
- A chunk without a vector still ranks by its BM25 share, and one BM25
  doesn't match can come from the dense side alone.
- The score `--json` prints is the fused one, at most 1.5/61 (about 0.025),
  not BM25's.
- The same weights hold for every corpus and language.

Each chunk names its vector by the hash an index run that embeds stores on
it, so search reads no chunk text for the dense side. A chunk in a corpus
embedded before codecite stored that hash has no dense rank until the next
run that embeds, which stores it without embedding the text again;
`--if-stale` counts such a corpus stale.

#### When search stays BM25

Search is BM25 alone, as above, whatever the corpus's `retrieval`, when:

- the corpus records no model or another one (`bm25`, or embedded by
  another model);
- it holds no vectors for the model;
- codecite was built without the `embeddings` feature.

A corpus with vectors never makes search fail. Only when it will use the
vectors does search load the model, once per process; the MCP server loads
it on the first such search and keeps it. A model that can't be loaded
leaves search to BM25 and says so on stderr:

```text
codecite: loading the embedding model from /home/me/.cache/codecite/models: ...; searching by BM25 alone
```

## Grep

`grep` finds the lines that match a regular expression, or exact text, in
everything the corpus indexed: the literal strings `search` is weak at, such
as a claim name, an error message, a header name or a parameter pattern.

```sh
codecite grep identity '"jti"' --fixed
codecite grep identity 'token_type_hint=\w+'
codecite grep identity 'invalid_dpop_proof' -i --only spec
codecite grep identity '^pub fn ' --language rust --path 'rust/src/*' --limit 20 --json
codecite grep identity 'jti' --exclude '*tests/*' --exclude '*_test.go'
codecite grep identity 'jti' --path 'rust/src/*' --path 'py/src/*' --no-tests
```

| Option | Effect |
| --- | --- |
| (pattern) | [`regex` crate syntax](https://docs.rs/regex/latest/regex/#syntax), matched against one line at a time, so `^` and `$` are a line's ends |
| `--fixed` (`-F`) | Reads the pattern as exact text |
| `--ignore-case` (`-i`) | Matches any case |
| `--language`, `--path`, `--only`, `--limit` | As for `search`; `--path` repeats there too |
| `--exclude <glob>` | Leaves out files whose path matches the glob. Repeat it to leave out more |
| `--no-tests` | Leaves out test files, and the lines of tests written inside other files |

`--exclude` is for a corpus where one kind of file fills the page, such as
tests that repeat every term. Filtering the output afterwards
(`| grep -v tests/`) can't do the same: it only sees the matches that were
printed.

- The glob is written as `--path`'s is: `*` matches any run of characters,
  `/` included, case matters and the whole path must match. So `tests/*` is
  the `tests` directory at the top, and `*tests/*` is one at any depth
  (and any directory whose name ends in `tests`).
- With `--path`, a file must match one `--path` and no `--exclude`.
- One call takes at most 32 of them, and at most 32 `--path` globs. Cover
  several paths with one glob where you can.
- The header's total and the JSON's `total` count only the files both
  filters keep.
- Leaving out every file is not an error. It prints
  `no matches · --exclude leaves out every indexed file, so nothing was searched`
  (see [Grep output](#grep-output)).

`--no-tests` is for the tests a path can't name: on a Rust crate half the
matches can be lines inside `mod tests` of the file that holds the code.

- It leaves out the files whose role is `test`, and in every other file
  the lines of the chunks the index marks as test code (see
  [Matching and ranking](#matching-and-ranking)). A line that is in no
  such chunk is kept.
- The total counts only the lines that are left.
- It costs one lookup of a file's test chunks per file scanned, and
  nothing on a grep without it.
- A corpus indexed before codecite marked those chunks leaves out only the
  test files, until `codecite index` runs again.

### Grep output

```text
$ codecite grep identity invalid_dpop_proof -i --only spec --limit 3
3 matches · indexed 2026-10-20T22:56:30Z
rfc9449@sha256:2d8657f07291#section-5: The DPoP HTTP header field MUST contain a valid DPoP proof JWT. If the DPoP proof is invalid, the authorization server i…
rfc9449@sha256:2d8657f07291#section-7.1: - An error parameter ([RFC6750], Section 3) SHOULD be included to indicate the reason why the request was declined, if t…
rfc9449@sha256:2d8657f07291#section-12.2: invalid_dpop_proof
```

- **Header:** how many matches are printed, or `no matches`, with the index
  time when every match shares it, as search's does.
- **When matches were left out,** the header gives the total and ends with
  what to do. The count reads `3 matches of 12`, and the header ends
  `· 9 left out; --limit 12 prints them all`, or, when the total is over the
  corpus's `max_results`,
  `· 97 left out; one call prints at most 50, so run rg in the checkout for every match`.
  A header with no `of` lists every match.
- **When `--limit` was over the corpus's `max_results`,** the call prints
  that many and the header says so before any count of what was left out:
  `50 matches of 147 · indexed … · --limit lowered to 50, the most one call prints · 97 left out; run rg in the checkout for every match`.
  The JSON carries `"limit_lowered_to": 50`.
- **When `--path` and `--exclude` keep no indexed file,** the header says
  so, naming the options that were given:
  `no matches · --path matches no indexed file, so nothing was searched`,
  `· --exclude leaves out every indexed file, …` or
  `· --path and --exclude keep no indexed file, …`.
  The JSON carries `"path_keeps_no_file": true`. A plain `no matches`
  means files were searched and no line matched; this one means the globs
  are wrong for the corpus. It looks only at the paths, across every
  source: a glob that some file matches, in a language `--language` leaves
  out, is a plain `no matches`. The check runs only when nothing matched,
  so a grep that finds a line pays nothing for it.
- **On a large corpus the total is a lower bound.** Counting goes on for
  32 MiB of text past the last match printed and then stops, because a full
  scan of a large corpus takes seconds. The header then reads
  `3 matches of at least 1203`. When that lower bound still fits in one call,
  the header ends `try --limit 50, then rg in the checkout for every match`.
- **One line per match,** `citation: text`, as `rg` prints
  `path:line:text`:
  - a code or document line cites itself (`repo@sha:path#L12`,
    `notes@sha256:1a2b3c4d5e6f#L12`);
  - a spec line cites the step or section that holds it, so `read` turns
    any match back into its text.
- **Order:** index order, unscored: each source in the manifest's order, its
  files by path, then lines. So a grep over code and specs lists code first
  when the manifest does; `--only spec` keeps specs. The cut follows this
  order, not relevance, so the lines that matter can be the ones left out.
- **JSON:** `{"matches": [...], "total": 12, "total_is_lower_bound": false}`.
  `total` counts every matching line, those in `matches` included, and
  `total_is_lower_bound` is true when counting stopped early. Lines were
  left out when `total` is larger than `matches` is long, or
  `total_is_lower_bound` is true. `limit_lowered_to` and
  `path_keeps_no_file` are added only when they have something to say.

### Getting every match

codecite lists at most the corpus's `max_results` matches in one call (50
unless the manifest raises it, to 500 at most), and has no paging.

- When the total fits, pass it as `--limit`.
- When it doesn't, narrow the grep with `--path`, `--exclude`, `--no-tests`,
  `--language` or `--only` until each call's header shows no total.
- Otherwise codecite can't give the full list: run `rg` (or `git grep`) in
  the checkout, which prints every matching line. A hook never blocks or
  rewrites that call.

### Errors and limits

- A `--limit` above the corpus's `max_results` is lowered to it, as
  `search` lowers it, and the header says so. A `--limit` of 0, or one that
  is no number, is an error.
- An invalid regex is an error that says what is wrong with it.
- A `--path` with `{a,b}` alternatives is an error, as for `search`: give
  `--path` once per alternative. So is an `--exclude` with them, which
  would otherwise leave nothing out: give `--exclude` once per path. More
  than 32 `--path` options, or 32 `--exclude` options, are the same error,
  on `search` too.
- A `--path` or `--exclude` glob longer than 1 KiB is refused the same way,
  on `search` too.
- So is an empty pattern, or one that holds a newline (`\n`), since each
  line is matched on its own.

## Read

`read` prints the exact text a citation points at and always names the pinned
version it came from.

```sh
codecite read identity "OIDC Core §3.1.3.7 step 11"
codecite read identity "RFC 9449 §4.3" --max-lines 20
codecite read identity "identity-model@9458d60:rust/src/dpop/proof.rs#L207-L212"
codecite read identity "identity-model:rust/src/dpop/proof.rs#L207-L212"
```

Lines of a file or a fetched document each start with their number in it,
right-aligned to the last number's width, then `: ` and the line as it is;
an empty line is its number and `:` alone:

```text
 98: fn check() {
 99:
100: }
```

- `sed -E 's/^ *[0-9]+: ?//'` strips the numbers. What is left is the text
  as the human form prints it: a line that starts with `instruction:` stays
  escaped (`\u{69}nstruction:`). `--json`'s `text` is the exact text.
- `--json` and the MCP tool leave `text` bare by default: they give
  `start_line`, the number of its first line, so line *n* of `text` is line
  `start_line + n - 1`.
- `--json --numbered` (the MCP tool's `numbered: true`) puts the numbers in
  `text`, in the form above with no newline after the last line, and adds
  `numbered: true` to the result. That `text` is the human form's and no
  longer an exact prefix of the file. Without `--json` the option changes
  nothing: the human form is numbered already.
- The numbers are not counted against `--max-lines` or the 64 KiB cap, and
  they agree with the truncation line: after `80 of 599 lines` from line 1,
  the last number printed is 80 and `next` starts at `#L81`.
- A spec section or step is cited whole, so its text prints bare, its JSON
  has no `start_line`, and `--numbered` leaves it as it is, with no
  `numbered` in the result.

It prints 80 lines unless `--max-lines` asks for more, 500 at most. A read
that stops early ends with one line saying what it left out:

```text
… (truncated: 80 of 599 lines; --max-lines prints up to 500; next: app@0123456789abcdef0123456789abcdef01234567:src/lib.rs#L81-L599)
```

| Part | When | `--json` field |
| --- | --- | --- |
| `80 of 599 lines` | always: the whole lines printed, of the lines cited | `lines`, `total_lines` |
| `--max-lines prints up to 500` | a larger `--max-lines` would print more | `max_lines_ceiling` |
| `next: <citation>` | one read can't print the rest: over 500 lines were cited, or the 64 KiB cap cut them | `next` |

- `next` cites the lines after the last whole one printed. Read it, and its
  own `next`, until a read is not truncated.
- When the 64 KiB cap cuts the first line, no line is whole (`0 of N lines`)
  and `next` starts at the line after it; a lone line over the cap has none.
- A spec section or step is cited whole, never by line, so it has no `next`.
- A read that isn't cut prints no such line, and its JSON has none of these
  fields.

It accepts:

| Form | Example |
| --- | --- |
| Code citation (a commit may be abbreviated) | `identity-model@9458d60:rust/src/dpop/proof.rs#L207-L212` |
| A file's lines with no commit: the commit the source is indexed at | `identity-model:rust/src/dpop/proof.rs#L207-L212` |
| Spec citation | `rfc9449@sha256:2d8657f07291#section-4.3` |
| Spec step | `openid-connect-core-1_0@sha256:4d016752a645#section-3.1.3.7/step-11` |
| Spec appendix, by its letter | `rfc8693@sha256:cad0eccfa08d#section-A.1`, `RFC 8693 §A.1`, `RFC 8693 Appendix A` |
| Written forms: the document by its name, a manifest alias or `RFC <n>`, in any case | `RFC 9449 §4.3`, `RFC9449 Section 4.3`, `OIDC Core §3.1.3.7 step 13`, `Core 3.1.3.7(13)`, `openid-connect-core-1_0 §3.1.3.7` |
| A bare section, when only one current document has it | `§3.1.3.7 step 11` |
| A spec URL with its anchor | `https://www.rfc-editor.org/rfc/rfc9449.html#section-4.3` |
| Lines of a fetched document | `notes@sha256:71aef1acbd81#L5-L7` |
| A heading, by its anchor, in a file or a fetched document | `myservice@9458d60:README.md#install-linux`, `notes@sha256:71aef1acbd81#usage` |

### Headings

A heading's anchor is its GitHub anchor (lowercase, punctuation dropped,
spaces as `-`, `-1` on a repeat) or an HTML heading's `id`. `read` answers
with the heading's lines, so the citation it prints is the canonical one:

```text
$ codecite read mywork "notes@sha256:71aef1acbd81#usage"
notes@sha256:71aef1acbd81#L5-L7
section · Usage · #usage · indexed 2026-10-30T06:00:23Z

5: ## Usage
6:
7: Run it.
```

An anchor the file or document doesn't have is an error naming the closest
ones it does.

### No commit

`<source>:<path>#L<a>-L<b>` reads the file at the commit the source is
indexed at. The citation `read` prints names that commit in full, so quote
that one: the short form reads whatever the next index run leaves.

- The source is one of the corpus's repositories: the longest of their names
  the text starts with. A name the corpus doesn't have is not this form, and
  gets the same `is not a citation` error as before.
- A path may hold `@`, `:` and `#`, as a pinned citation's may.
- It takes lines only (`#L12`, `#L10-L42`). A heading's anchor, a spec and a
  fetched document are cited with their version.
- A file or lines the source doesn't have are the pinned citation's errors,
  with its candidates.

### Older versions

Text from the current version of a document with an older version pinned
ends with a line naming it,
`older version pinned: <pinned version> (codecite diff shows what changed)`;
its JSON lists them in `older_versions`.

### No guesses

A citation that doesn't resolve to exactly one span is an error that lists the
candidates, never a guess:

```text
$ codecite read identity "§4.3"
Error: §4.3 names no document and is not in exactly one current document; name one: rfc6749@sha256:535362fa3b4c#section-4.3, rfc9449@sha256:2d8657f07291#section-4.3, …
```

The order `read` tries the forms in, and where each ends:

```mermaid
flowchart TD
  c["citation text"] --> canon{"canonical form?"}
  canon -- "repo@sha:path#L…" --> code["the file at that commit<br/>(abbreviated commit allowed)"]
  canon -- "doc@sha256:…#L… or #section-…" --> ver["that pinned document version"]
  canon -- no --> anchor{"heading anchor?<br/>…:README.md#install"}
  anchor -- yes --> heading["the heading's lines"]
  anchor -- no --> nocommit{"a source's name, then<br/>:path#L…?"}
  nocommit -- yes --> code
  nocommit -- no --> written{"written spec form?<br/>RFC 9449 §4.3, document names, manifest aliases"}
  written -- yes --> cur["the document's current version, or<br/>the one current document with that §"]
  written -- no --> nac["error: not a citation"]
  code & ver & heading & cur --> one{"exactly one span?"}
  one -- yes --> text["the text, under its<br/>canonical pinned citation"]
  one -- no --> cands["error with candidates: nearest<br/>sections, anchors or documents"]
```

## Find a definition

`def` prints where a symbol is defined, from the definitions tree-sitter found
when the corpus was indexed.

```sh
codecite def identity validate
codecite def identity Client.callback
codecite def identity DPoPProof --json
```

### Matching

- The name is matched exactly, case and all, as the code writes it.
- Only when nothing has that name, a dotted name such as `Client.callback`
  finds the `callback` defined inside `Client`.
- A name with several definitions lists them all, never one guess, and says
  it is ambiguous.
- Order: source files first, then docs, examples and tests, each by source,
  path and line, so a file's definitions come top to bottom. At most the
  corpus's `max_results` (default 50).

```text
3 definitions of callback · ambiguous · indexed 2026-10-20T22:56:30Z
app@0123456789ab:src/client.rs#L4-L6 · method callback · source · pub fn callback(&self) -> bool {
app@0123456789ab:src/server.rs#L4 · method callback · source · pub fn callback(&self) {}
app@0123456789ab:tests/callback.rs#L1-L3 · function callback · test · fn callback() {
read a body: codecite read app 'app@0123456789ab:src/client.rs#L4-L6' (any citation above reads the same way)
```

### Definition output

- One line per definition: its citation, kind, symbol and role, then the
  first line of its text.
- A header gives the index time once when the definitions share it.
- No body is printed, which keeps one call's output small however many
  definitions there are. The last line is the call that prints the first
  definition's: `read the body: codecite read <corpus> '<citation>'` for one
  definition, `read a body: … (any citation above reads the same way)` for
  several. It is left out when the citation holds a control character,
  which is printed escaped and would not read back. `--json` has no such line: each result has its `citation` and a
  `snippet` of up to 40 lines.
- `--json` prints `{"symbol", "ambiguous", "total", "results"}`. Each result
  also carries `id`, the symbol ID the graph tools take, and `providers` and
  `confidence`:

| Definition from | `providers` | `confidence` | `id` |
| --- | --- | --- | --- |
| tree-sitter alone | `["treesitter"]` | 2 | codecite's own ID |
| the source's SCIP index | `["scip", "treesitter"]` | 3 | the SCIP ID |

A name nothing defines is an error that lists the names differing from it
only in case, `_` or `-`:

```text
$ codecite def identity callBack
Error: the corpus defines no symbol `callBack`; did you mean: callback
```

## Find references and callers

`refs` and `graph` answer where a symbol is used and what calls it, from a
SCIP index: the file a precise indexer writes for a repository. codecite reads
the file; it doesn't run the indexer.

### Give a source a SCIP index

Produce one in the repository, then name it with `scip` on the source and
index again:

```sh
rust-analyzer scip .                                  # Rust: writes index.scip
scip-python index . --project-name myservice          # Python
scip-typescript index                                 # TypeScript and JavaScript
```

- The index must be of the files the source indexes: a `local` source's
  working tree, or a `git` source's pinned commit. A git source's checkout
  is cleaned on every run, so keep its index outside it.
- Paths in the index are read from the source's root.
- A file the source didn't index, and a line past the end of its file, are
  skipped and counted on the `scip` line of the index summary, so an index
  built from other files degrades instead of citing wrong lines. Rebuild it
  when the summary reports them:

```text
scip myservice: 2 documents, 6 symbols given SCIP IDs, 3 added, 24 occurrences, 13 edges
```

- A missing or unreadable index stops the run before anything is written,
  and so does one whose hash isn't its `scip_sha256`.
- Pin an index you didn't build yourself: its definitions and edges reach
  agents as exact, so a stale or altered file would mislead them.

### How SCIP data merges

- A SCIP definition takes over the tree-sitter symbol in the same file with
  the same name whose lines hold it, so `def` keeps citing the same lines
  and reports both providers.
- A definition tree-sitter doesn't chunk, such as a struct field, is a
  symbol of its own, which `refs` and `graph` find but `def` doesn't list.
- Two sources whose indexes define the same SCIP ID (two checkouts of one
  crate and version) can't both hold it:
  - a definition on a tree-sitter symbol of the same name wins over one
    only SCIP found, and otherwise the source listed first keeps it;
  - the summary's `IDs already defined by <source>` names the other;
  - the losing source's references stay but are no longer inside that
    definition.
- Since a walk from one source can reach a definition in another this way, a
  `graph` result whose definition is in another source than the asked
  symbol (its definition's, or for a symbol outside the corpus its first
  call site's) says `defined in <source>` (`defined_in` in JSON), however
  many calls away it is.
- Symbols and names holding control or invisible format characters, and
  symbols in codecite's own `codecite` scheme, are skipped.
- A reference inside a function to that same function is a call from the
  function to itself.

### List references

```sh
codecite refs mywork Client.validate
codecite graph callers mywork check --depth 3
codecite graph callees mywork login --json
```

Name a symbol as `def` does, as written or dotted, or by the SCIP ID another
result printed. `refs` lists every line that references it, source files
first, at most the corpus's `max_results` (default 50):

```text
2 references to rust-analyzer cargo app 0.1.0 client/Client#issuer. · indexed 2026-11-16T22:30:00Z
app@0123456789ab:src/client.rs#L10 · in new · write · issuer: String::new(),
app@0123456789ab:src/client.rs#L16 · in validate · read · check(token) && !self.issuer.is_empty()
```

Each line: the citation, the definition the reference is inside, what the
indexer says it does (`import`, `write`, `read`), and the line.

### Walk callers and callees

`graph callers` and `graph callees` walk the calls out to `--depth`
(default 1, at most 10), each symbol once at its nearest distance, at most
the corpus's `max_results` (default 50):

```text
3 callers of rust-analyzer cargo app 0.1.0 client/check(). within 3 calls
1 · app@0123456789ab:src/client.rs#L14-L17 · method validate · calls check at app@0123456789ab:src/client.rs#L16
2 · app@0123456789ab:src/lib.rs#L7-L11 · function login · calls validate at app@0123456789ab:src/lib.rs#L10
3 · app@0123456789ab:src/lib.rs#L13-L16 · function relogin · calls login at app@0123456789ab:src/lib.rs#L15
```

- A callee outside the corpus, such as a standard library function, is
  listed by its SCIP ID, with no citation.
- A reference inside another definition counts as a call when the source
  right after it opens an argument list (`check(`, `check::<T>(`,
  `check?.(`), to a method or to a value holding a function such as an
  arrow function.
- A function passed or assigned as a value, `handler = check`, is a
  reference, and an import is an import.
- `--min-confidence` keeps only edges at least that sure (3 exact, 2
  extracted, 1 inferred, 0 ambiguous); SCIP's are exact.

### JSON

| Command | Object | Each result |
| --- | --- | --- |
| `refs` | `{"symbol", "id", "total", "results"}` | `citation`, `enclosing`, `access`, `role`, `text`, `truncated`, `indexed_at`, `dirty`, `providers` and `confidence` |
| `graph` | `{"symbol", "id", "direction", "depth", "total", "results"}` | `id`, `name`, `kind`, `distance`, `citation`, `via`, `call_site`, `providers`, `confidence`, `indexed_at` and `defined_in` |

### Ambiguous names and missing data

- A name that several symbols the graph tools can walk from have is an error
  listing their IDs, rather than a merged answer; pass one of them.
- Parameters and type parameters never count toward a name, so a parameter
  named `check` doesn't make `check` ambiguous.
- A name that only one of them has resolves to it, even when tree-sitter has
  other definitions of it.
- A definition the index didn't name but that holds references it found,
  such as a function SCIP and tree-sitter name differently, keeps codecite's
  own ID and still answers `callees`. Nothing the index found refers to or
  calls it, so `references` and `callers` on it are `no_graph`.
- A symbol with no SCIP data at all is a `no_graph` error, never an empty
  list that would read as "nothing calls this":

```text
$ codecite refs mywork helper
Error: no SCIP index covers `helper`, so codecite has no references or calls for it; name a SCIP index with `scip` on its source in the manifest and index again
```

## Read a CodeGraph index

A repository that [CodeGraph](https://github.com/colbymchenry/codegraph)
has indexed holds its graph in `.codegraph/codegraph.db`.
`codecite codegraph` reads that file where it is, at query time:

- it copies nothing into a corpus, so `search`, `def` and `graph` are
  unchanged by it;
- it never runs CodeGraph.

```sh
codecite codegraph status
codecite codegraph schema
codecite codegraph search "token validate" --kind function --kind method
codecite codegraph callers validate_token
codecite codegraph callees 'Client::validate' --json
codecite codegraph sql 'SELECT kind, count(*) FROM edges GROUP BY kind'
```

### Finding and opening the index

- The index is looked for in `--path DIR` (default: the current directory)
  and each directory above it up to its git repository root, the first
  holding `.git`.
- With none, every subcommand says `no CodeGraph index here` and exits 1.
- The file is opened read-only (`SQLITE_OPEN_READ_ONLY`, then
  `PRAGMA query_only`), with `ATTACH` disabled.
- Its schema version, the highest in `schema_versions`, must be one codecite
  reads: 9, which CodeGraph 1.6 writes. Any other is refused, naming the
  version found and the versions supported.
- In WAL mode SQLite keeps its reader marks in `codegraph.db-shm`, as it
  does for any reader; the database file itself is never written.

### Subcommands

| Subcommand | Prints |
| --- | --- |
| `status` | The path, schema version, when the newest file was indexed, the file count and how many changed since, and nodes and edges counted by kind |
| `schema` | One line per table or view, `name(column type, ...)`, with `· virtual` on virtual tables, from SQLite itself |
| `search <QUERY>` | Symbols ranked by CodeGraph's full-text table `nodes_fts`, one line each: `<path>:<start>-<end> · <kind> <qualified name>` |
| `callers <SYMBOL>` | The symbols whose `calls` edges reach the symbol, one line each, with every call site's line and CodeGraph's confidence: `... · calls at L93 (0.65), L96 (0.65)` |
| `callees <SYMBOL>` | The symbols the symbol's `calls` edges reach, `... · called at L83 (0.70)`, after a `note:` that CodeGraph's callees are often wrong |
| `sql <STATEMENT>` | The rows of one read-only statement, tab-separated under a header of column names; `NULL` for null, `<blob N bytes>` for a blob |

```text
2 callers of function helper (src/a.py:1-3)
src/b.py:5-9 · function run · calls at L7 (0.90), L8 (0.90)
src/b.py:13-15 · method Client::run · calls at L14
```

### CodeGraph search

- Words are taken literally: FTS5 syntax isn't interpreted, and each word
  matches as a prefix.
- Symbols that match every word come first. For a question of several
  words, symbols matching any of them fill the rest, leaving out glue words
  (`how`, `the`, `for`) and adding a short stem of each word (`entries` also
  finds `entry`).
- Ranking, in order:
  1. a name or qualified name equal to the query as written;
  2. then equal in another case;
  3. then a name that starts with it;
  4. then the rest.

  Within the first three, definitions (class, interface, struct, trait,
  enum, type, function, method) come before fields, variables and
  constants. Then full-text rank, where name weighs most, then qualified
  name, signature and docstring. So `TokenManager` lists the interface and
  classes before the fields named `tokenManager`.
- `import` and `file` nodes are left out unless `--kind` asks for them;
  `--kind` repeats.

### Symbols and call sites

- **A symbol** is a CodeGraph node ID (`method:5cf3dc...`, as
  `search --json` and the ambiguity error print it), or else a qualified
  name or a name, `import` and `file` nodes aside.
- A name several symbols share is an error listing each one's ID, citation,
  kind and qualified name, never a merged answer; a name nothing has is an
  error too.
- **Call sites** on one line print once with a count, `L127 ×2 (0.70)`; a
  range of confidences, `(0.65–0.70)`, when they differ. JSON keeps every
  call with its column.
- **Callers, not callees.** `experiments/graph-reuse/` found CodeGraph's
  stored callers precise (1.00, recall 0.85) and its callees not (0.76): a
  call to `Ok` or `get` binds by bare name to an unrelated definition. Every
  `callees` answer says so, in a `note:` line and in JSON's `caveat`.
- **Freshness.** A result whose file differs from what CodeGraph recorded in
  `files` (size, or modification time to the millisecond), is gone, or isn't
  in `files`, is marked `· stale` (`"stale": true`). Run `codegraph sync` to
  catch it up; codecite doesn't.

### SQL

- `sql` runs one statement that starts with `SELECT`, `WITH`, `VALUES` or
  `EXPLAIN`, or a pragma that only reads (`PRAGMA table_info(nodes)`,
  `PRAGMA user_version`; the `pragma_*` functions work inside a `SELECT`).
- Anything else, more than one statement, or a statement SQLite reports
  isn't read-only (`sqlite3_stmt_readonly`) is refused before it runs.

### Limits and JSON

`--limit` caps `search`, `callers` and `callees` at 50 by default and `sql`
at 100 rows, at most 10000; a cut answer says so.

`--json` works on every subcommand:

| Subcommand | Object |
| --- | --- |
| `status` | `{"path", "schema_version", "files", "stale_files", "nodes", "edges", "indexed_at"}` |
| `schema` | `{"tables": [{"name", "type", "columns": [{"name", "type", "notnull", "pk"}]}]}` |
| `search` | `{"query", "results", "more"}`, each result with `id`, `kind`, `name`, `qualified_name`, `path`, `start_line`, `end_line`, `citation` and `stale` |
| `callers`, `callees` | `{"symbol", "direction", "total", "results", "more", "caveat"}`, each result a symbol as in `search` plus `calls`, each with `line`, `col` and `confidence` |
| `sql` | `{"columns", "rows", "more"}` |
