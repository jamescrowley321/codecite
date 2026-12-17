# Index on every core Implementation Plan

**Goal:** Cut a fresh index of Linux from about five minutes towards #401's 60 s target, with the corpus identical to `main`'s on any number of threads.

**Architecture:** `index_tree` reads, checks, chunks and works out each file's full-text terms on one thread per core, each with a fork of the chunker (its own tree-sitter parser, the compiled queries shared). One thread, the caller's, writes the results in path order, so row IDs and every row match a one-thread run. A bounded window keeps the workers from running far ahead of the writer. The writer puts a batch of files in one savepoint and the batch's `chunk_fts` rows after its other rows, because FTS5 writes its pending terms out as a segment at every savepoint, a statement's own included. The run's connection gets a larger page cache and FTS5 hash; neither is left in the file.

**Profile:** posted on #401 before any code changed: chunking and writing are about 43% each; inside the write, the per-document savepoint's FTS5 flush is a third and the terms a fifth.

## Global constraints

- The corpus is the same as `main`'s: documents, text, chunks with their IDs, symbols and every `chunk_fts` term, on any number of threads.
- The thread count is no setting: it changes nothing but speed.
- Memory stays bounded by the window, the batch and the page cache, whatever one slow file does.
- A row too big for SQLite still skips only its own file.
- Before every push: `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, and clippy and tests with `--features codecite/embeddings`.

## Tasks

1. **Ordered parallel map** (`crates/codecite-index/src/parallel.rs`). Tests first: results in input order on 0 to 32 threads; no more than the window in flight; an item heavier than the window still runs; the first consumer error stops the workers; a worker panic is raised and doesn't hang.
2. **Chunker fork** (`chunk.rs`, `chunk/code.rs`): share the compiled queries behind an `Arc`, give each fork its own parser.
3. **Terms off the writer** (`codecite-core` `store/write.rs`): `ChunkTerms::new` works out a document's full-text rows (its path's terms once, not per chunk); `write_split_document_with` takes them. `write_split_document` keeps its behaviour.
4. **Batch writes** (`write_split_documents`): one savepoint per batch, full-text rows last; a row too big rolls the batch back and writes it again a document at a time. Tests first: a batch stores what one-at-a-time stores; a too-big row skips only its document; terms from another document are refused.
5. **Parallel `index_tree`**: `prepare_file` on the workers, the writer batching in path order. Tests first: the corpus, chunk IDs and full-text terms are the same on 1, 2, 5 and 64 threads; a reindex on many threads rewrites only what changed.
6. **Run tuning** (`store/run.rs`): page cache 256 MiB and FTS5 `hashsize` 64 MiB for the run; `publish_run` deletes the `hashsize` row before it commits. Test first: the run sets both and leaves `chunk_fts_config` as it found it, on success and on failure.
7. **Measure**: Linux and Kubernetes fresh-index time and peak memory against `main` on the same machine; the corpus compared row by row with `main`'s; `experiments/cli-vs-rg` on the branch and on `main`; the `bench` job's retrieval and history numbers against `main`'s latest run.
