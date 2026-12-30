# How it works

codecite reads a repository once and writes what it learns into one SQLite
file. Every query opens that file read-only, prints results that each name
the exact commit, file and lines they came from, and exits. Nothing runs
between commands: no server, no watcher, no background job.

```mermaid
flowchart LR
  S[Sources:<br/>checkouts, git repos,<br/>pinned documents] --> W[Walk]
  W --> C[Chunk]
  C --> T[Text index]
  C --> Y[Symbols]
  X[SCIP index,<br/>optional] --> G[Call graph]
  Y --> G
  T & Y & G --> DB[(corpus.db)]
  DB --> Q[search · grep · read · def<br/>refs · graph · cite]
```

Below are a few terms, then one section per index: what it is, what it costs
and where it stops. How codecite does against `rg`, `git grep` and other
indexers, losses included, is on [How codecite compares](comparison.md).

## Terms

- **Corpus:** the SQLite file. It holds everything indexed from a set of
  sources.
- **Source:** one thing a corpus is built from: a checkout on this machine,
  a git repository at a named commit, a fetched document, or a team's
  written rules. A [manifest](reference/manifest.md) lists them, and one
  work tree needs [no manifest](reference/indexing.md#index-a-work-tree-without-a-manifest).
- **Pin:** what fixes a source's meaning: a commit for code, a sha256 for a
  document. The same pin gives the same answers.
- **Citation:** the address of some lines at a pin, as source, commit, path
  and lines. Every result starts with one:

  ```text
  linux@7d0a66e4bb90:fs/read_write.c#L552-L581
  ```

  It names the commit because line numbers only mean something at one
  commit. [`read`](reference/queries.md#read) turns it back into the text,
  and [`cite`](reference/citations.md) checks it.
- **Role:** what a file is for, taken from its path: source, docs, example
  or test. Search ranks by it
  ([roles](reference/manifest.md#set-a-sources-roles)).

## The indexes

The numbers and examples below come from the Linux kernel at commit
`7d0a66e4bb90`, large enough to show where each index helps. One command
builds every index, and it is the only step that writes:

<!-- example: index-linux -->
```console
$ codecite index linux
indexed corpus `linux` into ~/.local/share/codecite/linux.db
documents: 90962 written, 0 unchanged, 0 removed
chunks: 1693402 written
skipped: 1 ignored, 2 deny-listed, 85 symlink, 102 oversized, 4 binary, 2 non-UTF-8 content, 9 minified
flattened: 3 files past the chunk-byte cap
elapsed: 242.95s
```

That is 90,962 files in about four minutes, into a 2.6 GB file. A second run
rewrites only the files that changed.

### Files

**What it is.** The text of every file, stored with the commit it came from.
A checkout is read as its `HEAD` plus your uncommitted changes. A pinned
source is read at its pin, and a document whose bytes changed stops the run
instead of changing the answers.

**What it costs.** Memory while a very large file is indexed: about three
times the file's size.

**Where it stops.** What git ignores, secrets, symlinks and binaries never
get in, and generated files stay out unless you ask
([skipped files](reference/indexing.md#skipped-files)).

The index is a copy, so it can fall behind. When a checkout's `HEAD` has
moved since the index run, every query says so and still answers. It doesn't
notice changes you haven't committed
([a stale local checkout](reference/indexing.md#a-stale-local-checkout)).
`codecite index --if-stale` does, and
[git hooks](reference/indexing.md#keep-it-current-from-git-hooks) can run it
for you.

### Chunks

**What it is.** Each file split into the pieces search returns, so a hit is
a whole unit and not a matching line. Code splits at its definitions, each
with the doc comment above it, and Markdown and HTML at their headings.

**What it costs on Linux.** 1,693,402 chunks.

**Where it stops.** A language codecite
[doesn't parse](usage.md#supported-languages) is cut into 60-line windows,
which split a definition wherever line 60 falls.

### The text index

**What it is.** A full-text index over every chunk, which `search` ranks
with BM25. Three things put the right chunk first:

- **Names are split.** `validate token` finds `validateToken`,
  `validate_token` and `validate-token`.
- **Names count most.** A match in a symbol's name weighs more than one in
  the path, and that more than one in the text. A rare name that the query
  spells out gets a further boost.
- **Roles count.** The same match ranks higher in source than in docs,
  examples or tests.

The weights are under
[Matching and ranking](reference/queries.md#matching-and-ranking).

<!-- example: search-vfs-read -->
```console
$ codecite search linux vfs_read --limit 3
3 results · indexed 2026-12-05T06:26:53Z · more left out; --limit prints up to 50
linux@7d0a66e4bb90:fs/read_write.c#L552-L581 · function vfs_read · ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
linux@7d0a66e4bb90:drivers/net/netdevsim/dev.c#L227-L238 · function nsim_bus_dev_max_vfs_read · static ssize_t nsim_bus_dev_max_vfs_read(struct file *file, char __user *data,
linux@7d0a66e4bb90:fs/smb/server/vfs.c#L355-L406 · function ksmbd_vfs_read · /**
```

`vfs_read` is mentioned all over the kernel, but its definition comes first.
Functions with `vfs_read` as part of their name come next.

**What it costs on Linux.** Over 14 questions, a search takes 34 ms at the
median with the file in the page cache and 253 ms with the cache evicted,
process start included. Over its 8 questions, `codecite def` takes 4 ms and
30 ms ([Speed per lookup](comparison.md#speed-per-lookup)).

**Where it stops.** Search matches words, not meaning. A search by name
puts the definition first; a question in plain words that shares no name
with the answer ranks it low.

### Grep

**What it is.** Not an index: `grep` runs a regex over the stored text, line
by line, and cites each matching line. Use it when you want citations to
`read` back or hand to an agent, or when the corpus holds sources you don't
have checked out.

**Where it stops.** Matches are unranked, and one call prints a limited
number of them, saying how many it left out
([Getting every match](reference/queries.md#getting-every-match)). For every
match of a common pattern, or a literal in a checkout, use `rg`.

### Symbols

**What it is.** Every definition, with its kind, name and lines, found by
tree-sitter, a parser that needs nothing from the repository's build. `def`
reads it, and so does search's boost for names.

**What it costs on Linux.** 1,238,527 definitions.

`rg` prints 179 lines that mention `vfs_read` on this checkout. `def` prints
the one that defines it:

<!-- example: def-vfs-read -->
```console
$ codecite def linux vfs_read
1 definition of vfs_read · indexed 2026-12-05T06:26:53Z
linux@7d0a66e4bb90:fs/read_write.c#L552-L581 · function vfs_read · source · ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
read the body: codecite read linux 'linux@7d0a66e4bb90:fs/read_write.c#L552-L581'
```

**Where it stops.** `def` matches the name exactly, and knows only the
languages codecite parses. When several things share a name it lists them
all and says the answer is ambiguous; it never picks one.
In C#, only the first branch of an `#if` is parsed, so `def` misses a
definition that exists only under `#elif` or `#else`, and a body that ends
inside an `#if` is cut at the `#else`; `search` and `grep` still find the text.

### The call graph

**What it is.** Which definition references or calls which. Knowing that
takes a compiler's view of the code, so codecite reads it from a SCIP index:
a file that a precise indexer, such as `rust-analyzer scip`, writes for a
repository. codecite reads the file and never runs the indexer
([set one up](reference/queries.md#find-references-and-callers)). `refs` and
`graph` answer from it, here on ripgrep:

<!-- example: graph-callers-ripgrep -->
```console
$ codecite graph callers ripgrep walk_builder
4 callers of rust-analyzer cargo ripgrep 16.0.0 flags/hiargs/impl#[HiArgs]walk_builder(). within 1 call
1 · ripgrep@669cb4c755db:crates/core/main.rs#L103-L155 · function search · calls walk_builder at ripgrep@669cb4c755db:crates/core/main.rs#L111
1 · ripgrep@669cb4c755db:crates/core/main.rs#L157-L241 · function search_parallel · calls walk_builder at ripgrep@669cb4c755db:crates/core/main.rs#L179
1 · ripgrep@669cb4c755db:crates/core/main.rs#L243-L273 · function files · calls walk_builder at ripgrep@669cb4c755db:crates/core/main.rs#L250
1 · ripgrep@669cb4c755db:crates/core/main.rs#L275-L338 · function files_parallel · calls walk_builder at ripgrep@669cb4c755db:crates/core/main.rs#L307
```

**Where it stops.** Without a SCIP index there is no graph, and `refs` and
`graph` say so rather than return an empty list that would read as "nothing
calls this". Linux has none, because `scip-clang` needs a configured kernel
build.

### Specs and house rules

These are documents split by their own structure and indexed as sections, so
`search`, `grep`, `read` and `cite` work on them unchanged.

- **[Specs](specs.md) (experimental).** An RFC or OpenID page splits at its
  numbered sections and is cited by them (`RFC 9449 §4.3`). Specs in other
  layouts split at their headings only.
- **[House rules](reference/house-rules.md).** A team's rules in Markdown,
  one per heading. `context` prints the ones that apply to a file.

## Limits, and where they are tracked

- A question in plain words that shares no name with the answer ranks it
  low; search by the names the code would use
  ([#372](https://github.com/jamescrowley321/codecite/issues/372)).
- C repositories without a configured build, Linux included, have no call
  graph today
  ([#237](https://github.com/jamescrowley321/codecite/issues/237),
  [#236](https://github.com/jamescrowley321/codecite/issues/236)).
- Search on a corpus of Linux's size takes about 0.3 s with a cold page cache
  ([Search speed](https://github.com/jamescrowley321/codecite/milestone/15)).
- [Embeddings](reference/indexing.md#embed-the-chunks) rank by meaning. They
  are opt-in and experimental; whether they become the default is an open
  decision ([#95](https://github.com/jamescrowley321/codecite/issues/95)).
- There is no live language-server provider; it is parked
  ([LSP live provider](https://github.com/jamescrowley321/codecite/milestone/7)).

## Where each section lives

Each heading below is a section this page used to hold; it points at the
page that holds it now, so older links still land.

### How it compares with other tools

See [How codecite compares](comparison.md).

### When the repository changes

See [When the repository changes](comparison.md#when-the-repository-changes).

### Speed per lookup

See [Speed per lookup](comparison.md#speed-per-lookup).

### Licensing is opt-in

See [Manifest: Opt in to the license policy](reference/manifest.md#opt-in-to-the-license-policy).
