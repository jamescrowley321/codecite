# Check citations

Make sure a citation, or every citation in a set of files, still points at
exactly one span. The forms a citation can take are listed under
[Read](queries.md#read).

## Check a citation

`cite` checks a citation: whether it names exactly one span in the corpus,
what that text is, and why not when it doesn't. Its findings are about specs;
a code or document citation either resolves or is an error, as with `read`.

```sh
codecite cite identity "OIDC Core §3.1.3.7 step 13"
codecite cite identity "§4.3" --json
codecite cite identity "[OIDC Core §3.1.3.6](https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation)"
```

It accepts every form `read` does, and one more:

| Form | Example |
| --- | --- |
| A Markdown link, its text a citation and its target a spec URL with its anchor | `[OIDC Core §3.1.3.7](https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation)` |
| The same, with a bare section taking the URL's document | `[§3.1.3.7 step 13](https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation)` |

### A citation that resolves

It prints as `read` prints it, with its text cut to 40 lines. An older pinned
version, or a document another obsoletes, says what supersedes it:

```text
$ codecite cite identity "RFC 2616 §14.9"
rfc2616@sha256:261600000000#section-14.9
section · Cache-Control · indexed 2026-10-20T22:56:30Z
superseded by rfc9110
…
```

### A citation that doesn't

It is still a successful check, exiting 0, with its findings and the pinned
citations it could have meant:

```text
$ codecite cite identity "[OIDC Core §3.1.3.6](https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation)"
unresolved
anchor_label_mismatch: OIDC Core §3.1.3.6 is openid-connect-core-1_0@sha256:4d016752a645#section-3.1.3.6, but https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation is openid-connect-core-1_0@sha256:4d016752a645#section-3.1.3.7
candidates:
  openid-connect-core-1_0@sha256:4d016752a645#section-3.1.3.6
  openid-connect-core-1_0@sha256:4d016752a645#section-3.1.3.7
```

| Finding | Means |
| --- | --- |
| `no_such_section` | The document has no such section |
| `no_such_step` | The section has no such step |
| `anchor_label_mismatch` | A link whose anchor is another section than its text |
| `ambiguous_document` | A bare § that is not in exactly one current document |

Anything else wrong is an error that exits non-zero, as `read`'s are: text
that is no citation, a malformed one, an unknown document, version, file or
anchor, lines past the end, and a stale index.

### JSON

`--json` prints the result as one compact JSON object, here for
`"RFC 9449 §4.3 step 99"`:

```json
{"candidates":["rfc9449@sha256:2d8657f07291#section-4.3/step-12","rfc9449@sha256:2d8657f07291#section-4.3/step-11","rfc9449@sha256:2d8657f07291#section-4.3/step-10","rfc9449@sha256:2d8657f07291#section-4.3/step-9","rfc9449@sha256:2d8657f07291#section-4.3/step-8"],"findings":[{"candidates":["rfc9449@sha256:2d8657f07291#section-4.3/step-12","rfc9449@sha256:2d8657f07291#section-4.3/step-11","rfc9449@sha256:2d8657f07291#section-4.3/step-10","rfc9449@sha256:2d8657f07291#section-4.3/step-9","rfc9449@sha256:2d8657f07291#section-4.3/step-8"],"section":"rfc9449@sha256:2d8657f07291#section-4.3","step":99,"type":"no_such_step"}],"resolved":false}
```

## Check every citation in CI

`cite check` finds the citations written in files and checks each one as
`cite` does, so a build fails when a citation in your code or docs stops
resolving against the pinned corpus:

```sh
codecite cite check mywork                     # every file under .
codecite cite check mywork src docs README.md
git ls-files -z '*.md' | codecite cite check mywork --files0-from -
```

### Naming the files

- `--files0-from <file>` reads the paths NUL-separated from a file, or from
  stdin with `-`, as `git ls-files -z` prints them. Each is checked as if
  named, and an empty list checks no files.
- Prefer it to `xargs`, which may split a long list into several runs
  (several JSON objects, one summary each) and turns exit 1 and 2 into 123.
- Directories are walked without following links or reading hidden entries
  (`.git`, `.github`). Name a hidden directory to check it, or pass the files
  `git ls-files` lists to leave out what git ignores.
- Files in a walked directory over 1 MiB, not UTF-8 or holding a NUL byte
  are skipped and counted in the summary
  (`; 3 files skipped (1 over 1 MiB, 2 holding a NUL byte)`).
- A file named on the command line (or listed by `--files0-from`) that is
  one of those is an error, even when a directory named beside it holds it.
- A file named twice, or inside a directory also named, is read once.
- Flags go after `check`: `codecite cite --json check …` reads `check` as a
  corpus.
- A corpus named `check` is checked one citation at a time with
  `codecite cite -- check <citation>`.

### What it finds

| Found | Example |
| --- | --- |
| The canonical citations codecite prints | `repo@sha:path#L10-L42`, `doc@sha256:<12 hex>#L3-L9`, a heading's `#anchor`, `doc@sha256:<12 hex>#section-4.3/step-2` |
| Markdown links whose text cites a `§` and whose target is a URL with an anchor | `[OIDC Core §3.1.3.7](https://…#IDTokenValidation)` |

Not found:

- A commit pin without its `:path`, so a pip VCS pin
  (`pkg @ git+https://github.com/o/r@0123abc#egg=pkg`) is not taken for a
  citation.
- A link whose text is a citation without a fragment
  (`[app@0123456:README.md](https://…#install)`), since a path stops before
  a Markdown link's `](`. A citation in the link's target is still found.
- Spec citations written in running text, such as `RFC 9449 §4.3`. Check
  those one at a time with `cite`.

### Failures and exit codes

A citation fails when:

- it doesn't resolve;
- `read` refuses it (an unknown source, version, file or anchor, lines past
  the end, a malformed citation);
- what it names is superseded. `--allow-superseded` lets a citation of an
  older version pass, for a project that cites the version it implements.

Each failure is one line, an unresolved citation's candidates under it:

```text
$ codecite cite check identity docs
docs/notes.md:4:7: identity-model@9458d60:rust/src/dpop/proof.rs#L207-L212 · unknown_version: `identity-model` is not indexed at 9458d60; indexed: identity-model@d8c3293278bcfef33a8a3526e275c8c060d0d17e
docs/notes.md:9:1: openid-connect-backchannel-1_0@sha256:02343424f9e5#section-2.4 · superseded by openid-connect-backchannel-1_0@sha256:3b5c933d5269
docs/notes.md:12:5: rfc9449@sha256:2d8657f07291#section-4.9 · no_such_section: rfc9449@sha256:2d8657f07291 has no section 4.9
  rfc9449@sha256:2d8657f07291#section-4.3
  rfc9449@sha256:2d8657f07291#section-5
12 citations in 3 files: 3 failed
```

| Exit | When |
| --- | --- |
| 0 | Every citation holds up |
| 1 | A citation failed |
| 2 | The check can't be made at all: a stale index, an unknown corpus, a path that is missing, unreadable or not text |

So CI can tell broken citations from a checker that never ran.

- A stale index stops the check unless `--allow-stale`; in CI, index the
  corpus in the same job first.
- A path that starts with whitespace or `:` is printed `./<path>`, and
  control characters in paths are escaped on stdout and stderr alike, so a
  file name can't start a line CI reads as a workflow command.

### JSON output

`--json` prints one object,
`{"files", "citations", "failed", "problems", "skipped"}`:

- each skipped file with `path` and `reason` (`over_1_mib`, `not_utf8` or
  `nul_byte`);
- each problem with `path`, `line`, `column`, `citation` and `problem`:

| `problem` | Also carries |
| --- | --- |
| `unresolved` | `findings` and `candidates` |
| `refused` | The error's `kind`, `message` and `candidates` |
| `superseded` | `resolved` and `superseded_by` |
