//! Schema and query engine for codecite: owns the per-corpus SQLite store
//! and answers searches and greps against it. It also parses and formats the
//! canonical code, document and spec citations, and references to a heading by its anchor (with the
//! GitHub-style slugger that makes those anchors). It also splits identifiers
//! into the search terms the index stores, and types the BCP 14
//! requirement keywords a spec section stores. What only specs have (their
//! parsers, written citation forms, `requirements` and `diff`) lives in
//! `codecite-spec`, which reads the store through this crate's public API.
//! Depends on no other codecite crate.

mod citation;
pub use citation::{
    AnchorCitation, Citation, CitationError, CodeCitation, CommitSha, ContentHash,
    DocumentCitation, LineRange, Pin, SectionNumber, SpecCitation, SpecTarget, WrittenCitation,
    find_citations, is_doc_name, parse_number,
};

mod embed;
pub use embed::{Embed, EmbedQuery, LazyQueryModel, LoadQueryModel, Retrieval};

mod error;
pub use error::{Error, Result};

pub mod freshness;
pub mod git;

mod imports;
pub use imports::{imports, imports_dependency};

mod invisible;
pub use invisible::{escape_controls, is_invisible_format};

mod language;
pub use language::Language;

mod keyword;
pub use keyword::{Keyword, UnknownKeyword};

mod role;
pub use role::{Role, RoleGlobs, RoleRules};

mod slugs;
pub use slugs::Slugs;

mod store;
pub use store::{
    Answer, ChunkRecord, ChunkTerms, CiteOptions, CiteResult, ColumnUnit, Context, ContextQuery,
    ContextTarget, Corpora, CorpusInfo, DEFAULT_MAX_AGE_DAYS, DEFAULT_MAX_LINES,
    DEFAULT_MAX_RESULTS, DEFAULT_SEARCH_LIMIT, Definition, Definitions, Direction, DocumentRecord,
    DocumentVersion, FTS_TOKENIZER, Finding, Freshness, GREP_COUNT_BYTES, Graph, GraphNode,
    GraphQuery, GrepMatch, GrepQuery, GrepResults, IndexRun, MAX_CONFIDENCE, MAX_CONTEXT_BYTES,
    MAX_GRAPH_DEPTH, MAX_READ_BYTES, MAX_READ_LINES, MAX_RESULTS_CEILING, MAX_SCIP_NAME_BYTES,
    MAX_SNIPPET_BYTES, MAX_SNIPPET_LINES, ManifestPin, PinReader, ROLE_DEFINITION, ReadOptions,
    ReadResult, Reference, References, ResultLimit, Rule, RuleScope, RunCounts, SCHEMA_VERSION,
    SCIP_CONFIDENCE, ScipDefinition, ScipDocument, ScipOccurrence, ScipSummary, Scope, SearchQuery,
    SearchResult, SearchResults, SkippedCorpus, SourceRecord, StalePin, Staleness, Store,
    StoredDocument, SymbolRecord, VersionChunk, byte_prefix, corpora, corpora_for,
    corpora_for_skipping, corpus_info, defuse_instruction, is_corpus_name, rrf, symbol_name,
};
pub use store::{CheckOptions, CitationChecker, CitationProblem, CiteFn, Problem, TextCheck};
pub use store::{MAX_PATH_GLOB_BYTES, MAX_PATH_GLOBS};

mod terms;
pub use terms::{TERMS_VERSION, identifier_terms, split_identifier, text_terms};
