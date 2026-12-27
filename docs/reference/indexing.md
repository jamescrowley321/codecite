# Indexing

How `codecite index` builds and refreshes a corpus: the run itself,
embeddings, indexing a work tree with no manifest, git hooks, listing
corpora and what makes one stale. What goes into a manifest is on
[Manifest](manifest.md).

## Index

```sh
codecite index mywork                      # reads corpora/mywork.toml
codecite index mywork --manifest ~/m.toml  # or any manifest file
```

- With a corpus named, `index` reads its manifest. Run it from a checkout of
  the repository that holds the manifest (without one, see
  [Index a work tree without a manifest](#index-a-work-tree-without-a-manifest)).
- The first run downloads documents and clones git sources into
  `~/.cache/codecite`.
- Later runs work offline and rewrite only the files whose content changed.
- A document whose bytes no longer match its pin, or a commit the repository
  doesn't have, stops the run before anything is written.

### One run at a time, published at once

- Queries see the previous index until a run finishes.
- A run that fails or is interrupted leaves the corpus as it was.
- Only one run at a time may write a corpus. A second one fails within
  seconds, naming the lock file `<corpus>.db.lock` beside the corpus.
- With `--if-stale` (see
  [Keep it current from git hooks](#keep-it-current-from-git-hooks)) the
  second run instead leaves the rerun marker `<corpus>.db.rerun`, exits 0,
  and the run holding the lock indexes again when it finishes.

### What a run does

Every pin is checked before the run writes anything; then one transaction
walks, chunks and writes each source:

```mermaid
flowchart TD
  m["corpora/#lt;corpus#gt;.toml"] --> pins
  subgraph pins["read only: every pin checked first"]
    d["documents: from the cache or fetched,<br/>sha256 must match"]
    g["git sources: pinned commit<br/>fetched into a partial clone"]
    s["SCIP index: scip_sha256, when set"]
  end
  pins --> tx
  subgraph tx["one transaction, published at the end"]
    w["walk git and local trees: skip ignored,<br/>deny-listed, symlink, binary, over 1 GB"]
    ch["chunk: tree-sitter definitions,<br/>headings, 60-line windows"]
    sp["fetched documents: spec sections and steps,<br/>or heading sections, guidance rules"]
    wr["write document, document_text,<br/>chunk, chunk_fts, symbol<br/>(unchanged files skipped)"]
    sc["SCIP: symbol, occurrence, edge"]
    w --> ch --> wr --> sc
    sp --> wr
  end
  tx --> db[("~/.local/share/codecite/#lt;corpus#gt;.db")]
```

The run ends with a summary:

```text
indexed corpus `identity` into ~/.local/share/codecite/identity.db
documents: 886 written, 0 unchanged, 0 removed
chunks: 13468 written
fetched: 0 downloaded, 58 from the cache
skipped: 39 ignored, 7 deny-listed, 4 symlink, 1 binary, 3 lockfile, 2 generated, 1 minified
flattened: 1 files past the chunk-byte cap
elapsed: 2.12s
```

### Skipped files

Skipped files are never indexed.

| Skipped | When |
| --- | --- |
| Ignored | Always: what git ignores |
| Deny-listed | Always: secrets (`.env*`, keys and certificates) |
| Symlinks, binaries | Always |
| Oversized | Always: files over 1 GB, or the source's `max_file_size` |
| Lockfiles | By default: `Cargo.lock`, `package-lock.json`, `go.sum` and others, by exact name |
| Generated, vendored | By default: files `.gitattributes` marks `linguist-generated` or `linguist-vendored` |
| Minified | By default: a line over 4 KiB, or a mean line over 300 bytes in a file over 1 KiB, unless that text reads as prose (one byte in ten a space). Markdown, reStructuredText, AsciiDoc, LaTeX, Org, MDX and `.txt` never count |

To keep what is skipped by default:

- `linguist-generated=false` or `linguist-vendored=false` on a path keeps
  it.
- `include_generated = true` on the source, or in `.codecite.toml`, keeps
  them all.

### The chunk-byte cap

- A code file's chunks hold at most four times its bytes.
- Past that, a nested definition stays inside its parent's chunk instead of
  getting its own.
- The `flattened` line counts the files this run chunked where that
  happened. An unchanged file isn't chunked again, so a later run doesn't
  count it.

## Embed the chunks

```toml
name = "mywork"
retrieval = "hybrid"
```

`retrieval` says how search ranks the corpus, in a manifest or in a work
tree's `.codecite.toml`:

| Value | Search ranks by | `codecite index` |
| --- | --- | --- |
| `"bm25"` (default) | BM25 alone, with role weights and name boosts | embeds nothing |
| `"hybrid"` | the dense ranking fused with BM25's (see [With embeddings](queries.md#with-embeddings)) | embeds every chunk |
| `"dense"` | the dense ranking alone | embeds every chunk |

### A setting of the corpus

- It is a setting of the corpus, not of a command. The index run records it
  in the corpus file, beside the model, and `search`, `assist`, the hooks
  and the MCP server all rank that corpus the same way.
- `index` has no flag to override it, as it has none for any other manifest
  field.
- The field `embeddings`, which `retrieval` replaced, is an error that names
  `retrieval`.
- A cloned repository's `.codecite.toml` can set it too. What that adds is
  the CPU time to embed and the one download of the pinned model below.

### The model

- With `"hybrid"` or `"dense"`, `codecite index` also embeds every chunk
  with a model pinned in code: bge-small-en-v1.5 at one commit, each file
  checked by its sha256, run on the CPU.
- The first run fetches the model's files over HTTPS into
  `~/.cache/codecite/models/<sha256>/` (about 130 MB), saying so on stderr.
  Later runs make no request.
- A cached file that no longer matches its sha256 is fetched again, and
  stderr names it.

### What a run embeds

- The embedding step runs after the index is published.
- A vector is kept per chunk text, so a later run embeds only text it
  hasn't seen.
- An interrupted run keeps what it embedded.

The summary gains a line with its cost, here for a crate of 80 chunks, first
indexed and then after one file changed (release build, 22-CPU laptop at
load 8):

```text
chunks: 80 written
embeddings: embedded 80, reused 0, embedding 10.28s
...
chunks: 8 written
embeddings: embedded 1, reused 80, embedding 0.07s
```

| Counter | Counts |
| --- | --- |
| `embedded` | The texts embedded by this run |
| `reused` | The chunks that needed no new vector |
| `, removed N` | The vectors no current chunk has any more, which every run deletes |

A `bm25` run prints `embeddings: removed N that no current chunk has` when
it deletes any vectors.

The corpus records the model it was embedded with and the mode, and search
uses the vectors only while that record is there (see
[With embeddings](queries.md#with-embeddings)).

### Assist, switching back and hooks

- **Assist.** `codecite assist` and the hook's post-tool-use search rank by
  the corpus's mode too, for a corpus embedded with the binary's model.
  - Each is a fresh process, so it loads the model and embeds the query:
    about 0.25 s more than BM25's 15 ms (p90 under 0.3 s on 22 CPUs, timed
    on `codecite assist`, which the hook runs the same way; see
    `experiments/embedding-assist-latency`).
  - Unlike `search`, they never download the model: with a cache that lacks
    a file, or holds one that no longer matches its pin, they stay BM25.
  - They say nothing about the model on stderr unless `CODECITE_HOOK_DEBUG`
    is set.
- **Back to `bm25`.** A run with `retrieval = "bm25"` embeds nothing and
  removes the model record, so search is BM25 alone. The vectors that still
  match a chunk are kept, so switching to `hybrid` or `dense` again embeds
  only what changed, and switching between those two embeds nothing.
- **A git hook.** `codecite index --if-stale` reads the same
  `.codecite.toml`, so it embeds new chunks of a `hybrid` or `dense` tree,
  and counts the corpus stale while any chunk lacks a vector.

### Building with embeddings

- The model is built only with the `embeddings` cargo feature.
- Release binaries (every target under
  [Verify a release binary](releases.md#verify-a-release-binary)) are built
  with it; from source, `cargo install codecite --features embeddings`.
- The feature changes nothing until a corpus sets `retrieval` to `hybrid` or
  `dense`.
- A binary without it refuses to index such a corpus, naming the feature,
  before it writes anything, and searches one by BM25.

## Index a work tree without a manifest

```sh
cd ~/repos/myservice
codecite index
```

With no corpus named, `codecite index` indexes the git work tree that holds
the current directory, from its root, as one local source:

- what is checked out plus uncommitted changes, skipping what git ignores;
- into a corpus named after the root directory, so
  `codecite search myservice "..."` queries it;
- rewriting only the files that changed on later runs.

### Rules for the tree

- **The name.** A directory name a corpus can't take (one with a space, or
  starting with `.`) stops the run and asks for `name` in `.codecite.toml`.
  - So does a corpus of that name that already holds another tree or was
    built from a manifest, even one listing this very tree: two separate
    clones both called `app` need different names.
  - A `name` set in `.codecite.toml` that differs from the directory's is
    printed as a note, so a cloned repository can't claim a corpus name
    unnoticed.
- **Worktrees and submodules.** A linked worktree and a submodule each have
  their own root, so running inside one indexes that tree, never the
  checkout it hangs off, into a corpus of its own.
  - A worktree is named after its directory, like any tree.
  - One whose directory has the same name as the main checkout's
    (`git worktree add ../wt/app` from `app`) gets that name plus 8 hex
    digits of a hash of its root, such as `app-3f9a2c1d`, the same on every
    run from it, and a note says so.
  - A bare repository or a `.git` directory has no work tree and is refused.
- **The settings file.** A `.codecite.toml` that is a symlink is refused, so
  a cloned repository can't point codecite at a file outside it.
- **No pins.** A work tree pins nothing, so `--manifest` and
  `--print-hashes` need a corpus name.

### `.codecite.toml`

An optional `.codecite.toml` at the repository's root holds settings for it.
Every key is optional and unknown keys are errors. Committing the file is
recommended, so the settings travel with the repository:

```toml
name = "myservice-main"     # the corpus name; else the root directory's name
include = ["src/**"]        # index only these paths; everything when empty
exclude = ["vendor/**"]     # skip these paths
include_generated = false   # true indexes lockfiles, generated, vendored and minified files
max_file_size = "20 MB"     # larger files are skipped; default and maximum 1 GB
retrieval = "bm25"          # how search ranks: "bm25" (default), "hybrid" or "dense"
max_results = 50            # the most results one call returns, 1 to 500
freshness_check = true      # false: queries don't check the checkout for changes

[roles]                     # as a manifest source's roles (see the manifest's `[source.roles]`)
test = ["spec/**"]
```

| Key | What it does |
| --- | --- |
| `name` | The corpus name. ASCII letters, digits, `-`, `_` and `.`, not starting with `.` |
| `include` | Globs of paths to index, from the root; all files when empty |
| `exclude` | Globs of paths to skip |
| `include_generated` | `true` indexes lockfiles, minified files and files `.gitattributes` marks generated or vendored, which are skipped by default |
| `max_file_size` | Files larger than this are skipped as `oversized`: bytes, or a size such as `"20 MB"`. Default and maximum 1 GB |
| `retrieval` | How search ranks the corpus: `"bm25"` (default), `"hybrid"` or `"dense"`, as in a manifest (see [Embed the chunks](#embed-the-chunks)) |
| `max_results` | The most results one call returns: 1 to 500, default 50, as in a manifest (see [Set the most results per call](manifest.md#set-the-most-results-per-call)) |
| `freshness_check` | `false` turns off the check a query makes of the checkout, and its warning; default `true`, as in a manifest (see [Turn the freshness check off](manifest.md#turn-the-freshness-check-off)) |
| `[roles]` | `test`, `example` and `docs` globs that replace the path conventions (see [Set a source's roles](manifest.md#set-a-sources-roles)) |

`scip` and `scip_sha256` are refused here. A SCIP indexer runs project code,
so a repository you cloned must never be able to turn one on for you: that
opt-in lives in per-user config (#236).

To pin git repositories and documents, or to put several sources in one
corpus, write a [manifest](manifest.md#write-a-manifest) instead.

## Keep it current from git hooks

`codecite index --if-stale` indexes only when the corpus needs it:

- the corpus file is missing;
- the last run was built from another manifest (for a work tree, another
  `.codecite.toml`);
- a source changed since its last run. For a local checkout that is any
  change: a commit, a checkout, an edit, staged or not, a new untracked
  file, a deleted file. `--if-stale` looks at every file git lists, so it
  finds the edits a query doesn't look for (see
  [A stale local checkout](#a-stale-local-checkout)). It makes the
  query's check too, so whatever a query warns of, `--if-stale` indexes
  and the warning clears;
- a local checkout has no freshness record for queries, as in a corpus
  written by a codecite from before the quick check.

Otherwise it writes nothing, prints `codecite: myservice is up to date` on
stderr and exits 0. It takes a corpus name too, as
`codecite index mywork --if-stale`.

Run it from the hooks that change the checkout, in the background so git
never waits for it:

```sh
#!/bin/sh
# .git/hooks/post-commit
codecite index --if-stale >/dev/null 2>&1 &
```

```sh
chmod +x .git/hooks/post-commit
ln -s post-commit .git/hooks/post-checkout
ln -s post-commit .git/hooks/post-merge
```

- **A run already going.** When another run holds the lock, `--if-stale`
  leaves a rerun marker, `<corpus>.db.rerun` beside the corpus, prints
  `codecite: another run is indexing myservice; it will index again when it finishes`
  and exits 0.
  - Every run that holds the lock, with or without `--if-stale`, checks for
    the marker when it finishes and indexes again while it is there and the
    corpus is stale. So a commit made during a run is in the corpus once
    that run ends.
  - It reads the manifest (or `.codecite.toml`) again before each recheck,
    so an edit to it made during a run is in the corpus too.
- **No SCIP.** A hook-driven run never starts a SCIP indexer; only a
  repository trusted in per-user config may (#236).

## List corpora

```sh
codecite corpora
```

```json
{"corpora":[{"age_days":0.0,"corpus":"identity","indexed_at":"2026-10-20T22:56:30Z","max_age_days":30,"max_results":50,"pins_stale":false,"size_bytes":41594880,"sources":40,"stale":false}]}
```

`codecite corpora --for <path>` lists only the corpora with a local source
whose root contains the path (the path need not exist; symlinks are
resolved). Each entry also has `local_root`, the matched root, and
`source_names`, every source name the corpus holds.

### Staleness

`stale` is true when any source is stale by its own rule, as a query would
report it, and `stale_reason` says why for the first one:

| Source | Stale when | Then |
| --- | --- | --- |
| git, document or guidance | The index is older than the manifest's `max_age_days` | Queries refuse the whole corpus unless allowed, its local checkouts included |
| local checkout | HEAD moves or the staged changes differ after indexing, however old the index | Queries still answer and say so (see [A stale local checkout](#a-stale-local-checkout)) |

- An edit that isn't staged doesn't make `stale` true: `corpora` makes the
  same quick check a query does.
- `freshness_check` is `false` when the manifest turned that check off, and
  left out otherwise. `stale` then never reports a local checkout.

`pins_stale` is true when the manifest the corpus was last indexed from now
pins a commit or document version the corpus doesn't hold, and `stale_pins`
lists each one:

```json
{"pinned":"9f2c…","source":"identity-model","stored":["41ab…"]}
```

- Run `codecite index` again to catch up.
- `pins_stale` is left out when that manifest can't be read where it was.
- When the [license policy](manifest.md#opt-in-to-the-license-policy)
  refuses that manifest, `corpora` and the MCP server skip the pin check the
  same way rather than failing.
- A corpus written by an older codecite whose schema this build can still
  read carries a `warning` saying so, and queries print the same warning on
  stderr; `codecite index` upgrades it.

## A stale local checkout

Every query makes a quick check of each local checkout: is HEAD still the
commit that was indexed, and does git's index still stage the same content.
When either moved, the query still answers and prints one line on stderr.
Its `--json` output carries the same reason as `stale_reason`:

```text
codecite: stale: myservice (myservice: HEAD moved from 4f0c2a9d1b7e to 9a3e5c6f2d81); run codecite index
```

| Change since the index run | A query says | `index --if-stale` indexes |
| --- | --- | --- |
| A commit, checkout, merge, pull or rebase, or a reset to another commit | `HEAD moved from … to …` | yes |
| `git add`, `git rm`, unstaging with `git reset` | `staged changes differ` | yes |
| A stash or `git reset --hard` of changes that were staged | `staged changes differ` | yes |
| A stash, `git restore`, `git checkout -- <file>` or `git reset --hard` of edits that were never staged | nothing | yes |
| An edit to a tracked file that isn't staged | nothing | yes |
| A new untracked file | nothing | yes |
| A file deleted without `git rm` | nothing | yes |
| The checkout moved, was deleted or is no longer a git work tree | `can't check <path>: …` | yes |
| The corpus was written by a codecite from before the quick check | `no freshness record` | yes |

- **A query never looks at the files.** It reads HEAD and the closing
  checksum of git's index file, so the check costs the same on
  every repository. That is why it misses a change that isn't staged, in
  either direction: making an unstaged edit, or stashing or restoring one
  the index run read. Run `codecite index`, or let a
  [git hook](#keep-it-current-from-git-hooks) do it, to pick one up.
- **`git status` is not a change.** git rewrites its index file to refresh
  the file stats it caches. When that file's checksum moved, the check
  reads it and compares what is staged (each entry's path, mode, object
  id and stage), so such a rewrite stays quiet. A repository with a split
  index (`core.splitIndex`) is not read this way: any write to its index
  counts as a staged change.
- **An index file a query can't read is not checked.** A query reads
  git's index only when it is a regular file: not a symlink, a FIFO or a
  device, and not one it has no permission to open. Otherwise it checks
  HEAD alone and never reports a staged change, since no index run could
  clear such a warning. That lasts until an index run can read the file,
  even if git has replaced it with a regular one since (a `git add` does
  that to a symlink). `codecite index` says so on stderr:
  `codecite: <source>: git's index file can't be read, so queries check
  HEAD only and miss staged changes`. A `.git` that is a symlink to a
  directory, or a file naming one (a linked worktree), is read as usual.
- **To turn the check off**, set `freshness_check = false` in the manifest
  or `.codecite.toml`
  ([Turn the freshness check off](manifest.md#turn-the-freshness-check-off)),
  or pass `--allow-stale` to one query. On an index past its
  `max_age_days`, `--allow-stale` only passes that rule, and the query
  still makes the check.

- A query that fails on such a corpus prints the same line before its
  error. So `codecite def` on a symbol added since the index run, or `read`
  of a file added since, tells you the index is behind instead of looking
  like a plain miss.
- The exit code stays 1 either way.
- Run `codecite index` again to clear it.
- Any index except one that holds only local checkouts is refused once it
  is older than `max_age_days` instead, unless you pass `--allow-stale`.
  An allowed query still says the index is past its age, and then whether
  a local checkout in it changed:
  `indexed at …, more than 30 days ago; myservice: staged changes differ`.
