# How it works

codecite reads a repository once and writes what it learns into one SQLite
file. Every query opens that file read-only, prints ranked results that each
name the exact commit, file and lines they came from, and exits. Nothing
runs between commands: no server, no watcher, no background job.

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

This page starts with the terms, then the pipeline in four steps, then
each index in depth: what it is, when it is built, which commands read it,
what it costs and where it stops. [Limits](#limits-and-where-they-are-tracked)
come last. For how codecite does against `rg`, `git grep` and other
indexers, losses included, see [How codecite compares](comparison.md).

## Concepts

Each term is defined here before the rest of the page uses it.

### Corpus and manifest

A **corpus** is one SQLite file holding everything codecite indexed from a
set of sources: the files' text, the pieces search returns, the names
defined in them and, when there is one, the call graph. A corpus has a
name, and every query asks one corpus.

A **manifest** is the TOML file that names a corpus and lists its sources.
`codecite index` reads the manifest and writes the corpus; queries read
only the corpus. A work tree can also be indexed
[without a manifest](reference/indexing.md#index-a-work-tree-without-a-manifest).
Every field is in the [manifest reference](reference/manifest.md).

### Sources

A **source** is one thing a corpus is built from. There are four kinds:

| Kind | What it is | What the corpus holds |
| --- | --- | --- |
| `local` | A checkout on this machine | Its `HEAD` plus your uncommitted changes |
| `git` | A repository at a commit the manifest names | Exactly that commit |
| `document` | A fetched page, such as an RFC | The bytes whose sha256 the manifest names |
| `guidance` | A team's rules in Markdown | One rule per heading |

### Pins and citations

A **pin** fixes what a source means: a commit for code, a sha256 for a
document. A pinned source gives the same answers until the manifest
changes.

A **citation** is the address of some lines at a pin:

```text
linux@7d0a66e4bb90:fs/read_write.c#L552-L581
```

That is source, commit, path and lines. Every result starts with one, and
a citation can be read back or checked later, because line numbers only
mean something at one commit.

### Chunk

A **chunk** is the piece of a file that search returns: a whole function,
struct or class in a language codecite parses, a section under a heading in
a document, or a window of lines in anything else. A hit is a whole unit
rather than a matching line.

### Roles

Every file has a **role**, taken from its path: `source`, `docs`, `example`
or `test`. A fetched document in a spec layout has its own, `spec`. Search weighs a match by it, so a function's definition ranks
above the test that calls it. Results show the role, and a source can
[set its own conventions](reference/manifest.md#set-a-sources-roles).

### Symbol and definition

A **symbol** is a named thing in code: a function, a method, a type. Its
**definition** is the place that declares it, with its kind, name and
lines. codecite finds definitions with tree-sitter, a parser that needs
nothing from the repository's build.

### Call graph and SCIP

The **call graph** records which definition references or calls which.
Knowing that takes a compiler's view of the code, so codecite reads it from
a **SCIP index**: a file a precise indexer such as `rust-analyzer scip`
writes for a repository. Without one, a corpus has definitions and no
graph.

### Freshness

A corpus is a copy, so it can fall behind what it copied. A corpus is
**stale** when it has. Two rules decide that:

- **By age.** A `git`, `document` or `guidance` source can't change under
  the corpus, but what it holds can grow old. A corpus with any such source
  has a maximum age, and past it every query on the corpus is refused until
  you index again, queries about a local checkout in it included.
- **By change.** A local checkout moves as you work. Every query makes a
  quick check: whether its commit or its staged changes moved since the
  index run. It says so if they did, and still answers. It does not look
  for edits you haven't staged. A corpus of local checkouts alone is judged
  only this way.

## The pipeline at a glance

| Step | What happens | Commands |
| --- | --- | --- |
| Index | Walk the sources, split each file into chunks, and write the text index, the symbols and the call graph into the corpus | `index` |
| Query | Ask one index and get ranked or listed results | `search` reads the text index, `grep` the stored text, `def` the symbols, `refs` and `graph` the call graph |
| Cite | Every result starts with a citation; a citation someone wrote down can be checked against the corpus | `cite` |
| Read | Turn a citation back into the exact lines | `read` |

Indexing is the only step that writes.

## The indexes in depth

The examples and numbers in this part come from indexing the Linux kernel
at commit `7d0a66e4bb90`, which is large enough to show where each index
helps. The commands and their output are real; `scripts/docs-examples/`
regenerates them. The manifest is short:

```toml
# corpora/linux.toml
name = "linux"

[[source]]
kind = "local"
path = "~/repos/linux"
```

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

On Linux that is 90,962 files in about four minutes (247 s wall), into a
2.6 GB file. A second run rewrites only the files that changed.

### Files and citations

**What it is.** The list of files in the corpus, each stored with the
commit it came from and the hash of its contents. Every result codecite
prints starts with a citation built from it: source, commit, path and lines.

**When it is built.** At the start of `codecite index`. A `local` source is
read as its `HEAD` plus your uncommitted changes, and a file that differs
from `HEAD` is marked `dirty`. A `git` source is checked out at the commit
the manifest pins, and a fetched document is pinned by the sha256 of its
bytes, so a changed page stops the run instead of changing the answers.

What git ignores never gets in, and neither do secrets on the deny list
(`.env*`, keys, certificates), symlinks, binaries (a NUL byte in the first
8,000 bytes) or files over 1 GB, the most SQLite stores in one value; a
source or `.codecite.toml` can lower that with `max_file_size`. A large file
costs memory while it is indexed: a 300 MB text file took 16 s and peaked
at 0.9 GB, about three times its size, so a file near 1 GB needs about 3 GB,
and code split into overlapping chunks can need more. Set a lower
`max_file_size` on a git source you don't control. The `skipped:` line above
counts each reason.

**Which commands read it.** All of them. `read` turns a citation back into
the exact lines, and `cite` checks one:

<!-- example: read-vfs-read -->
```console
$ codecite read linux 'linux@7d0a66e4bb90:fs/read_write.c#L552-L581' --max-lines 6
linux@7d0a66e4bb9081d75c82ec4957c50034cb0ea449:fs/read_write.c#L552-L581
code · indexed 2026-12-05T06:26:53Z

552: ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
553: {
554: 	ssize_t ret;
555:
556: 	if (!(file->f_mode & FMODE_READ))
557: 		return -EBADF;
… (truncated: 6 of 30 lines; --max-lines prints up to 500)
```

A citation names the commit because line numbers only mean something at
one commit. The short form a search prints is enough to read it back; the
full one comes back in the header.

**Freshness.** A corpus that holds any source other than a local checkout
(`git`, `document` or `guidance`) has a maximum age, `max_age_days` in the manifest (30 by default). A query on an
older one is refused until you index again or pass `--allow-stale`.
`codecite corpora` also reports `pins_stale` when the manifest now pins a
commit or document the corpus doesn't hold.

A corpus of local checkouts alone is never refused on age. Instead, every
query makes a quick check of each checkout: is HEAD still the commit that
was indexed, and does git's index still stage the same content. When
either moved, the query prints
`codecite: stale: <corpus> (<reason>); run codecite index` on stderr and
still answers.

- **What it sees.** HEAD on another commit: a commit, a checkout, a merge,
  a pull, a rebase, a reset to another commit. And other staged content:
  `git add`, `git rm`, unstaging with `git reset`, and a stash of changes
  you had staged.
- **What it misses.** Anything only the work tree shows: an edit you
  haven't staged, a new untracked file, a file deleted without `git rm`.
  Also taking unstaged edits away again: if you index with unstaged edits
  and then `git stash`, `git restore` or `git reset --hard` them, nothing
  staged changed, so the query stays quiet while the index still holds the
  edits. Seeing any of this means looking at every file, and a query never
  does. `codecite index` and `codecite index --if-stale` do.
- **What it costs.** The same on every repository: it reads HEAD, and the
  closing checksum of git's index file. After git rewrites that file without
  staging anything new, as `git status` can, the check reads the file once
  per query to confirm nothing staged changed, until the next index run.
- **Turning it off.** `freshness_check = false` in the manifest, or
  `--allow-stale` on one query. When `--allow-stale` is what lets a query
  read an index past its maximum age, the check stays on.

`codecite index --if-stale` makes the full check, and the quick one with
it, so it indexes whenever a query would warn. An index run snapshots
each file's size and modification time before it walks, and `--if-stale`
compares them. A timestamp can't prove a file unchanged when the file was
modified within 2 s of the snapshot, or after it, so the snapshot records
the hash of such a file's content and `--if-stale` hashes the file again.
One over 8 MiB is never hashed and counts as changed.

### Chunks

**What it is.** Each file split into the pieces search returns. tree-sitter
splits Rust, Python, TypeScript, JavaScript, Go, C, C# and Java at their
definitions: a function, a struct, a class, each with the doc comment above
it. Markdown and HTML split at their headings. Anything else is cut into
60-line windows.

**When it is built.** During `codecite index`, right after the walk.

**Which commands read it.** `search` returns chunks, and `read` of a
search hit prints one.

**What it costs on Linux.** 1,693,402 chunks from 90,962 files.

**Where it stops.** A chunk is a definition or a section, so a hit is
always a whole unit. A language codecite doesn't parse falls back to
windows, which cut a definition wherever line 60 falls.

### The text index

**What it is.** A SQLite FTS5 index over every chunk, ranked by BM25.
Identifiers are split before they are indexed, so `validateToken` is stored
as `validate`, `token` and `validatetoken`, and the query `validate token`
finds it as well as `validate_token` and `validate-token`.

Each chunk is indexed in three columns, weighted: the symbol's name 10, the
path 5 and the text 1. The score is then weighted by what the file is for:
source and specs 1, docs 0.8, examples 0.6, tests 0.4. Tests written inside
a source file are ranked as tests too, and shown with the role `test`: a
Rust `#[cfg(test)]` module with its body in the file or `#[test]` function,
a Java `@Test` method, a C# `[Fact]` or `[Test]` method. A Rust test module
kept in a file of its own (`#[cfg(test)] mod tests;`, with `tests.rs`
beside it) is ranked by that file's path, as any file is. A chunk whose symbol
is named by a word of the query scores 3 times higher, if at most three
definitions share that name, so a common name such as `get` lifts nothing.
Code, docs and specs come back in one ranking.

**When it is built.** During `codecite index`, in the same transaction as
the chunks.

**Which commands read it.** `search`.

<!-- example: search-vfs-read -->
```console
$ codecite search linux vfs_read --limit 3
3 results · indexed 2026-12-05T06:26:53Z · more left out; --limit prints up to 50
linux@7d0a66e4bb90:fs/read_write.c#L552-L581 · function vfs_read · ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
linux@7d0a66e4bb90:drivers/net/netdevsim/dev.c#L227-L238 · function nsim_bus_dev_max_vfs_read · static ssize_t nsim_bus_dev_max_vfs_read(struct file *file, char __user *data,
linux@7d0a66e4bb90:fs/smb/server/vfs.c#L355-L406 · function ksmbd_vfs_read · /**
```

`vfs_read` is mentioned all over the kernel, but its definition comes
first. Its name is in the symbol column, weighted 10 against the text's 1,
and since only one definition is called `vfs_read`, the name boost
triples it. Functions whose names hold `vfs_read` as a part, such as
`ksmbd_vfs_read`, come next, because identifier splitting stored that part.

**What it costs on Linux.** Over 14 questions, a search takes 50 ms at the
median with the file in the page cache and 283 ms with the cache evicted,
process start included. Over its 8 questions, `codecite def` takes 3 ms and
29 ms ([Speed per lookup](comparison.md#speed-per-lookup)).

**Where it stops.** Search matches words, not meaning. A search by name
puts the definition first; a question in plain words that shares no name
with the answer ranks it low.

### Grep

**What it is.** No separate index: `grep` scans the stored text of each
file line by line, with a Rust regex, and cites each matching line. Matches
come in index order, unranked.

**When it is built.** Never; it reads the text `codecite index` stored.

**Which commands read it.** `grep`.

<!-- example: grep-preadv2 -->
```console
$ codecite grep linux 'SYSCALL_DEFINE\d\(preadv2'
2 matches · indexed 2026-12-05T06:26:53Z
linux@7d0a66e4bb90:fs/read_write.c#L1182: SYSCALL_DEFINE6(preadv2, unsigned long, fd, const struct iovec __user *, vec,
linux@7d0a66e4bb90:fs/read_write.c#L1249: COMPAT_SYSCALL_DEFINE6(preadv2, compat_ulong_t, fd,
```

**Where it stops.** One call prints 5 matches, or `--limit` up to the
corpus's `max_results`. When more lines matched, the header gives the total
(`5 matches of 147`), or a lower bound on a corpus too large to count
through (`of at least`). It is not the tool for every match of a common
pattern: that is `rg`.

For a literal in a checkout, `rg` is just as good. `codecite grep` is for
when you want the citations, to `read` back or hand to an agent, or when
the corpus holds sources you don't have checked out. A trigram index for
grep (#256) is on the [roadmap](roadmap.md#search-speed), only if the
benchmark shows `codecite grep` losing to `rg` at scale.

### Symbols

**What it is.** Every definition tree-sitter finds, with its kind, name and
lines. A SCIP index, when there is one, adds definitions tree-sitter
doesn't chunk.

**When it is built.** During `codecite index`, with the chunks.

**Which commands read it.** `def`, and search's name boost.

**What it costs on Linux.** 1,238,527 definitions.

`def` matches the name exactly, as the code writes it. Next to `rg`, which
prints every line that mentions `vfs_read` (179 of them on this checkout,
from the documentation onwards), `def` prints the one definition:

<!-- example: rg-vfs-read-head -->
```console
$ rg -n --sort path vfs_read
Documentation/admin-guide/kernel-parameters.txt:2881:			For example, to add a kprobe event on vfs_read with
Documentation/admin-guide/kernel-parameters.txt:2884:			      kprobe_event=p,vfs_read,$arg1,$arg2
Documentation/filesystems/nfs/exporting.rst:150:    supplied, a default implementation is provided which uses vfs_readdir
Documentation/filesystems/porting.rst:534:vfs_readdir() is gone; switch to iterate_dir() instead
Documentation/trace/boottime-trace.rst:218:        kprobes.vfs_read {
…
```

<!-- example: def-vfs-read -->
```console
$ codecite def linux vfs_read
1 definition of vfs_read · indexed 2026-12-05T06:26:53Z
linux@7d0a66e4bb90:fs/read_write.c#L552-L581 · function vfs_read · source · ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
read the body: codecite read linux 'linux@7d0a66e4bb90:fs/read_write.c#L552-L581'
```

When several things share a name, `def` lists them all and marks the answer
ambiguous; it never picks one. Linux has 49 definitions of `probe`:

<!-- example: def-probe -->
```console
$ codecite def linux probe
49 definitions of probe · ambiguous · indexed 2026-12-05T06:26:53Z
linux@7d0a66e4bb90:drivers/base/map.c#L20-L28 · struct probe · source · struct probe {
linux@7d0a66e4bb90:drivers/block/aoe/aoecmd.c#L584-L629 · function probe · source · static void
linux@7d0a66e4bb90:drivers/cpufreq/rcpufreq_dt.rs#L207-L213 · method probe · source · fn probe(
linux@7d0a66e4bb90:drivers/gpu/drm/nova/driver.rs#L48-L55 · method probe · source · fn probe(adev: &auxiliary::Device<Core>, _info: &Self::IdInfo) -> Result<Pin<KBox<Self>>> {
linux@7d0a66e4bb90:drivers/gpu/drm/tyr/driver.rs#L103-L152 · method probe · source · fn probe(
…
```

A dotted name, such as `Client.callback`, finds a method inside a type, and
a name nothing defines suggests near misses.

### The call graph

**What it is.** Who references and calls what, read from a SCIP index: the
file a precise indexer such as `rust-analyzer scip` or `scip-python` writes
for a repository. codecite reads the file and never runs the indexer. Every
edge records the provider that produced it and how sure it is; SCIP's
edges are exact.

**When it is built.** During `codecite index`, for a source whose manifest
names a SCIP index with `scip`.

**Which commands read it.** `refs`, `graph callers` and `graph callees`.
These examples use ripgrep, indexed with its `rust-analyzer scip` index:

<!-- example: graph-callers-ripgrep -->
```console
$ codecite graph callers ripgrep walk_builder
4 callers of rust-analyzer cargo ripgrep 16.0.0 flags/hiargs/impl#[HiArgs]walk_builder(). within 1 call
1 · ripgrep@669cb4c755db:crates/core/main.rs#L103-L155 · function search · calls walk_builder at ripgrep@669cb4c755db:crates/core/main.rs#L111
1 · ripgrep@669cb4c755db:crates/core/main.rs#L157-L241 · function search_parallel · calls walk_builder at ripgrep@669cb4c755db:crates/core/main.rs#L179
1 · ripgrep@669cb4c755db:crates/core/main.rs#L243-L273 · function files · calls walk_builder at ripgrep@669cb4c755db:crates/core/main.rs#L250
1 · ripgrep@669cb4c755db:crates/core/main.rs#L275-L338 · function files_parallel · calls walk_builder at ripgrep@669cb4c755db:crates/core/main.rs#L307
```

<!-- example: refs-ripgrep -->
```console
$ codecite refs ripgrep walk_builder
4 references to rust-analyzer cargo ripgrep 16.0.0 flags/hiargs/impl#[HiArgs]walk_builder(). · indexed 2026-12-05T06:26:45Z
ripgrep@669cb4c755db:crates/core/main.rs#L111 · in search · .walk_builder()?
ripgrep@669cb4c755db:crates/core/main.rs#L179 · in search_parallel · args.walk_builder()?.build_parallel().run(|| {
ripgrep@669cb4c755db:crates/core/main.rs#L250 · in files · .walk_builder()?
ripgrep@669cb4c755db:crates/core/main.rs#L307 · in files_parallel · args.walk_builder()?.build_parallel().run(|| {
```

**Where it stops.** Without a SCIP index there is no graph, and `refs` and
`graph` say so (`no_graph`) rather than return an empty list that would
read as "nothing calls this". Linux has none: `scip-clang` needs a
configured kernel build. Edges from tree-sitter, which need nothing from
the repository, are on the [roadmap](roadmap.md#m6-scip-provider-and-graph-tools).

### Spec sections and guidance rules

Specs and house rules are documents split by their own structure, then
indexed as sections, so `search`, `grep`, `read` and `cite` work on them
unchanged.

- **Specs (experimental).** An RFC or OpenID page is split at its numbered sections and
  steps, and cited by section (`RFC 9449 §4.3`). `requirements` and `diff`
  list its MUST and SHOULD rules. Specs in other layouts or formats aren't
  read this way yet. See [Specs](specs.md).
- **Guidance.** A team's rules in Markdown, one rule per heading, each with
  the paths, languages or imports it applies to. `context` prints the rules
  for a file. See [Write guidance](reference/house-rules.md#write-guidance).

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
- Embeddings are opt-in and experimental: a binary built with the
  `embeddings` feature and a manifest with `retrieval = "hybrid"` fuse a
  dense ranking with BM25 (`"dense"` ranks by it alone). On the describe benchmark they lift Recall@10 from 0.77
  to 0.80, but each fresh search process spends about 0.25 s loading the
  model, so whether they become the default is an open decision
  ([#95](https://github.com/jamescrowley321/codecite/issues/95),
  `evals/describe/README.md`).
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
