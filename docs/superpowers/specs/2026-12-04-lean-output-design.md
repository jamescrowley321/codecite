# Lean core output, with licensing moved to an opt-in policy crate

## Intent

codecite is for precision. An agent analyses and plans from what the corpus
actually says, not from inference or training data, and so reworks less.
Today every answer spends space on licensing and index time:

- a license class and an `indexed` timestamp in each header;
- an `instruction:` line on `approach_only` corpora;
- `license_class`, `instruction` and `indexed_at` in every `--json` and MCP
  result.

The core also detects licenses while indexing and joins the license class
into every query.

Licensing was added by an agent, not asked for. It made the core more
complicated and pulled work away from it. Research corpora such as IETF
RFCs, the owner's own repositories and a company's own repositories don't
need it. `docs/design.md` already calls license compliance "a layer above
codecite", and the code never followed that.

So the output is lean by construction: result types stop carrying what
doesn't make an answer exact. There is no step that strips fields after
the fact. Licensing moves out of the core into a crate that runs only
when a manifest asks for it. Nobody but the owner uses codecite yet, so
nothing has to stay compatible. Keep it simple.

## Goals

- **No license in the core.**
  - `codecite-core` has no license columns, fields, instructions or joins.
  - `codecite-index` neither detects licenses nor reads `use` or
    `license`.
- **No `indexed_at` on results.** A corpus has one index time; it isn't a
  property of each hit. It leaves every result type, and with it every
  `--json` and MCP result.
- **`--verbose` on the CLI text, and nothing else.** On the query
  commands, it prints:
  - the corpus's index time once in the header, from `Store::freshness()`;
  - the role on every `def` row;
  - `read`'s kind line.

  `--json` and MCP have no verbose mode.
- **Every precision signal stays:**
  - pinned citations, with the commit abbreviated in the text as today;
  - line ranges;
  - kind, symbol and section title;
  - `ambiguous`, and every candidate;
  - `dirty` and `older version pinned`;
  - `stale_reason`, freshness errors and every typed error with its
    candidates;
  - snippets, `read` text and truncation marks.
- **An opt-in `codecite-policy` crate.** When a manifest sets
  `[policy] license = true`, the crate:
  - reads each source's `use` and `license`;
  - refuses `adapt` for a license that forbids it;
  - tells indexing which sources are `excluded`;
  - gives `codecite add` its license detection.

  It stores nothing, and answers carry nothing from it.
- **Measured.**
  - The cli-vs-rg harness shows output bytes per call (`median bytes`,
    which stands in for tokens) before and after.
  - The retrieval and history benchmarks show identical recall, because
    ranking doesn't change.

## Non-goals

- Policies other than licensing, and any policy output in answers or at
  session start.
- Any change to ranking, snippet sizes, limits or citation forms.
- The README and landing-page reframe around precision, which is a
  separate PR, and the precision benchmark, which is the next project.

## Anti-goals

- Output that is shorter but less exact.
- A policy that costs anything when it's off.
- Machinery for its own sake: no trait or pass that strips fields, no
  verbose mode in JSON or MCP, no policy table.

## Approaches

- **A. Remove the fields from the types, and put licensing in a crate
  above the core.** *Picked.* The output is lean because the data is.
  This is the least code.
- **B. Keep the fields, and clear them before output unless verbose.**
  Rejected by the owner: "I don't want a Lean step. That should be
  default. KISS it."
- **C. Keep licensing in the core, hidden unless opted in.** Rejected: the
  core keeps all the complexity.

## Design

### Output

| Command | Default | `--verbose` adds |
| --- | --- | --- |
| `search` | `<n> results`; one line per hit: citation · kind symbol · marks · snippet line | ` · indexed <time>` on the header |
| `grep` | `<n> matches`; `citation: text` per line | the same |
| `def` | `<n> definitions of <sym>[ · ambiguous]`; the role on a row only when the rows' roles differ | the same, and the role on every row |
| `read` | the citation line, then the text | the `<kind> · indexed <time>` line |
| `refs`, `graph` | header and rows without license or time | ` · indexed <time>` on the header |
| `cite`, `context`, `requirements`, `diff` | no license, time or instruction lines | ` · indexed <time>` where a header prints |
| `--json`, MCP | results without `license_class`, `instruction` or `indexed_at` | no verbose mode |

`corpora` and `index` keep their output, less any license. `corpora`
still reports each corpus's index time and age, because there the corpus
is the subject.

### The opt-in

```toml
[policy]
license = true
```

- Without it, a manifest that sets `use` or `license` on a source is
  refused. The message names the table.
- With it, behaviour matches today's index-time rules: `excluded` sources
  are skipped, `adapt` is refused for a license that forbids it, and
  `codecite add` writes the detected `license`.

### Crate boundaries

- `codecite-policy` depends on nothing in the workspace. It holds what
  moves out of `codecite-index`:
  - `license.rs` (detection and `forbids_adapting`);
  - `LicenseClass`;
  - the manifest's license checks.
- `codecite-index` ignores the `use`, `license` and `[policy]` keys when
  it parses a manifest. It takes the `(kind, name)` pairs of the sources
  to skip and an optional detection function for `add`, and doesn't
  depend on `codecite-policy`.
- `codecite` (the CLI) depends on `codecite-policy`. It reads the policy
  from the manifest text and passes those two inputs in.
- `codecite-mcp` and `codecite/src/hook.rs` don't depend on it.

### Schema

Migration 0019 rebuilds `source` without `license_spdx` and
`license_class`, with `read_compatible: true`: no query reads the dropped
columns, so a file that still has them reads the same. `source.indexed_at` stays:
it feeds freshness.

## Delivery, in order (two PRs, sequential)

1. **Licensing out (#396).** The policy crate, the index and CLI wiring,
   the migration, and the removal of every license field and instruction
   from the core. The repo's manifests and the scripts that generate them
   drop `use` and `license`; the frozen replay tasks are left alone. Then
   the docs, the docs examples and a recall check.
2. **`indexed_at` off results, and `--verbose` (#395).** Remove the field
   from the result types, add `--verbose` to the CLI text, and add the
   `def` role rule and `read`'s kind line. Then the docs, the docs
   examples, and cli-vs-rg bytes before (main before PR 1) and after.

## Designer's calls (check these)

- `def` shows the role only when the rows differ. A lone `source` says
  nothing, but source against test matters for precision.
- The opt-in is `[policy] license = true`. A `use` or `license` without it
  is an error rather than being silently ignored.
- The instruction constants (`APPROACH_ONLY_INSTRUCTION`,
  `QUOTE_INSTRUCTION`, `QUOTE_TRUNCATED_INSTRUCTION`) are deleted, not
  moved: nothing prints them any more.
- `index_corpus` takes the set of source names to skip, and `add_sources`
  takes an optional detection function. They are data, not traits.
