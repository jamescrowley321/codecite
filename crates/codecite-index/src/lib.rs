//! Index pipeline for codecite: walks a corpus, chunks it with tree-sitter
//! and imports provider outputs (SCIP, CodeGraph, Graphify) into the store.
//! It also reads corpus manifests, which say what each corpus indexes, walks
//! local checkouts, listing the files git sees and reporting every file it
//! skips, and splits files into chunks: code at definitions, Markdown at
//! headings, anything else into 60-line windows. [`Fetcher`] downloads document
//! sources and checks them against their pinned sha256, caching them by hash,
//! and [`Clones`] keeps a partial clone of each git source's repository.
//! [`index_corpus`] fetches a corpus's documents and pinned commits, runs the
//! other steps over its local sources and git sources' checkouts, splits
//! each document source with `adapter = "spec"` into spec sections and steps
//! through `codecite-spec` (any other page splits at its own headings), and
//! writes the result into its store.

mod add;
pub use add::{Added, Detector, add_sources};

mod chunk;
pub use chunk::{
    CHUNK_BYTES_FACTOR, CHUNKER_VERSION, Chunk, ChunkKind, Chunker, ChunkerError, Chunks, Language,
    Symbol, SymbolKind, WINDOW_LINES,
};

mod clone;
pub use clone::{Checkout, CloneError, Clones, remote_head};

mod document;

mod error;
pub use error::{Error, Result};

mod fetch;
pub use fetch::{FetchError, Fetched, Fetcher, MAX_DOCUMENT_SIZE, download};

mod guidance;
pub use guidance::{GuidanceError, GuidanceRule, split_guidance};

mod index;
pub use index::{
    EMBED_SLICE, Embeddings, IndexSummary, MAX_MANIFEST_SIZE, SkipSet, Switch, embed_chunks,
    index_corpus, manifest_pins, manifest_pins_skipping, pins,
};

mod manifest;
pub use manifest::{
    Adapter, DocumentSource, GitSource, GuidanceSource, LocalSource, Manifest, ManifestError,
    Source,
};

mod parallel;

mod repo;
pub use repo::{
    CONFIG_FILE, NamedBy, RepoConfig, RepoCorpus, RepoError, main_checkout, work_tree_root,
};

#[cfg(test)]
mod test_repo;

#[cfg(test)]
mod test_server;

mod scip;
pub use scip::{MAX_SCIP_SIZE, ScipError, decode_scip, read_scip, read_scip_bytes};

mod walk;
pub use walk::{
    DEFAULT_MAX_FILE_SIZE, LocalFile, LocalTree, MAX_FILE_SIZE_LIMIT, SkipReason, SkippedFile,
    WalkError, WalkOptions, walk_local,
};
