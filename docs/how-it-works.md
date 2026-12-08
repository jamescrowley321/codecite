# How it works

`codecite index` reads a repository once and writes everything it learns
into one SQLite file, the corpus. Every other command opens that file
read-only, answers and exits. Nothing runs between commands: no server, no
watcher, no background job.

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

This page goes through what the corpus holds, one index at a time: what it
is, when it is built, which commands read it, what it costs and where it
stops. The examples and numbers come from indexing the Linux kernel at
commit `7d0a66e4bb90`, which is large enough to show where each index
helps. The commands and their output are real; `scripts/docs-examples/`
regenerates them.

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

## Files and citations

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

ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
{
	ssize_t ret;

	if (!(file->f_mode & FMODE_READ))
		return -EBADF;
… (truncated)
```

A citation names the commit because line numbers only mean something at
one commit. The short form a search prints is enough to read it back; the
full one comes back in the header.

**Freshness.** Each corpus has a maximum age, `max_age_days` in the
manifest (30 by default). A query on an older corpus is refused until you
index again or pass `--allow-stale`. `codecite corpora` also reports
`pins_stale` when the manifest now pins a commit or document the corpus
doesn't hold.

## Chunks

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

## The text index

**What it is.** A SQLite FTS5 index over every chunk, ranked by BM25.
Identifiers are split before they are indexed, so `validateToken` is stored
as `validate`, `token` and `validatetoken`, and the query `validate token`
finds it as well as `validate_token` and `validate-token`.

Each chunk is indexed in three columns, weighted: the symbol's name 10, the
path 5 and the text 1. The score is then weighted by what the file is for:
source and specs 1, docs 0.8, examples 0.6, tests 0.4. A chunk whose symbol
is named by a word of the query scores 3 times higher, if at most three
definitions share that name, so a common name such as `get` lifts nothing.
Code, docs and specs come back in one ranking.

**When it is built.** During `codecite index`, in the same transaction as
the chunks.

**Which commands read it.** `search`.

<!-- example: search-vfs-read -->
```console
$ codecite search linux vfs_read --limit 3
3 results · indexed 2026-12-05T06:26:53Z
linux@7d0a66e4bb90:fs/read_write.c#L552-L581 · function vfs_read · ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
linux@7d0a66e4bb90:drivers/net/netdevsim/dev.c#L227-L238 · function nsim_bus_dev_max_vfs_read · static ssize_t nsim_bus_dev_max_vfs_read(struct file *file, char __user *data,
linux@7d0a66e4bb90:fs/smb/server/vfs.c#L355-L406 · function ksmbd_vfs_read · /**
```

`vfs_read` is mentioned all over the kernel, but its definition comes
first. Its name is in the symbol column, weighted 10 against the text's 1,
and since only one definition is called `vfs_read`, the name boost
triples it. Functions whose names hold `vfs_read` as a part, such as
`ksmbd_vfs_read`, come next, because identifier splitting stored that part.

**What it costs on Linux.** This search takes 149 ms at p50 and 160 ms at
p95, process start included, over 20 runs with the file in the page cache.
With the cache evicted, searches by name took 3.2 s at p50 and 5.4 s at p95
(`experiments/cold-cache-search/`, 2026-11-26).

**Where it stops.** Search matches words, not meaning. A search by name
puts the definition first; a question in plain words that shares no name
with the answer ranks it low.

## Grep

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

For a literal in a checkout, `rg` is just as good. `codecite grep` is for
when you want the citations, to `read` back or hand to an agent, or when
the corpus holds sources you don't have checked out. A trigram index for
grep (#256) is on the [roadmap](roadmap.md#search-speed), only if the
benchmark shows `codecite grep` losing to `rg` at scale.

## Symbols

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

## The call graph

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

## Spec sections and guidance rules

Specs and house rules are documents split by their own structure, then
indexed as sections, so `search`, `grep`, `read` and `cite` work on them
unchanged.

- **Specs.** An RFC or OpenID page is split at its numbered sections and
  steps, and cited by section (`RFC 9449 §4.3`). `requirements` and `diff`
  list its MUST and SHOULD rules. See [Specs](specs.md).
- **Guidance.** A team's rules in Markdown, one rule per heading, each with
  the paths, languages or imports it applies to. `context` prints the rules
  for a file. See [Write guidance](reference.md#write-guidance).

## Licensing is opt-in

The index holds no license data, and results carry none. A corpus that needs
licensing opts in with `[policy] license = true` in its manifest, and then
the policy acts only at index time: a source marked `use = "excluded"` is
never indexed, `use = "adapt"` is refused for a license that forbids it, and
`codecite add` writes each repository's detected license. See
[Opt in to the license policy](reference.md#opt-in-to-the-license-policy).

## Speed against rg

What one lookup costs, codecite against `rg` and `git grep`, on the three
large repositories and five small ones of the cli-vs-rg benchmark
(`experiments/cli-vs-rg/`). Process start counts in every cold and warm
number: an agent that shells out pays it on every call. codecite is not a
faster grep. It answers definitions and misses from its index, so it wins
where `rg` has to read the whole tree, and loses where reading the tree is
cheap or where it has to scan its own text.

<!-- cli-vs-rg:begin -->
<!-- Generated by `uv run cli-vs-rg docs` from experiments/cli-vs-rg/results/; edit the generator, not this block. -->

Measured 2026-12-03 on Intel(R) Core(TM) Ultra 9 185H, 22 threads, 62 GB of memory, Linux 6.8.0-149-generic, each repository after a quiet wait, against ripgrep 15.1.0 and git version 2.34.1. Each number is the p50 of the timed rounds: cold evicts the tree, the index and the tool from the page cache before every call, warm runs a new process with the cache loaded, and hot is a call to a running `codecite mcp`. To reproduce it, `cd experiments/cli-vs-rg && uv run cli-vs-rg run --detach && uv run cli-vs-rg docs`; every table per question class is in `experiments/cli-vs-rg/results/summary.md`.

**Finding a definition.** `codecite def` against a text search for the same symbol, p50 ms:

| repository | `def` warm | `def` hot | `def` cold | `rg -n` warm | `rg -n` cold | `git grep` cold |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Keycloak | 3.5 | 1.1 | 19.9 | 21.9 | 136.8 | 99.6 |
| Kubernetes | 4.2 | 1.3 | 30.4 | 39.8 | 302.4 | 252.6 |
| Linux | 3.5 | 1.2 | 28.0 | 96.3 | 1,030.5 | 788.1 |

**A token the repository doesn't have.** codecite answers from the index; `rg` scans the tree. p50 ms:

| repository | `def` warm | `def` cold | `search` warm | `search` cold | `rg -n` warm | `rg -n` cold |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Keycloak | 3.2 | 18.2 | 3.7 | 21.0 | 21.1 | 139.4 |
| Kubernetes | 3.2 | 18.5 | 3.6 | 21.2 | 40.0 | 299.8 |
| Linux | 3.3 | 27.4 | 3.8 | 28.5 | 94.8 | 1,033.6 |

**What comes back.** Median bytes of output per call, warm, over every question; this is what lands in an agent's context:

| repository | `codecite search` | `codecite def` | `rg -n` | `rg -l` |
| --- | ---: | ---: | ---: | ---: |
| blind-peer-review | 696 | 235 | 475 | 47 |
| codecite | 718 | 252 | 1,673 | 118 |
| identity-model | 828 | 214 | 574 | 51 |
| identity-stack | 657 | 215 | 422 | 82 |
| terraform-provider-descope | 903 | 264 | 1,309 | 48 |
| Keycloak | 937 | 488 | 36,034 | 8,470 |
| Kubernetes | 765 | 1,505 | 672,657 | 32,533 |
| Linux | 843 | 352 | 3,033 | 923 |

**Where codecite loses.**

- **Cold search on a large repository.** `codecite search` reads more of a cold index than `rg` reads of the tree ([#352](https://github.com/jamescrowley321/codecite/issues/352)). p50 ms over every question, cold:

  | repository | `codecite search` | `rg -n` | `git grep` |
  | --- | ---: | ---: | ---: |
  | Keycloak | 333.9 | 138.0 | 100.4 |
  | Kubernetes | 476.5 | 303.7 | 255.2 |
  | Linux | 1,803.5 | 1,032.3 | 789.5 |

- **Anything cold on a small repository.** Process start and opening the index cost more than `git grep` scanning a small tree ([#353](https://github.com/jamescrowley321/codecite/issues/353)). p50 ms over every question, cold:

  | repository | `codecite def` | `codecite search` | `git grep` | `rg -n` |
  | --- | ---: | ---: | ---: | ---: |
  | blind-peer-review | 17.6 | 23.9 | 11.8 | 16.4 |
  | codecite | 18.3 | 23.1 | 11.8 | 17.2 |
  | identity-model | 17.2 | 39.6 | 15.4 | 23.3 |
  | identity-stack | 17.7 | 27.2 | 12.1 | 19.1 |
  | terraform-provider-descope | 17.9 | 28.3 | 12.3 | 19.1 |

- **`codecite grep` against `rg`.** `codecite grep` scans the index's text instead of the tree ([#351](https://github.com/jamescrowley321/codecite/issues/351)). p50 ms over every question:

  | repository | `codecite grep` warm | `codecite grep` cold | `rg -n` warm | `rg -n` cold |
  | --- | ---: | ---: | ---: | ---: |
  | Keycloak | 49.0 | 781.1 | 22.1 | 138.0 |
  | Kubernetes | 31.7 | 1,197.6 | 40.4 | 303.7 |
  | Linux | 234.7 | 4,488.8 | 96.8 | 1,032.3 |
<!-- cli-vs-rg:end -->

## Limits, and where they are tracked

- A question in plain words that shares no name with the answer ranks it
  low; search by the names the code would use
  ([#372](https://github.com/jamescrowley321/codecite/issues/372)).
- C repositories without a configured build, Linux included, have no call
  graph today
  ([#237](https://github.com/jamescrowley321/codecite/issues/237),
  [#236](https://github.com/jamescrowley321/codecite/issues/236)).
- Search on a corpus of Linux's size takes seconds with a cold page cache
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
