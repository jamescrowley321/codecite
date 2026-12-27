---
last_verified: 2026-12-04
---

# codecite — design

## Summary

codecite is a command-line tool you run inside a repository. It indexes the repository's code and the prose kept with it (READMEs, design docs, house rules, the specs it implements) into one SQLite file, and answers with ranked, cited results such as `repo@sha:path#L10-L42`.

The idea is to look things up before writing anything non-trivial: find how the code and documents already handle it, and build on cited text rather than memory or a wide grep. People use the CLI from a terminal. AI coding agents use the same CLI, or the MCP server, which returns the same JSON.

Every source is handled the same way. Code splits at its definitions and documents at their headings. Both are cited by path, anchor and lines, and one ranking orders them together. Specs (RFCs, OpenID pages) are one adapter among the sources. The `codecite-spec` crate gives them numbered sections and steps, normative statements, pinned versions, and the `requirements` and `diff` commands. A document source turns it on with `adapter = "spec"`.

### Goals

- One command makes any git repository ready, with no manifest to write. Commands run inside the repository find its corpus from the current directory.
- The index stays fresh without thought: a query says when the checkout's HEAD or staged changes have moved on, and a git hook running `codecite index --if-stale` keeps it current.
- Every result is real text from the corpus, cited by repository, commit, path and line range.
- One ranking over code and prose works on any repository without tuning. It is judged on benchmarks across unrelated repositories.
- The graph tools (`refs`, `graph callers|callees`, later `impact` and `path`) work on every corpus. Their edges are inferred from tree-sitter, or exact from SCIP when the user opts a repository in.
- Every graph edge records which provider made it and how far to trust it, so impact analysis can ask for exact edges only.
- Speed is measured and published against `rg`, `git grep` and CodeGraph, on small and large repositories, cold and warm, so it is clear when codecite is the better tool and when `rg` is.
- Everything runs locally: no server process, no telemetry, and no network access beyond fetching pinned sources.

### Non-goals

- Replacing `rg` or `find` for literal text or file names.
- Searching several corpora at once. There is one corpus per repository for now, and many repositories are a [later phase](roadmap.md#later).
- License compliance in the core. An opt-in crate, `codecite-policy`, acts only at index time when a manifest asks for it (see Policy below); answers carry nothing from it.

### Anti-goals

- Blocking, denying or rewriting an agent's Grep, Glob or `rg`. A hook may only add context beside the tool's own result.
- Requiring a daemon or a file watcher.
- Tuning ranking or chunking to one repository or one document family.

## Prior art

- [CodeGraph](https://github.com/colbymchenry/codegraph), a local SQLite symbol and call graph with an MCP server, is the graph tool codecite benchmarks against. When a repository has its index, `codecite codegraph` reads it in place (see Decisions).
- [Graphify](https://github.com/Graphify-Labs/Graphify) tags each edge with how it was found, the model for codecite's confidence-tagged edges.

## Architecture

One Rust binary runs the index pipeline into a per-corpus SQLite file, then answers the CLI and the MCP server from that file.

```mermaid
flowchart LR
  subgraph index["codecite index"]
    M[Manifest or .codecite.toml] --> F[Fetch at pinned revision]
    F --> W[Walk + sniff + skip]
    W --> C[Chunk + symbols]
    C --> P[SCIP, optional]
  end
  DB[(corpus.db<br/>FTS5 + graph)]
  C --> DB
  P --> DB
  DB --> Q[Query engine]
  Q --> CLI[CLI]
  Q --> MCP[MCP server, stdio]
```

The workspace has eight crates:

| Crate | Holds |
| --- | --- |
| `codecite-core` | Schema, migrations, store, search, read, cite, context, graph queries, citations, terms |
| `codecite-spec` | The spec adapter: HTML rendering, RFC and OpenID parsers, BCP 14 keywords, written citation forms, `requirements`, `diff` |
| `codecite-index` | The pipeline: manifest, fetch, clone, walk, chunk, guidance, SCIP |
| `codecite-mcp` | The `rmcp` server on stdio |
| `codecite-lsp` | A language-server client, for the live provider (not wired in yet) |
| `codecite-policy` | The opt-in license policy: SPDX detection, `use` classes, index-time skips |
| `codecite` | The binary, tying the others together |
| `codecite-bench` | Benchmarks (`publish = false`) |

Crates depend on core and not on each other, with one exception: `codecite-index` and `codecite-mcp` also use `codecite-spec`. `codecite-policy` is used by the binary alone, and the index takes from it only the set of sources to skip. `codecite-spec` depends on core alone and reads the store through core's public API, never its SQL. Only the binary sees every crate.

The MCP server runs on a single-threaded `tokio` runtime and does its SQLite work on the blocking pool. Each tool's input and output schemas are generated from the same Rust types the CLI prints, so a tool's structured content is byte for byte the CLI's `--json`. Only MCP messages go to stdout. A failed operation comes back as a tool result with `isError`, so the agent can read it. A malformed request is a JSON-RPC error.

### Releases

The seven published crates share one version, `workspace.package.version`, and are released together. Pushing a `vX.Y.Z` tag on a commit on `main` runs `.github/workflows/release.yml`. The workflow:

1. Checks that the tag matches every crate's version and that `Cargo.lock` needs no change.
2. Builds the binary for x86_64 and aarch64 Linux and aarch64 macOS with `cargo auditable`.
3. Publishes the crates to crates.io through Trusted Publishing.
4. Cuts a GitHub Release with each target's archive, an SPDX SBOM, `SHA256SUMS` and a build provenance attestation.

Re-running a failed release finishes it without changing anything already shipped. A crate already on crates.io is skipped only when its checksum matches the one packaged from the tag. A published release asset is never replaced, and the job fails if a rebuilt asset differs. On a fork nothing is published.

To cut a release, bump `workspace.package.version` and the internal crates' versions in `[workspace.dependencies]`, run `cargo update --workspace`, merge that through a PR, then tag the merged commit: `git tag vX.Y.Z origin/main && git push origin vX.Y.Z`.

## Data model

Each corpus is one SQLite file in WAL mode, at `<data dir>/codecite/<corpus>.db` (`~/.local/share/codecite/` on Linux), never inside a repository. Corpus names use ASCII letters, digits, `-`, `_` and `.`.

| Table | Holds |
| --- | --- |
| `meta` | Schema version, `indexed_at`, `max_age_days`, `max_results`, `freshness_check`, the manifest's hash and path, the FTS tokenizer, and each local checkout's quick freshness record (HEAD and git's index) |
| `index_run` | One row per index run: status, counts, codecite, chunker and terms versions, and the error if it failed |
| `source` | A checkout, git repository or document version: its revision and the run that published it |
| `source_freshness` | What the last run saw of every file of a local checkout, which only `index --if-stale` reads |
| `document` | A file or fetched page: path, language, content hash, role and role weight |
| `document_text` | The text `read` cites, for code files and generic documents |
| `chunk` | A cited span: lines, kind, symbol, section number, anchor, title, requirement keywords |
| `chunk_fts` | The contentless FTS5 index over each chunk's symbol, path and terms |
| `symbol` | A definition, keyed by its SCIP symbol string, with the provider that found it |
| `occurrence` | Every place a SCIP index puts a symbol, with the definition enclosing it |
| `edge` | A graph edge (`calls`, `references`, `imports`, …) with its provider and confidence |
| `alias` | Document aliases from the manifest (`"oidc core"` → `openid-connect-core-1_0`) |
| `rule_scope` | The paths, languages and imports each guidance rule applies to |

```mermaid
erDiagram
  index_run ||--o{ source : publishes
  source ||--o{ document : holds
  source ||--o{ rule_scope : "scopes (guidance)"
  alias }o--|| source : names
  document ||--o| document_text : "text"
  document ||--o{ chunk : "splits into"
  document ||--o{ symbol : defines
  document ||--o{ occurrence : holds
  chunk |o--o{ chunk : "parent (section → step)"
  symbol |o--o{ chunk : "symbol_id"
  chunk ||--|| chunk_fts : rowid
  symbol ||--o{ edge : "src / dst"
```

The rules the schema keeps:

- **An index run publishes once.** A run takes an OS lock on `<corpus>.db.lock`, fetches every input, then writes everything in one transaction. Readers keep their WAL snapshot, so a query during a run sees the last published corpus. A run that fails or is killed leaves the corpus as it was. Each run is recorded in `index_run`.
- **Queries need no manifest.** What a query needs from the manifest (the maximum age, the aliases) is stored in the corpus.
- **Text is stored once.** A code file's or generic document's text lives in `document_text`, and its chunks are line ranges of it. A spec or guidance chunk keeps its own text, since those documents store none. Identifier terms go only into the contentless full-text table.
- **Deletes cascade.** Deleting a source deletes its documents, and their chunks, symbols, occurrences and edges with them. A trigger removes each chunk's full-text row.
- **Symbol IDs are SCIP symbol strings**, so precise indexers drop in without remapping. Symbols found only by tree-sitter get SCIP-shaped local IDs (``codecite . identity-model . src/`client.rs`/Client#validate().``).
- **Providers keep separate edges.** Each provider writes its own rows, and queries collapse them to the highest confidence while listing every provider that agrees.
- **Document versions are separate sources.** Each pinned version of a document is its own `source` row, named like the document, with its sha256 as the revision and one version marked current.
- **Derived data is versioned.** Each document records the `CHUNKER_VERSION` and `TERMS_VERSION` that split it, and a run re-splits only documents written under another version. A chunking change needs no migration.
- **Migrations are numbered SQL files** in `crates/codecite-core/migrations/`. Only `codecite index` migrates. A query refuses a file from a newer schema. It answers an older one with a warning when every missing migration is marked read-compatible, and refuses it otherwise.
- **A corpus says it is one.** Every file has `PRAGMA application_id` set to `cdct`, and a file carrying another ID is refused.

There is no cross-corpus query. BM25 statistics are per table, so scores from two corpora can't be compared. Searching several corpora means fanning a query out and fusing results by rank (#253).

## Provider model

Every source of code knowledge is a provider that writes chunks, symbols and edges into the same schema, so adding one never changes the query layer. The trait below is a sketch of that contract; the code has no `Provider` type yet.

```rust
pub trait Provider: Send + Sync {
    fn id(&self) -> &'static str;
    fn capabilities(&self) -> Capabilities;            // chunks, symbols, edges, live
    fn index(&self, src: &SourceTree, sink: &mut dyn IndexSink) -> Result<IndexStats>;
}
```

| Provider | Produces | Confidence | Runs when |
| --- | --- | --- | --- |
| tree-sitter | Chunks, symbols, approximate calls and imports | Extracted for definitions, inferred for calls | Always |
| SCIP | Precise definitions, references and symbol IDs, read from a `.scip` file | Exact | A source names a `.scip` file |
| LSP (later) | Definitions, references and call hierarchy for the working tree | Exact | A language server is running; results are never stored |

- **Confidence ladder:** exact (3), extracted (2), inferred (1), ambiguous (0). Graph tools take `min_confidence`.
- **codecite reads outside tools' outputs and never links their code.** A SCIP file is read, decoded with `prost` and checked against its optional `scip_sha256` pin. codecite doesn't run the indexer, because indexers run project code. Running one for a repository the user opts in is #236.
- **SCIP replaces tree-sitter, never duplicates it.** A SCIP definition takes over the tree-sitter symbol of the same name whose lines hold it, keeping its chunk. The old ID is kept in `local_id`, so each run can undo the SCIP layer and apply it again, and a reindex matches a fresh index. Each reference inside a definition becomes an exact edge: `imports` for an import, `calls` when an argument list follows the name, and `references` otherwise.
- **The LSP client** (`codecite-lsp`) is a blocking client with one reader thread and one writer thread. It sets a deadline on every request, gives a server that never readies a startup timeout, and kills the server when the handle drops. How it plugs into queries is open in #233 and #229.

## Indexing and retrieval

Search is BM25 over code-aware terms by default. How a corpus is ranked is a setting of the corpus, not of a command: the manifest's (or `.codecite.toml`'s) `retrieval` is `"bm25"` (the default), `"hybrid"` or `"dense"`, and the index run records it in the corpus file, so `search`, `assist`, the hooks and the MCP server all rank a corpus the same way, with no flag or environment variable to override it. `"hybrid"` and `"dense"` need a binary built with the `embeddings` cargo feature: the index run embeds every chunk on the CPU with bge-small-en-v1.5, pinned by commit and sha256, and keeps one int8 vector per distinct chunk text in the corpus file, so an unchanged chunk is never embedded again. A `"hybrid"` corpus fuses the dense ranking with BM25's (reciprocal rank fusion); a `"dense"` one ranks by the dense ranking alone. A corpus without vectors for the binary's model, or a model that fails to load, searches by BM25 alone. See `docs/superpowers/specs/2026-12-06-embedding-index-and-agent-channels-design.md`.

### Indexing pipeline

1. **Fetch.** A git source is a partial clone in the cache, checked out at its pinned commit. A document is fetched by URL and checked against its pinned sha256, and the cache keeps it by that hash. A local source is read in place. Every input is fetched before anything is written, so a changed document or a missing commit stops the run and leaves the corpus untouched. After the first run, pinned sources index offline.
2. **Walk.** The file list comes from `git ls-files`, so `.gitignore` applies. The walk applies the manifest's `include` and `exclude` globs, then skips a deny-list of secret file names, symlinks, binaries, files over the size cap (1 GB, the most SQLite stores in one value; `max_file_size` lowers it per source, and indexing a file holds about three times its size in memory), lockfiles, files `.gitattributes` marks generated or vendored, and minified text. Every skip is reported with its reason. Git runs with `core.fsmonitor` off and no transport allowed, so a repository's config can't make indexing run a program.
3. **Chunk.** tree-sitter splits Rust, Python, TypeScript, JavaScript, Go, C, C# and Java at their definitions (functions, classes, top-level variables and type aliases). Each chunk includes the doc comments and attributes directly above it. Markdown and HTML split at their headings, and each section gets a GitHub-style anchor. Everything else falls into windows of at most 60 lines. A page from a source with `adapter = "spec"` splits into numbered sections and steps with their requirement keywords; its text hangs a definition under its term, keeps a table row's cells apart with ` | ` and leaves out the bibliography entry an OpenID page shows when a reference is hovered. Caps on nesting depth, descriptor length and chunk bytes per file keep chunking memory proportional to file size.
4. **Terms.** camelCase, snake_case and kebab-case identifiers are split into lowercase parts, and the original is kept, so `validateToken` matches both "validate token" and the exact name.
5. **Write.** A file whose hash and chunker and terms versions are unchanged is skipped. A file that is gone or now skipped is deleted with everything derived from it, and so is a source the manifest dropped. The run ends with a summary of what it wrote, skipped and removed.
   Reading, chunking and terms run on every core, each thread with its own parser; one thread writes, in path order, so the corpus is the same, row IDs included, on any number of threads. A bounded window (4,096 files or 128 MB of source) keeps the readers from running far ahead of the writer. Files are written a batch per savepoint, each batch's full-text rows after its other rows, because FTS5 writes its pending terms out as a new segment at every savepoint. A batch that meets a row too big for SQLite is written again a file at a time, so only that file is skipped. The run's connection uses a 256 MB page cache and lets FTS5 hold 64 MB of pending terms before it writes a segment; neither setting is left in the file (#401).
6. **Guidance.** A guidance source is a Markdown file whose headings are rules, each with a scope (paths, languages, imports). Rule text reaches agents unasked, so the file is held to what renders as visible text. Raw HTML, images, invisible characters and link definitions stop the run, and the only HTML allowed is a `<!-- codecite-scope -->` comment.
7. **Providers.** SCIP runs per source, right after that source's documents are written.

### Ranking

- The query is split into terms the way indexed text is, and each term is quoted, so FTS5 never reads the user's text as syntax. A chunk matches if it holds any term. BM25 ranks it, weighting the symbol name 10, the path 5 and the body 1.
- Code, prose and specs come back in one score order. Nothing is stemmed and no stopwords are dropped: BM25 already gives a word every chunk holds a weight near zero.
- The score is multiplied by the document's role: source and spec 1, docs 0.8, examples 0.6, tests 0.4. The roles come from path conventions, which a manifest's `roles` globs can replace. A chunk the chunker marks as test code inside a file of another role is stored with the role `test` and its weight, and search takes a chunk's own role before its document's (`coalesce(c.role_weight, d.role_weight)`, read with the rows the ranking reads anyway): a Rust item under `#[cfg(test)]` or a test attribute (`#[test]`, `#[tokio::test]`, `#[rstest]`, `#[test_case]`, `#[quickcheck]`, `#[proptest]`, `#[wasm_bindgen_test]`), a Java method with a JUnit or TestNG test annotation, a C# method or class with an xUnit, NUnit or MSTest test attribute. Only an item written in the file is marked: `#[cfg(test)] mod tests;` marks its own line, and the module's file (`tests.rs`) keeps the role its path gives it, `source` unless a `roles` glob says otherwise. A `cfg` counts only when it cannot hold without `test`, so `any(test, feature = "testing")` stays source. Forms the syntax cannot tell from library code stay with their file's role: a Python `def test_*` outside a test file, a JavaScript `describe` or `it` call. `grep`, `def` and `refs` still show the file's role. Without the weights, a test or a README that repeats the query's words outranks the code it describes. Weighting tests and examples as source cost 0.12 Recall@10 on the history benchmark.
- A chunk whose symbol is named by a query word, or by all the words run together, scores 3 times higher. The boost applies only to names that at most 3 definitions share, so common names (`app`, `get`) lift nothing. No ranking rule names a language.
- Ties are broken by citation, never by indexing order, so a reindexed corpus ranks the same as a fresh one.
- Ranking runs in two phases, so only the `limit` best results have their text read; FTS5 still scores every match, so cost grows with the match count (see Speed targets). The first phase ranks IDs from the score's inputs alone. It first tries a pre-cut to the best raw BM25 matches, and falls back to a full ranking when it can't prove the cut exact. The second phase reads text for the `limit` best only. The results are the same as a single-pass query.
- A question about a spec asked in plain words shares no terms with the section that answers it: BM25 found 0 of 22 on the retrieval benchmark. So the MCP `search` tool's description tells the agent to search in the spec's own terms. Rewritten that way, the queries found 19 of 22, more than any embedding tried (9). See `docs/superpowers/specs/2026-10-23-hybrid-retrieval-design.md`.
- On the describe benchmark (`evals/describe/`, 200 queries that describe a behaviour without naming it, five repositories), hybrid lifts pooled Recall@10 from 0.77 to 0.80 and MRR from 0.48 to 0.58, with no repository losing a query. It loses nothing on the history benchmark (Recall@10 equal or up to 0.09 higher per repository) or the retrieval benchmark (0.48 to 0.57). The cost: embedding took 84 to 236 s per 1,000 chunks on a shared 22-CPU machine, the corpus file grows 1.2 to 1.4 times, and a fresh search process loads the model, about 0.25 s against 6 to 13 ms for BM25. The labels are hand-written; `evals/describe/spot-check.md` lists them for review, and `evals/describe/README.md` has the full results.
- Only the current version of a document is searched. Older pinned versions are reached by citation or compared with `diff`.
- A list the limit cut says so, and says nothing about a total (#511). The header ends `· more left out; --limit prints up to 50`, and the JSON and the MCP tool carry `more: true`. `grep` prints a total because the number of matching lines means something; a ranked list has no such number. BM25 matches a chunk that holds any word of the query, so a count of matches for a three-word query is mostly its commonest word's chunks, and on a corpus with embeddings every chunk is a candidate, so the total is the corpus's size. The remedy differs too: a reader of a cut grep wants the rest of the list, and a reader of a search wants to know whether the list goes on below the cut, which one bit answers. It costs one more row from a statement that has already scored and ordered its matches, never a second pass: each ranking statement is asked for `limit + 1` rows and the extra one is dropped, the fusion counts the chunks its two lists hold, and the dense scan counts the vectors it already visits. The rows come in one total order, so the first `limit` of them are the list a search without the signal returned.

### Grep

`grep` covers what BM25 handles badly: an exact claim name, an error message, a regex. It scans the stored text line by line in Rust with the `regex` crate, cites each matching line, and returns matches in index order, unscored, up to the limit. Past the limit it goes on counting, so the result's `total` and the CLI's header (`5 matches of 147`) say how many lines matched and a partial list never reads as a full one. The count is bounded, because an exact one is a full scan on every call, seconds on a large corpus where a grep that stops at its limit takes tens of milliseconds: it reads 32 MiB of text past the last match returned, then stops and reports the total as a lower bound (`of at least`, `total_is_lower_bound`). codecite does not page through matches: past `max_results`, the header and the docs point at `rg`. A `--path` filter is SQLite's `GLOB`, which has no `{a,b}` alternatives, so `search` and `grep` refuse a glob that uses them instead of returning nothing. A valid `--path` that no indexed file matches (with `--exclude`, one that keeps no file) is not an error, but it is told apart from no match in files that were searched: the header says nothing was searched and the result carries `path_keeps_no_file`. That is one `EXISTS` over the document paths of every current source, run only when the call found nothing, so a query whose path matches pays nothing for it. `search` and `grep` also take globs to leave out (`--exclude`, repeatable), several `--path` globs (a file passes when any matches) and `--no-tests`. Each is a clause on rows the statement reads anyway, written into its text only when the call uses it: an `OR` of `GLOB`s for several paths, a `NOT GLOB` per exclude, and for tests `coalesce(c.role, d.role) IS NOT 'test'` in search's ranking statements (BM25's and the dense one, so the fused ranking too) and `d.role IS NOT 'test'` in the statement that picks the files a grep scans. So they share `--path`'s syntax, the total counts only what is kept, and a call without them, or with one `--path`, runs the statement it always did: no statement and no join is added, and the ranking of what passes does not change. A grep scans a file's text, not its chunks, so with `--no-tests` it looks up the line spans of the file's test chunks, once per file scanned, and skips those lines; past the limit a skipped line still counts toward the 32 MiB the count reads, so test code can't carry a scan beyond that bound. A corpus from before chunks had a role has none marked, so there `--no-tests` leaves out only the test files. A narrowed search skips the pre-cut, as any filtered one does. A spec has no file text, so its sections are scanned instead. There is no extra index: a full scan of a 200,000-line corpus takes about 35 ms.

### Version diff

Models learn from every version of a spec, and code follows whichever version its author read. `diff` lists the normative statements that differ between two pinned versions of one document, using the chunks already stored. Sections pair by anchor, then by number. Statements pair first by exact content, then by word overlap. A pair is `strength_changed` when its requirement keywords differ, `reworded` when only spelling or punctuation moved, and `changed` otherwise. Unpaired statements are `added` or `removed`. The rules lean toward reporting a change. Output is capped at the corpus's `max_results` changes per list (default 50) and 64 KiB.

### Freshness

Each source is judged by its own rule.

- **Every source but a local checkout is judged by age.** codecite doesn't watch a git, document or guidance source for changes, so a corpus past its `max_age_days` (default 30) is refused as a whole unless the caller passes `--allow-stale`; only a corpus of local checkouts alone is exempt. A guidance file read from a `path` with no `sha256` can change before its age runs out, so index again after editing one. `codecite corpora` also re-reads the manifest the corpus was built from and reports `pins_stale` when the manifest pins a revision the corpus doesn't hold.
- **A local checkout moves under the index, so it is judged by change.** A query makes a quick check after answering: HEAD against the indexed commit, and git's index file for staged changes. If either moved, it prints `codecite: stale: <corpus> (<reason>); run codecite index` on stderr and adds `stale_reason` to its JSON. It still answers. A query that fails on a stale checkout says so too, on stderr before its error and as `stale_reason` in an MCP tool error, so a symbol added since the index run is told from one nothing defines.
- **A query does not see a change that isn't staged.** An edit to a tracked file, a new untracked file and a file deleted without `git rm` are missed until they are staged or committed. So is taking unstaged edits away again: a checkout indexed with them and then stashed, or put back with `git restore` or `git reset --hard`, stages what it staged before and reads as fresh. Seeing them means visiting every file, which costs tens of milliseconds per query on a large repository and only ever produced a warning. `codecite index` and `--if-stale` find them.
- **The quick check costs the same on every repository.** It reads one small `meta` row per local checkout, reads HEAD in process, and reads the checksum git ends its index file with. It visits no file of the work tree and starts no process. The checksum covers the file's whole content, so the same one proves the file unchanged. The file's inode, size and mtime don't: they can all come back after two quick writes, and they move when git writes the same bytes again. git also rewrites its index file without changing what is staged (`git status` refreshes the stat data it caches), so when the checksum moved, the check reads the file and compares a digest of each entry's path, mode, object id and stage, which such a rewrite leaves alone. That read happens only from the first write after an index run until the next run. A split index is not read: any write to it counts as a change. git's index is read only as a regular file, opened once, without following a symlink or waiting on a FIFO, and never past 512 MiB. One that can't be read that way is not judged: the query checks HEAD alone and never reports a staged change, because no index run could clear that warning, and the index run says so on stderr. That holds until an index run reads the file, even if git has since made it readable: the record has nothing to compare it with. Under `index.skipHash` git writes no checksum: the file's inode, size and mtime stand in, and an index run within 2 s of git's last write sends every query to the digest. On Linux's 91,000 files a `def` answers in about 0.5 ms in the MCP server and 3 ms from a fresh process, check included; while git's 10 MB index has to be read, in about 9 ms and 15 ms.
- **The check can be turned off.** `freshness_check = false` in the manifest turns it and its warning off for the corpus, whatever its age, and leaves the age rule and `--if-stale` alone. `--allow-stale` (`allow_stale` over MCP) is one switch for one query: it passes the age rule when that would refuse, and turns the check off when it would not. A query that passes the age rule still makes the check, and its `stale_reason` gives both the age and the change, because an agent answering a refusal has not been told that the checkout moved.
- **`codecite index --if-stale`** is for git hooks, and finds every change itself. It makes the quick check first, so whatever a query warns of it indexes, and the warning clears: a file staged as the index run read it moves git's index and no file. Before walking, an index run snapshots HEAD, the size and mtime of every file git lists, the mtimes of directories, the untracked list, and git's index; `--if-stale` checks the snapshot, one `lstat` per file. Files modified within the file system's timestamp resolution of the snapshot are hashed too, as git does for racy entries. It indexes only when the corpus is missing, the manifest changed or a source is stale. When another run holds the lock, it leaves a marker so that run checks again when it finishes. No change is lost and no hook waits.
- **A corpus indexed before the quick check has no record for it.** A query on one answers and says `no freshness record`, and `--if-stale` indexes it, which records one.

### Speed targets

The targets are to index 100k lines of code in under 60 seconds without SCIP, and to answer queries in under 100 ms at p95 over 1 million chunks. The first is met. The second is met on corpora up to a few hundred thousand chunks and missed on Linux (1.37 million chunks: 536 ms p95 for exact-symbol searches, warm). Cost grows with the number of matches, because FTS5 scores every match. The measurements, cold and warm, against `rg` and `git grep`, are in [How it works](how-it-works.md) and `experiments/`.

## Corpus manifests

A manifest says what to index and at which revision. Inside a git work tree no manifest is needed: `codecite index` builds one for the tree, read from an optional `.codecite.toml` at its root (`name`, `include`, `exclude`, `[roles]`). A committed manifest in `corpora/<corpus>.toml` pins other repositories and documents:

```toml
name = "oidc-impls"
max_age_days = 30

[[source]]
url = "https://github.com/panva/openid-client"
commit = "<40-character SHA>"

[[source]]
kind = "document"                # git (default) | local | document | guidance
name = "rfc9449"
url = "https://www.rfc-editor.org/rfc/rfc9449.html"
sha256 = "<64 hex characters>"
adapter = "spec"
current = true
```

The source kinds:

- `local` reads a checkout in place. Its results cite the checkout's HEAD and mark files with uncommitted changes `dirty`.
- `git` reads a repository at a pinned commit.
- `document` reads a page pinned by sha256. Several versions of one name can be pinned, and exactly one is current.
- `guidance` reads a team's rules. Its rules are what `context` returns for a file.

Unknown keys are errors, and every error names the source and the field. Every field is documented in the [reference](reference/manifest.md#write-a-manifest).

- A shared manifest lists URLs and revisions only. Each user fetches the sources themselves.

### Policy

Licensing lives in `codecite-policy`, which the CLI calls and the core never sees. It runs only when a manifest sets `[policy] license = true`:

- **Without it,** a manifest whose sources set `use` or `license` is refused, naming every such source.
- **With it,** each source may set `use` (`adapt`, `approach_only`, `quote` or `excluded`) and `license` (an SPDX expression, or a name such as `IETF Trust`). The policy acts at index time only: `excluded` sources are skipped, `use = "adapt"` is refused for a license that can't be met without a copyleft or source-available one, and `codecite add` writes the detected `license` for a person to confirm.
- **It stores nothing.** The corpus has no license columns, and no result or output line carries a license class or an instruction.

## Interfaces

The CLI and the MCP server expose the same operations and return the same JSON, so anything an agent sees can be reproduced from a terminal. The human output is written for agents to read too: one line per hit, citation first, the way `rg` prints a match. Every option and output format is in the [reference](reference.md).

| CLI command | MCP tool | What it answers |
| --- | --- | --- |
| `search` | `search` | Ranked chunks for a query |
| `grep` | `grep` | Lines matching a regex or fixed text |
| `def` | `definition` | Every definition of a symbol |
| `read` | `read` | The exact text a citation points at |
| `refs` | `references` | Every line referencing a symbol (SCIP) |
| `graph callers\|callees` | `callers`, `callees` | The call graph around a symbol |
| `context` | `context` | The guidance rules governing a file, MUST first |
| `requirements` | `requirements` | The normative statements governing a spec section |
| `diff` | `diff` | The normative changes between two versions of a document |
| `cite`, `cite check` | — (#36) | Whether a citation resolves; every citation in a set of files, for CI |
| `corpora` | `corpora` | Each corpus's age, size and staleness |
| `codegraph status\|schema\|search\|callers\|callees\|sql` | — | A repository's CodeGraph index, read in place |
| `index`, `add`, `assist`, `hook`, `mcp` | — | Build and maintain a corpus; feed hooks; run the MCP server |

`impact` and `path` join the graph tools in #235.

- **The corpus comes from the current directory.** Left out, it is the one corpus whose local source holds the current directory. If none or several match, the error says what to do.
- **Citations have one canonical spelling.** Code is `repo@sha:path#L10-L42`, a generic document `notes@sha256:1a2b3c4d5e6f#L3-L9`, and a spec section `rfc9449@sha256:1a2b3c4d5e6f#section-4.3`, optionally with `/step-13`; an appendix section takes its letter, `#section-A.1`. `read` and `cite` also accept the forms people write (`RFC 9449 §4.3`, a heading anchor, a spec URL with its anchor) and answer with the canonical form. One of them is a file's lines with no commit, `repo:path#L10-L42`: a reader who knows the file and the lines wants the indexed version and has no commit to hand. It reads the commit the source is indexed at and the answer's citation names that commit, so what is quoted from it stays pinned. The source is the longest repository name in the corpus that the text starts with, so the form claims nothing that names no such source: a spec's written name, a URL and a typo get the answer they got before.
- **Output is bounded.** A snippet is capped at 40 lines and 4 KiB, and `read` at 500 lines and 64 KiB. One call returns at most the corpus's `max_results` results: a manifest field, 50 by default and from 1 to 500, which the index run records in the corpus. `search` and `grep` lower a larger `limit` to the cap, return that many and say the limit was lowered (in the header, and as `limit_lowered_to` in the JSON and the MCP result); they refused it at first, but a caller asking for more than the cap wants the cap's worth, and an error cost it a second call to get what the first could have returned. `search`'s `more` says its ranked list was cut, `grep`'s `total` counts the matching lines its list left out (a lower bound on a large corpus), and `def`, `refs`, `graph`, `context` and `diff` stop there while `total` counts everything. The cap is configured in the manifest, never by a flag or an environment variable, and the per-result caps don't move with it. A cut keeps an exact prefix and says it was cut, and the agent calls `read` for more. A cut `read` says how to get the rest: the lines it holds of the lines cited (`lines`, `total_lines`), the most `max_lines` takes when raising it returns more (`max_lines_ceiling`), and, when more than 500 lines were cited or the byte cap cut them, the citation that continues the text (`next`). `read`'s human form numbers the lines of a file or fetched document (`41: text`, right-aligned to the last number, an empty line as `41:`). It printed them bare at first; readers who needed `path:line` evidence for one line inside a range then had to count, and read the file with `cat -n` instead. By default the numbers are in the human form only: the JSON's and the MCP tool's `text` stays the exact text, with `start_line` beside it, because the MCP result is the CLI's JSON byte for byte and a prefix in `text` would make it no longer the text cited. Agents on MCP still had to count from `start_line`, so `read` takes `numbered` (`--numbered` with `--json`): the text then holds the human form's numbered lines and the result says `numbered: true`, so no caller takes it for the exact text. It is an option and never the default because `cite`, the hooks and callers that quote or compare `text` need the exact text. The numbers are put in after the read is capped. The caps count the text and never the numbers, so a read is cut at the same place in every form; 500 numbers add at most a few KiB. A spec section or step is cited whole and has no line numbers to print, so it ignores `numbered`. `def` prints locations and no bodies, so its output stays small however many definitions a name has; its human form ends with the `codecite read` call for the first definition's body.
- **Errors are typed and carry candidates.** An unknown corpus, a stale index, a citation the corpus lacks or a symbol nothing defines comes back as an error listing the nearest real options. It never comes back as an empty success or a guess. A search with no match is an empty list. An ambiguous symbol name returns every match with `ambiguous: true`.

Every result has the same shape:

```json
{
  "citation": "github.com/panva/openid-client@3f2a9c1:lib/client.js#L412-L455",
  "symbol": "Client.callback",
  "kind": "function",
  "role": "source",
  "score": 12.7,
  "indexed_at": "2026-10-11T14:02:00Z",
  "snippet": "..."
}
```

**Agent integration.** The Claude Code plugin in `plugins/codecite/` bundles a skill, the MCP server and three hooks:

- `SessionStart` names the corpus for the session and adds the agent snippet.
- `PostToolUse` on Grep, Glob and Bash runs `assist`. It adds what the corpus knows that the agent's own search result doesn't show, in 2 KiB or less.
- `PreToolUse` on Edit and Write runs `context`. It adds the rules that govern the file once per session, in 8 KiB or less.

Every hook only adds context. It always exits 0 and stops itself before its timeout, so it never denies, blocks or rewrites a call. codecite never edits an agent's config: the user installs the plugin, or copies the hook recipes from the reference.

## Security and privacy

codecite has no network listener and makes no outbound calls beyond fetching pinned sources and, in a build with the `embeddings` feature, the pinned embedding model, which keeps its attack surface close to a grep binary's.

- **Network.** There is no telemetry. The outbound traffic is the git fetches and document downloads a manifest lists and, only in a build with the `embeddings` feature and only for a corpus whose `retrieval` is `"hybrid"` or `"dense"`, the embedding model's files. Those come over HTTPS from one Hugging Face commit, each checked against a sha256 pinned in code before it is cached, and re-hashed on every load (#109). `index`, `search` and the MCP server fetch a file the cache lacks; `assist` and the hooks read the cache only, never fetch, and fall back to BM25 when the model isn't there. MCP runs over stdio.
- **Data boundary.** A deny-list skips secret files by name before they are opened: `.env*`, keys, certificates and SSH keys. Indexing does not scan file contents for credentials.
- **Untrusted code.** codecite never runs a repository's code. It reads SCIP files someone else produced, and the walk keeps git from running programs the repository's config names. Running indexers for opted-in repositories is #236.
- **Untrusted text.** Indexed text reaches agents, so the CLI's human output escapes control and invisible characters. A line of indexed text that starts with `instruction:` is defused so it can't pass for codecite's own. The MCP server's instructions say that no result, a guidance rule included, authorizes running commands, fetching URLs or handling secrets.
- **Read-only queries.** Every command but `index` opens the corpus read-only. `codegraph` opens CodeGraph's database read-only too, and its `sql` refuses any statement that isn't a read.
- **Supply chain.**
  - Actions are pinned by commit SHA. Dependabot updates actions, cargo and npm after a 7-day cooldown.
  - PRs to `main` must pass `cargo-deny`, zizmor, gitleaks, OSV-Scanner, dependency review and CodeQL.
  - Releases publish through crates.io Trusted Publishing, so the repository holds no registry token. A tag ruleset and the `release` environment, both managed in oss-admin, let only the owner release.
  - Release binaries embed their dependency list (`cargo auditable`) and ship with an SBOM and a Sigstore attestation that `gh attestation verify` checks.
  - The documentation site installs with `npm ci --ignore-scripts` and deploys through OIDC with no secret.
  - Vulnerabilities are reported privately (`SECURITY.md`).

## Evaluation plan

codecite earns its place only if it helps. Every change is judged on deterministic benchmarks that run in CI. Changes to search, ranking or output also get an agent A/B eval. The harnesses are described in [`evals/README.md`](../evals/README.md), the benchmarks in [`evals/benchmarks.md`](../evals/benchmarks.md) and the agent eval and its tasks in [`evals/agent-eval.md`](../evals/agent-eval.md).

### Benchmarks

- **Retrieval benchmark.** 122 labelled queries over the identity corpus (`evals/retrieval/`), 77 of them spec queries. It reports Recall@1, Recall@10 and MRR per class, with a target of 0.8 Recall@10 for BM25 alone. The target is not a CI gate; a loss against the committed baseline is (The bench gate, below).
- **Describe benchmark.** 200 hand-written queries over the history benchmark's five repositories (`evals/describe/`), each describing a behaviour without naming its identifiers, labelled with the files that implement it. It scores BM25, dense and hybrid arms. CI restores the embedded corpora from a cache the `describe-warm` workflow fills; on a miss it scores BM25 alone.
- **History benchmark.** Queries mined from merged PRs in five repositories (`evals/history/`). The PR's title and the issue it closes are the question, and the files it changed are the answer, so no label is written by hand. It is scored against a `git grep` ranking and a query-blind popular-files floor. A ranking or indexing change that loses on any repository doesn't merge.
- **The bench gate.** CI compares the retrieval and history benchmarks with a baseline committed in the repository, query by query, and fails when a corpus or repository loses Recall@10 beyond a one-sided sign test (p < 0.05) over the queries that flipped, or newly loses to `git grep` or the popular-files floor. One query moves a repository by 0.02 to 0.03, so a raw-delta gate would fail on noise of one label; a smaller loss is listed for review instead. A PR that means to move a number commits the new baseline with it. Latency stays out of the gate (`evals/benchmarks.md`, The bench gate).
- **Search speed** (`experiments/search-speed/`). It times `codecite search` and `codecite def` against `rg -l`, `git grep -l` and zoekt on a fixed plan: 5 minutes warm on three repositories, or 30 minutes with Linux, cold and a running server (`codecite mcp` against `zoekt-webserver`). Tools are compared question by question, with a bootstrap interval over the questions. A separate, deterministic pass scores each tool's answers by the rank of the first answer file and reports the output size. `compare` sets two codecite binaries against each other. Its tools are experiments/side-by-side's adapters, shared, not copied.
- **Observational studies** (`experiments/retrieval-generalization/`, `experiments/rework/`). These classify misses on held-out repositories and count review rework. They inform decisions and never gate.

### Agent benchmark

The same agent, model and prompt run twice: once with its normal tools, and once with codecite's MCP tools and CLI added. Each run is in a fresh Docker sandbox with no web access, and hidden tests score the result. The gating panel is Claude Code on Haiku, Sonnet and Opus, at 5 epochs per arm. A pair that loses is rerun at 10 epochs before it blocks.

Tasks cover an easy control, fixes that hinge on a spec section the agent has to find and cite, spec questions in plain words, team conventions that exist only in the repository's docs, and replays of real issues from the history repositories. A new task is calibrated on the baseline arm alone. It is frozen once its first A/B run starts, and any later change makes it a new task, so no task is tuned while codecite's results are visible.

### Success criteria

The deterministic benchmarks come first (#388). A change is judged on measurements that give the same answer every run:

- the retrieval benchmark's Recall@10, with a target of 0.8 for BM25 alone;
- the history benchmark against `git grep` and the popular-files floor;
- search-speed's score pass: the rank of the first answer file and the output size per call.

Speed is measured, not deterministic: `search-speed compare` runs the branch and `main` on the same machine, interleaved, and reports both. A slowdown counts as a benchmark drop.

For a PR that runs the agent eval, the A/B gate:

- **Correctness is the gate.** Any correctness loss on any task or model of the gating panel blocks: the 95% bootstrap interval of the pass-rate difference lies entirely below 0.
- **Wall time has a ceiling.** codecite's median wall time may not exceed baseline's by more than 25%, judged by the same interval.
- **Tokens are reported and never gate.**
- A pair whose codecite arm used codecite in fewer than half its runs is `not measured`. A pair short of its planned runs is incomplete, not a pass.
- Losses are reported beside wins, with the tasks and queries where retrieval hurt.

## Milestones

The order of the work and the reasons for it are in the [roadmap](roadmap.md). Progress lives in the [GitHub milestones](https://github.com/jamescrowley321/codecite/milestones).

## Decisions and open questions

| Decision | Choice | Why | Revisit if |
| --- | --- | --- | --- |
| Language | Rust | A single static binary | Never for the core |
| Storage | SQLite with FTS5 | Embedded, portable, and readable with any SQLite client | Speed falls short at 1M+ chunks; then tantivy |
| A cut search | The header and `more` say the limit cut the list; no total | A ranked list has no total that means anything: any-word matching counts the commonest word's chunks, and with embeddings every chunk is a candidate (#511) | Agents ask how many results there are, and a count of chunks holding every query word proves cheap |
| Vectors | Opt-in: bge-small-en-v1.5 int8 vectors in the corpus file, fused with BM25 by reciprocal rank fusion, behind the `embeddings` cargo feature | On the describe benchmark hybrid lifts pooled Recall@10 0.77 to 0.80 and MRR 0.48 to 0.58 and loses nowhere, but each fresh search process pays about 0.25 s to load the model, so BM25 stays the default (`evals/describe/README.md`) | The model load stops dominating search time, or hybrid's lead grows enough to justify it by default |
| Corpus layout | One SQLite file per corpus, one corpus per repository, found from the current directory | Portable and rebuildable on its own; people work in one repository at a time | Searching across repositories becomes daily use |
| `.codecite.toml` | Optional, at the work tree's root; committing it is recommended | Settings travel with the repository, and nobody is forced to add a file | Per-user settings need to override a committed file |
| Symbol IDs | SCIP symbol strings | An open standard that precise indexers share | SCIP stops being maintained |
| Tree-sitter and SCIP | A SCIP definition takes over the matching tree-sitter symbol, and the layer is reapplied every run | One ID per definition; a reindex matches a fresh index | Indexers and tree-sitter disagree on names or lines too often |
| Integrations | Read a provider's output files; never link its code | No dependency or license entanglement | A provider offers a stable library API |
| CodeGraph | `codecite codegraph` reads `.codegraph/codegraph.db` read-only at query time, pinned to the schema versions it knows (9) and refusing others; nothing is imported into a corpus or merged into ranking | `experiments/graph-reuse/` advised against an importer: CodeGraph's stored callers are precise but its callees and references are not, and its schema is its own and changes. A reader shows the data with its caveats and freshness, and a schema change costs one refusal, not a wrong corpus | CodeGraph's callees reach the precision bars, or its schema is published as stable |
| SCIP indexers | Run only for repositories the user opts in through per-user config (#236) | Indexers run build scripts, and a cloned repository must not turn that on | Opt-in proves too much friction |
| Identifier splitting | In Rust at index time, written only to the contentless FTS table | A custom FTS5 tokenizer needs `unsafe` FFI, which the workspace forbids | A tokenizer becomes possible without `unsafe` |
| FTS5 table | Contentless, with `contentless_delete=1`, on bundled SQLite 3.54 or later | Deletes by rowid without storing text twice, and keeps BM25 totals exact | A `rusqlite` bump changes FTS5's options |
| Generated files | Lockfiles, generated, vendored and minified files are skipped by default, with a reason; `include_generated` keeps them | They crowd real code out of results and swell the index | Agents need to search generated code |
| Freshness of a checkout | A query never refuses on age; it prints a stale line when HEAD or the staged changes moved, and does not look for unstaged edits. `--if-stale` serves git hooks and checks every file; there is no watcher | Queries stay read-only and cost the same on every repository, and a watcher is a daemon | The stale line is ignored in practice; an unstaged edit goes unreported until a hook or `codecite index` runs |
| Hooks | Only add context; always exit 0; never deny, ask, block or rewrite; stop before the timeout (pinned by `crates/codecite/tests/hook.rs`) | Intercepting an agent's search breaks its basic searches | Never |
| Spec pinning | Documents pinned by URL and sha256; changed bytes refused | Results must not change because a website did | Publishers offer stable versioned archives |
| Licensing | An opt-in `codecite-policy` crate, acting at index time only | Most corpora (research, own repositories) need none, and it kept the output and the core heavier | A corpus needs policy at answer time |
| MCP transport | stdio only | No network surface | Remote agents become a goal |
| How changes are judged | No loss on the retrieval, history and CLI benchmarks, reported first, unless the owner accepts the loss; search, ranking and output changes also take the `eval` label | The benchmarks are deterministic and run on every PR; the A/B eval checks what agents see | The benchmarks miss a loss the eval catches |
| License | Apache-2.0 | Matches the wider ecosystem | Never |

**Open questions**

- Windows support, or macOS and Linux only?
- The LSP live provider's transport and how its results merge with the index's (#233, #229).
