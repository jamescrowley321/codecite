//! Searching a corpus: BM25 over the full-text index, weighted by what each
//! document is for and lifted for a symbol a query word names, with each
//! result cited.

use std::collections::HashMap;

use rusqlite::functions::FunctionFlags;
use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::read::byte_prefix;
use super::{Store, stored_role};
use crate::{Error, Result, Retrieval, Role, text_terms};

/// The most lines of a chunk a result's snippet holds. Agents read the
/// rest through its citation.
pub const MAX_SNIPPET_LINES: usize = 40;

/// The most bytes a result's snippet holds, after the line limit: one
/// minified or generated line can hold a whole file.
pub const MAX_SNIPPET_BYTES: usize = 4 * 1024;

/// How many results a search returns unless asked for another number:
/// the CLI's `--limit` and the MCP `search` tool's `limit` default.
pub const DEFAULT_SEARCH_LIMIT: u32 = 5;

/// The most results one call returns when the corpus's manifest doesn't
/// set `max_results`: `search` and `grep` lower a larger `limit` to it and
/// say so, and the
/// listings (`def`, `references`, `callers`, `callees`, `context`'s rules,
/// `diff`'s changes) cut there. See [`Store::max_results`].
pub const DEFAULT_MAX_RESULTS: u32 = 50;

/// The largest `max_results` a manifest may set. At
/// the 4 KiB snippet cap, this many results hold at most 2 MiB of
/// snippets.
pub const MAX_RESULTS_CEILING: u32 = 500;

/// How many days an index stays fresh when its manifest doesn't say.
pub const DEFAULT_MAX_AGE_DAYS: u32 = 30;

/// The `bm25()` weight of each full-text column, in the table's order:
/// a match in a symbol's name counts most, then one in the path, then one
/// in the text.
const COLUMN_WEIGHTS: (f64, f64, f64) = (10.0, 5.0, 1.0);

/// The factor on a chunk's score when a word of the query, or the whole
/// query, is its symbol's name. Large enough that a long definition, whose
/// BM25 score its length dilutes, outranks short chunks that only use it.
const NAME_BOOST: f64 = 3.0;

/// The largest factor a document's role puts on a score: the largest
/// [`Role::weight`], derived from every role. A manifest's role globs pick
/// a role, never a weight, and a chunk's own weight is a role's too, so no
/// stored `role_weight` is larger. The pre-cut's proof rests on it.
const MAX_ROLE_WEIGHT: f64 = Role::MAX_WEIGHT;

/// How many matches, per result asked for, phase 1's pre-cut keeps by
/// their BM25 score alone before reading their chunk rows.
const PRECUT_FACTOR: u32 = 20;

/// The most boosted names a search can have and still take the pre-cut.
/// Its boost lookup needs a key for every run of consecutive names, n(n+1)/2
/// keys of up to n names each, so a query naming hundreds of definitions
/// would build a lookup cubic in their number. Past this many it scores
/// every match instead, as it did before the pre-cut.
const MAX_PRECUT_NAMES: usize = 8;

/// More than one term can add to a chunk's BM25 score, as a multiple of the
/// term's IDF: FTS5's `f * (k1 + 1) / (f + k1 * (...))` with its fixed `k1`
/// of 1.2, whose bracket is positive, so the quotient stays under `k1 + 1`
/// however often the term occurs.
const MAX_TERM_FACTOR: f64 = 2.2;

/// The least IDF FTS5's `bm25()` gives a term, however common.
const MIN_IDF: f64 = 1e-6;

/// [`Store::rank_rare`] runs only when its candidates are at most one in
/// this many of the query's matches. Reading a candidate's chunk and
/// document rows costs several times what scoring a match does, so with
/// more of them the pre-cut is the cheaper way.
const RARE_SHARE: u64 = 4;

/// The most terms a query can have for [`Store::rank_rare`]. It walks each
/// term's matches once more to count them, which on a question of a dozen
/// words costs more than the scoring it saves.
const MAX_RARE_TERMS: usize = 8;

/// The most of the query's whole bound that the terms [`Store::rank_rare`]
/// first leaves out may hold. With more left out, the last result seldom
/// beats them, and the first try is wasted. It decides only how often the
/// try pays, never the answer.
const RARE_REST: f64 = 0.6;

/// How many of BM25's results, in its final order, go into the fusion.
const FUSE_BM25: u32 = 50;

/// How many of the dense ranking's best chunks go into the fusion.
const FUSE_DENSE: usize = 200;

/// The `k` of reciprocal rank fusion: how slowly a rank's share falls.
const RRF_K: f64 = 60.0;

/// The weight of the dense ranking's share in the fusion; BM25's is 1.
const RRF_DENSE_WEIGHT: f64 = 0.5;

/// Phase 1's answer: chunk IDs and their scores, best first.
type Ranked = Vec<(i64, f64)>;

/// How phase 1 found its answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase1 {
    /// The full statement scored every match.
    Full,
    /// Nothing matched, so nothing was scored.
    Empty,
    /// The pre-cut held every match.
    Complete,
    /// The pre-cut left matches out, and none of them could rank.
    Proved,
    /// Only chunks holding one of the query's rarer terms were scored, and
    /// no chunk without one could rank.
    Rare,
}

/// The most definitions a name can have and still be boosted. A name that
/// picks out a few definitions is one the query means; a common word that
/// many helpers are named after (`app`, `user`, `get`) is not.
const MAX_NAME_DEFINITIONS: u32 = 3;

/// Which sources a search covers: specs, or everything else.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Scope {
    /// Only spec sections and steps.
    Spec,
    /// Only code and generic documents: repositories, local directories
    /// and fetched pages that are not specs.
    Code,
}

/// A search: the text, the filters and how many results to return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery<'a> {
    /// What to search for: words, identifiers or both.
    pub text: &'a str,
    /// Only documents in this language, as the index names it (`rust`).
    pub language: Option<&'a str>,
    /// Only documents whose path matches any of these globs (SQLite
    /// `GLOB`: `*` matches any run of characters, `/` included, and case
    /// matters); none keeps every path. A glob has no `{a,b}`
    /// alternatives: one is [`Error::BadPath`], and so are more than
    /// [`MAX_PATH_GLOBS`] globs.
    pub path: &'a [String],
    /// Leave out the documents whose path matches any of these globs, read
    /// as `path`'s are and held to the same number. With `path`, a document
    /// must match one of its globs and none of these.
    pub exclude: &'a [String],
    /// Leave out test code: the documents whose role is `test`, and in any
    /// other file the chunks the index marks as tests, such as a Rust
    /// `#[test]` function. A corpus indexed before chunks had a role of
    /// their own marks none, so there only the test files are left out.
    pub no_tests: bool,
    /// Only specs or only code. Without it, a search covers both.
    pub only: Option<Scope>,
    /// The most results to return.
    pub limit: u32,
    /// Search an index older than its maximum age instead of refusing it.
    pub allow_stale: bool,
    /// The query's vector, which fuses a dense ranking with BM25's
    /// ([`rrf`]) against the vectors of the model the corpus records
    /// ([`Store::embeddings_model`]). Without it, or when the corpus
    /// records no model, search is BM25 alone.
    ///
    /// The caller must embed the query with that recorded model: search
    /// checks only each vector's length, so a vector from another model of
    /// the same width ranks by meaningless dot products. Prefer
    /// [`Store::search_with_model`], which checks the model and sets it.
    pub dense: Option<&'a [i8]>,
}

/// The longest path glob a query takes, in bytes. No path in a repository
/// comes near it, and a glob is matched against every document's path, so
/// a longer one is [`Error::BadPath`] rather than work for SQLite.
pub const MAX_PATH_GLOB_BYTES: usize = 1024;

/// The most globs a query's `path` may hold, and the most its `exclude`
/// may. Each one is a clause and a bound value in the statement that picks
/// the files, and each count of them is a statement of its own to prepare
/// and cache, so the count is held well under what SQLite binds: a longer
/// list is [`Error::BadPath`], not an error from SQLite.
pub const MAX_PATH_GLOBS: usize = 32;

/// The most of an over-long glob, in bytes, that its error quotes.
const QUOTED_GLOB_BYTES: usize = 64;

/// Refuses a path glob longer than [`MAX_PATH_GLOB_BYTES`], or one with
/// `{a,b}` alternatives, with [`Error::BadPath`].
/// SQLite's `GLOB`, which matches the paths, reads a brace as itself, so
/// such a glob would match nothing and look like a query with no results.
/// A brace inside a `[...]` class is a literal one and passes.
pub(super) fn check_path_glob(path: Option<&str>) -> Result<()> {
    let Some(glob) = path else {
        return Ok(());
    };
    if glob.len() > MAX_PATH_GLOB_BYTES {
        // Only its start: the error is printed, and the glob may be huge.
        return Err(Error::BadPath {
            glob: byte_prefix(glob, QUOTED_GLOB_BYTES).0.into(),
            reason: format!(
                "it is {} bytes long, and a path glob holds at most {MAX_PATH_GLOB_BYTES}",
                glob.len()
            ),
        });
    }
    // One entry per open `{`: whether a `,` has followed it at its level.
    let mut open: Vec<bool> = Vec::new();
    // Whether a `]` may still follow.
    let mut closes = true;
    let mut chars = glob.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '[' => {
                // A class: `^` and a first `]` are part of it. One with no
                // closing `]` is not a class, and its `[` is itself.
                // Once no `]` is left, none is left for a later `[`
                // either, so the rest is scanned for one only once.
                if closes {
                    let mut class = chars.clone();
                    class.next_if_eq(&'^');
                    class.next_if_eq(&']');
                    if class.any(|c| c == ']') {
                        chars = class;
                    } else {
                        closes = false;
                    }
                }
            }
            '{' => open.push(false),
            ',' => {
                if let Some(top) = open.last_mut() {
                    *top = true;
                }
            }
            '}' if open.pop() == Some(true) => {
                return Err(Error::BadPath {
                    glob: glob.into(),
                    reason: "`{a,b}` alternatives are not supported; give the path once \
                             per alternative, or write `[{]` for a literal brace"
                        .into(),
                });
            }
            _ => {}
        }
    }
    Ok(())
}

/// Refuses a query's `path` globs as [`check_path_glob`] refuses one, and
/// more than [`MAX_PATH_GLOBS`] of them, naming the first one past the cap.
pub(super) fn check_paths(paths: &[String]) -> Result<()> {
    if let Some(over) = paths.get(MAX_PATH_GLOBS) {
        return Err(Error::BadPath {
            glob: byte_prefix(over, QUOTED_GLOB_BYTES).0.into(),
            reason: format!(
                "it is one of {} paths, and a call takes at most {MAX_PATH_GLOBS}; \
                 cover several paths with one glob, such as `src/*`",
                paths.len()
            ),
        });
    }
    paths
        .iter()
        .try_for_each(|glob| check_path_glob(Some(glob)))
}

/// Refuses an exclude glob with `{a,b}` alternatives, as
/// [`check_path_glob`] refuses a `path` with them: it would leave nothing
/// out and look like a filter that worked. The error names what to write
/// for an exclude, which is given once per path. More than
/// [`MAX_PATH_GLOBS`] globs are refused the same way, naming the first
/// one past the cap.
pub(super) fn check_excludes(excludes: &[String]) -> Result<()> {
    if let Some(over) = excludes.get(MAX_PATH_GLOBS) {
        return Err(Error::BadPath {
            glob: byte_prefix(over, QUOTED_GLOB_BYTES).0.into(),
            reason: format!(
                "it is one of {} excludes, and a call takes at most {MAX_PATH_GLOBS}; \
                 cover several paths with one glob, such as `*tests/*`",
                excludes.len()
            ),
        });
    }
    for glob in excludes {
        check_path_glob(Some(glob)).map_err(|err| match err {
            // A glob that is too long keeps the reason that says so.
            Error::BadPath { glob: given, .. } if glob.len() <= MAX_PATH_GLOB_BYTES => {
                Error::BadPath {
                    glob: given,
                    reason: "`{a,b}` alternatives are not supported; give the exclude once \
                             per path, or write `[{]` for a literal brace"
                        .into(),
                }
            }
            err => err,
        })?;
    }
    Ok(())
}

/// The one glob a statement's own path parameter carries: `paths`' only
/// one. With none, or with several ([`glob_clauses`] writes those), the
/// parameter is NULL and its clause keeps every path, so a query with one
/// path runs the statement it ran when a query had at most one.
pub(super) fn single_path(paths: &[String]) -> Option<&str> {
    match paths {
        [one] => Some(one),
        _ => None,
    }
}

/// The `WHERE` clauses for several `paths` (a document passes when any
/// glob matches) and for `excludes` globs, bound from `?first` on in the
/// order [`glob_values`] gives them. Empty when `paths` holds at most one
/// and there is no exclude, so a statement gains no text for filters a
/// query doesn't use.
pub(super) fn glob_clauses(paths: &[String], excludes: usize, first: usize) -> String {
    use std::fmt::Write as _;

    let mut sql = String::new();
    let mut n = first;
    // `write!` to a `String` can't fail.
    if paths.len() > 1 {
        for i in 0..paths.len() {
            let open = if i == 0 { " AND (" } else { " OR " };
            let _ = write!(sql, "{open}d.path GLOB ?{n}");
            n += 1;
        }
        sql.push(')');
    }
    for _ in 0..excludes {
        let _ = write!(sql, " AND d.path NOT GLOB ?{n}");
        n += 1;
    }
    sql
}

/// The values [`glob_clauses`]' parameters take: several paths, then the
/// excludes.
pub(super) fn glob_values<'a>(
    paths: &'a [String],
    excludes: &'a [String],
) -> impl Iterator<Item = &'a dyn rusqlite::ToSql> {
    let several = if paths.len() > 1 { paths } else { &[] };
    several
        .iter()
        .chain(excludes)
        .map(|glob| glob as &dyn rusqlite::ToSql)
}

/// The limit one `search` or `grep` runs with, resolved against the
/// corpus's [`Store::max_results`] in one read of it
/// ([`Store::result_limit`]). The call and what is said of it both go by
/// this, so an index run that changes the cap meanwhile changes neither.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResultLimit {
    /// The most results to return, at most `max_results`.
    pub(super) limit: u32,
    /// `limit`, when the caller asked for more.
    pub(super) lowered_to: Option<u32>,
    max_results: u32,
}

impl ResultLimit {
    /// The corpus's [`Store::max_results`] as it was when the limit was
    /// resolved.
    pub fn max_results(self) -> u32 {
        self.max_results
    }
}

/// `query` at `limit`, when there is one.
fn at_limit<'a>(query: &SearchQuery<'a>, limit: Option<ResultLimit>) -> SearchQuery<'a> {
    SearchQuery {
        limit: limit.map_or(query.limit, |limit| limit.limit),
        ..query.clone()
    }
}

/// The results of a search, best first: what `codecite search --json`
/// prints and the MCP `search` tool returns, as the same JSON. An MCP
/// tool's structured result must be an object, so the list is a field.
#[derive(Debug, Clone, Default, PartialEq, Serialize, JsonSchema)]
pub struct SearchResults {
    /// The ranked results; none when nothing matched.
    pub results: Vec<SearchResult>,
    /// Whether the list stopped at the query's limit with at least one
    /// more result below it: a larger limit would return more. There is
    /// no count beside it, because a ranked list has no total that means
    /// anything: BM25 matches a chunk holding any word of the query, and
    /// with embeddings every chunk is a candidate.
    pub more: bool,
    /// The limit the search ran with, when the one asked for was over the
    /// corpus's `max_results` and so was lowered to it. Left out when the
    /// limit was served as asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_lowered_to: Option<u32>,
    /// True when the query's `path` and `exclude` together keep no
    /// indexed file, so nothing was searched: the globs are wrong for
    /// this corpus, which is not the same as no result in files that
    /// exist. Left out otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub path_keeps_no_file: bool,
}

/// One ranked result, in the shape the CLI prints as JSON and the MCP
/// server returns.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct SearchResult {
    /// Where the chunk is: `repo@sha:path#L10-L42`,
    /// `doc@sha256:<12 hex>#L3-L9` for a fetched document that is not a
    /// spec, or `doc@sha256:<12 hex>#section-4.3[/step-2]` for a spec.
    pub citation: String,
    /// `function`, `class`, `variable`, `type_alias`, `section`, `step` or
    /// `window`.
    pub kind: String,
    /// The name of the definition the chunk holds, if any.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub symbol: Option<String>,
    /// For a section of a file or generic document, its heading's text.
    /// Spec results have none: their citation names the section.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// For a section of a file or generic document, its heading's anchor,
    /// which `read <source>@<pin>[:<path>]#<anchor>` reads.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    /// What the chunk's document is for: `source`, `test`, `example`,
    /// `docs` or `spec`. Test code inside a file of another role, such as
    /// a Rust `#[test]` function, is `test`.
    pub role: &'static str,
    /// The ranking score, higher first: BM25 times the role's weight, times
    /// a boost when the query names the chunk's symbol. Results of every
    /// kind come in this one order. When the search fuses a dense ranking
    /// (a corpus with embeddings), it is the fused score ([`rrf`]) instead,
    /// a small number on another scale.
    pub score: f64,
    /// When the chunk's source was last indexed.
    pub indexed_at: String,
    /// For code, whether the file differed from the cited commit when it
    /// was indexed. Fetched documents have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dirty: Option<bool>,
    /// The chunk's first 40 lines (`MAX_SNIPPET_LINES`), and at most 4 KiB
    /// of them (`MAX_SNIPPET_BYTES`): a prefix of the chunk's lines joined
    /// with `\n`, cut at a character boundary, with no marker in it. `read`
    /// its citation for the rest.
    pub snippet: String,
    /// Whether the snippet stops before the end of the chunk, at the line
    /// limit or the byte budget. The citation still names the whole chunk.
    pub snippet_truncated: bool,
    /// For a spec result whose document has older pinned versions, their
    /// pinned citations: `diff` shows how they differ.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub older_versions: Option<Vec<String>>,
}

/// Reciprocal rank fusion of two rankings of chunk IDs, best first.
///
/// Each ID scores `1/(k + r_bm25) + w/(k + r_dense)`, its ranks counted
/// from 1, with a ranking it is missing from adding nothing, so every ID of
/// either list is kept. Ties go to the better BM25 rank, then the better
/// dense rank: both lists already break their own ties by citation.
pub fn rrf(bm25: &[i64], dense: &[i64], k: f64, w: f64) -> Vec<i64> {
    rrf_scored(bm25, dense, k, w)
        .into_iter()
        .map(|(id, _)| id)
        .collect()
}

/// [`rrf`] with each ID's fused score. An ID listed twice in one ranking
/// counts at its first rank.
fn rrf_scored(bm25: &[i64], dense: &[i64], k: f64, w: f64) -> Vec<(i64, f64)> {
    // Each ID's rank in BM25's list and in the dense one, counted from 1.
    let mut ranks: HashMap<i64, (Option<usize>, Option<usize>)> = HashMap::new();
    for (i, &id) in bm25.iter().enumerate() {
        ranks.entry(id).or_default().0.get_or_insert(i + 1);
    }
    for (i, &id) in dense.iter().enumerate() {
        ranks.entry(id).or_default().1.get_or_insert(i + 1);
    }
    let share = |rank: Option<usize>, weight: f64| rank.map_or(0.0, |r| weight / (k + r as f64));
    let mut fused: Vec<(i64, f64, usize, usize)> = ranks
        .into_iter()
        .map(|(id, (b, d))| {
            let score = share(b, 1.0) + share(d, w);
            (id, score, b.unwrap_or(usize::MAX), d.unwrap_or(usize::MAX))
        })
        .collect();
    fused.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.2.cmp(&b.2)).then(a.3.cmp(&b.3)));
    fused
        .into_iter()
        .map(|(id, score, _, _)| (id, score))
        .collect()
}

/// The dot product of two int8 vectors of the same length, one stored as
/// bytes: each byte is an `i8` reinterpreted as a `u8`.
fn dot_bytes(stored: &[u8], query: &[i8]) -> i32 {
    stored
        .iter()
        .zip(query)
        .map(|(&x, &y)| i32::from(x as i8) * i32::from(y))
        .sum()
}

/// A chunk on the dense ranking's shortlist: better is greater, by the dot
/// product, then by citation as BM25's ties are (source, path, lines), then
/// by ID.
#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct DenseHit {
    dot: i32,
    source: std::cmp::Reverse<String>,
    path: std::cmp::Reverse<String>,
    start: std::cmp::Reverse<u32>,
    end: std::cmp::Reverse<u32>,
    id: std::cmp::Reverse<i64>,
}

/// When a corpus was indexed, and whether that is too long ago.
#[derive(Debug, Clone, PartialEq)]
pub struct Freshness {
    /// When the last index run finished.
    pub indexed_at: String,
    /// The manifest's `max_age_days` at that run.
    pub max_age_days: u32,
    /// Days since the run, fractional.
    pub age_days: f64,
}

impl Freshness {
    /// Whether the index is older than its maximum age.
    pub fn is_stale(&self) -> bool {
        self.age_days > f64::from(self.max_age_days)
    }
}

impl Store {
    /// When the corpus was last indexed, and its maximum age.
    ///
    /// A corpus whose first index run never finished has no `indexed_at`
    /// and is an [`Error::InvalidCorpus`]. One indexed before the maximum
    /// age was stored gets [`DEFAULT_MAX_AGE_DAYS`].
    pub fn freshness(&self) -> Result<Freshness> {
        let row: Option<(String, Option<String>, f64)> = self
            .conn
            .query_row(
                "SELECT i.value, (SELECT value FROM meta WHERE key = 'max_age_days'),
                   julianday('now') - julianday(i.value)
                 FROM meta i WHERE i.key = 'indexed_at'",
                [],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((indexed_at, max_age_days, age_days)) = row else {
            return Err(Error::InvalidCorpus {
                path: self.path.clone(),
                reason: "it was never fully indexed; run codecite index".into(),
            });
        };
        let max_age_days = match max_age_days {
            None => DEFAULT_MAX_AGE_DAYS,
            Some(days) => days.parse().map_err(|_| Error::InvalidCorpus {
                path: self.path.clone(),
                reason: format!("unreadable max_age_days {days:?}"),
            })?,
        };
        Ok(Freshness {
            indexed_at,
            max_age_days,
            age_days,
        })
    }

    /// Searches the corpus and returns at most `query.limit` results, best
    /// first.
    ///
    /// Each word of the query is split into identifier terms as the index
    /// splits text, and a chunk matches when it holds any of them. BM25
    /// scores the matches, weighting the symbol column, then the path, then
    /// the text; the score is then weighted by the document's [`Role`], so
    /// tests and examples rank below the source they use, and multiplied by
    /// [`NAME_BOOST`] when a word of the query, or the whole query, is the
    /// chunk's symbol's name (ignoring case, `_` and `-`) and at most
    /// [`MAX_NAME_DEFINITIONS`] definitions have that name. A method sharing
    /// its enclosing class's name counts with that class. Only the
    /// current version of each document is searched.
    ///
    /// Code, repository prose, fetched documents and specs are ranked
    /// together, in one score order: a spec section ranks where its score
    /// puts it, with no slots held for it. Every kind is searched as
    /// written, without stemming, and with every term. `query.only` narrows
    /// the search to specs or to everything else.
    ///
    /// With `query.dense` set and a model recorded for the corpus, the
    /// ranking is fused with a dense one over that model's vectors
    /// ([`Store::search_with_model`] sets it).
    ///
    /// A query with no letter or digit is [`Error::EmptyQuery`]. An index
    /// older than its maximum age is [`Error::StaleIndex`] unless
    /// `query.allow_stale` is set. A `query.limit` above the corpus's
    /// [`Store::max_results`] is lowered to it.
    pub fn search(&self, query: &SearchQuery<'_>) -> Result<Vec<SearchResult>> {
        let limit = self.result_limit(Some(query.limit))?;
        Ok(self.search_as(query, Some(limit))?.results)
    }

    /// [`Store::search`] for a lookup codecite makes on its own to answer
    /// something else, such as finding the section a topic names: the
    /// corpus's [`Store::max_results`] does not apply. That cap is for a
    /// limit a caller set and for a list a caller receives, and what such
    /// a lookup finally returns has its own bounds.
    pub fn search_internal(&self, query: &SearchQuery<'_>) -> Result<Vec<SearchResult>> {
        Ok(self.search_as(query, None)?.results)
    }

    /// [`Store::search`] at `limit`, or at `query.limit` as given, with no
    /// cap, when there is none.
    fn search_as(
        &self,
        query: &SearchQuery<'_>,
        limit: Option<ResultLimit>,
    ) -> Result<SearchResults> {
        let query = at_limit(query, limit);
        let found = self.search_at(&query)?;
        self.with_notes(found, &query, limit)
    }

    /// `found` with what the caller is told beside the list: the limit
    /// its own was lowered to, and whether `query.path` and
    /// `query.exclude` keep no indexed file. The second is looked up only for an empty list, so a search
    /// that finds something pays nothing for it.
    fn with_notes(
        &self,
        mut found: SearchResults,
        query: &SearchQuery<'_>,
        limit: Option<ResultLimit>,
    ) -> Result<SearchResults> {
        found.limit_lowered_to = limit.and_then(|limit| limit.lowered_to);
        if found.results.is_empty() {
            found.path_keeps_no_file = self.path_keeps_no_file(query.path, query.exclude)?;
        }
        Ok(found)
    }

    /// [`Store::search`] at `query.limit` as given.
    fn search_at(&self, query: &SearchQuery<'_>) -> Result<SearchResults> {
        let fts = fts_query(query.text).ok_or(Error::EmptyQuery)?;
        check_paths(query.path)?;
        check_excludes(query.exclude)?;
        self.check_fresh(query.allow_stale)?;
        let names = self.boosted_names(query.text)?;
        let model = match query.dense {
            Some(_) => self.dense_model()?,
            None => None,
        };
        let mut found = match (query.dense, model) {
            (Some(vector), Some(model)) => self.fused(&fts, &names, query, vector, &model)?,
            _ => self.ranked(&fts, &names, query)?,
        };
        self.add_older_versions(found.results.iter_mut().filter(|r| r.role == "spec"))?;
        Ok(found)
    }

    /// Searches the corpus the way it records it is ranked
    /// ([`Store::retrieval`], set from the manifest's `retrieval`).
    ///
    /// A `bm25` corpus is searched as [`Store::search`] does. A `hybrid`
    /// one fuses the dense ranking with BM25's, and a `dense` one ranks by
    /// the dense ranking alone, when `model` is the one the corpus records
    /// it was embedded with and the corpus holds vectors for it: only then
    /// is the query embedded, which may load the model. Otherwise, as with
    /// no `model` (a build without the `embeddings` feature), the search
    /// is BM25's alone, and so is one whose query the model fails to
    /// embed.
    pub fn search_with_model(
        &self,
        query: &SearchQuery<'_>,
        model: Option<&dyn crate::EmbedQuery>,
    ) -> Result<Vec<SearchResult>> {
        Ok(self.search_results(query, model)?.results)
    }

    /// [`Store::search_with_model`] with whether the list was cut: the
    /// same results in the same order, and [`SearchResults::more`] set
    /// when at least one more result ranks below the last of them. This is
    /// what `codecite search` prints and the MCP `search` tool returns.
    ///
    /// Finding that out costs one more row from a statement that has
    /// already scored the matches, never another pass over them.
    pub fn search_results(
        &self,
        query: &SearchQuery<'_>,
        model: Option<&dyn crate::EmbedQuery>,
    ) -> Result<SearchResults> {
        self.search_results_at(query, self.result_limit(Some(query.limit))?, model)
    }

    /// [`Store::search_results`] at a `limit` already resolved
    /// ([`Store::result_limit`]), which replaces `query.limit`: for a
    /// caller whose own caller may have left the limit out.
    pub fn search_results_at(
        &self,
        query: &SearchQuery<'_>,
        limit: ResultLimit,
        model: Option<&dyn crate::EmbedQuery>,
    ) -> Result<SearchResults> {
        self.search_with_model_as(query, model, Some(limit))
    }

    /// [`Store::search_with_model`] for a lookup codecite makes on its own,
    /// as [`Store::search_internal`] is to [`Store::search`]: the corpus's
    /// [`Store::max_results`] does not apply.
    pub fn search_with_model_internal(
        &self,
        query: &SearchQuery<'_>,
        model: Option<&dyn crate::EmbedQuery>,
    ) -> Result<Vec<SearchResult>> {
        Ok(self.search_with_model_as(query, model, None)?.results)
    }

    /// [`Store::search_with_model`] at `limit`, or at `query.limit` as
    /// given, with no cap, when there is none.
    fn search_with_model_as(
        &self,
        query: &SearchQuery<'_>,
        model: Option<&dyn crate::EmbedQuery>,
        limit: Option<ResultLimit>,
    ) -> Result<SearchResults> {
        let query = at_limit(query, limit);
        let found = self.search_with_model_at(&query, model)?;
        self.with_notes(found, &query, limit)
    }

    /// [`Store::search_with_model`] at `query.limit` as given.
    fn search_with_model_at(
        &self,
        query: &SearchQuery<'_>,
        model: Option<&dyn crate::EmbedQuery>,
    ) -> Result<SearchResults> {
        let mode = self.retrieval()?;
        let Some(model) = model.filter(|_| mode.embeds()) else {
            return self.search_at(query);
        };
        let id = model.model_id();
        if self.dense_model()?.as_deref() != Some(id) || !self.has_embeddings(id)? {
            return self.search_at(query);
        }
        // What `search` refuses, it refuses before the model is loaded.
        fts_query(query.text).ok_or(Error::EmptyQuery)?;
        check_paths(query.path)?;
        check_excludes(query.exclude)?;
        self.check_fresh(query.allow_stale)?;
        let Ok(vector) = model.embed_query(query.text) else {
            return self.search_at(query);
        };
        match mode {
            Retrieval::Dense => self.dense_search(query, &vector, id),
            _ => self.search_at(&SearchQuery {
                dense: Some(&vector),
                ..*query
            }),
        }
    }

    /// The dense ranking alone, for a `dense` corpus: the best
    /// `query.limit` current chunks passing `query`'s filters by the dot
    /// product of their `model` vectors with `vector`, each scored
    /// `1 / (RRF_K + rank)`, rank from 1. A chunk with no vector is left
    /// out. `more` is set when another chunk ranks below them: the
    /// shortlist is longer than the limit, or the scan saw a chunk the
    /// shortlist had no room for.
    fn dense_search(
        &self,
        query: &SearchQuery<'_>,
        vector: &[i8],
        model: &str,
    ) -> Result<SearchResults> {
        let snapshot = self.conn.unchecked_transaction()?;
        let (dense, dense_more) = self.dense_ranked(vector, model, query)?;
        let more = dense_more || dense.len() > query.limit as usize;
        let mut results = dense
            .into_iter()
            .take(query.limit as usize)
            .enumerate()
            .map(|(i, chunk)| self.ranked_result(chunk, 1.0 / (RRF_K + (i + 1) as f64)))
            .collect::<Result<Vec<_>>>()?;
        snapshot.finish()?;
        self.add_older_versions(results.iter_mut().filter(|r| r.role == "spec"))?;
        Ok(SearchResults {
            results,
            more,
            ..SearchResults::default()
        })
    }

    /// How search ranks the corpus, as `meta`'s `retrieval` records it: set
    /// by an index run from its manifest's `retrieval`, beside the model
    /// ([`Store::embeddings_model`]). A corpus with no record is BM25's,
    /// unless it records a model: one embedded before the mode was
    /// recorded, which fused, so it is hybrid. A value this build doesn't
    /// know reads as BM25.
    pub fn retrieval(&self) -> Result<Retrieval> {
        let recorded: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'retrieval'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(match recorded {
            Some(name) => Retrieval::from_name(&name).unwrap_or_default(),
            None if self.embeddings_model()?.is_some() => Retrieval::Hybrid,
            None => Retrieval::Bm25,
        })
    }

    /// Records how search ranks the corpus ([`Store::retrieval`]).
    pub fn set_retrieval(&self, mode: Retrieval) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('retrieval', ?1)",
            [mode.as_str()],
        )?;
        Ok(())
    }

    /// The most results one call on this corpus returns, as `meta`'s
    /// `max_results` records it: set by an index run from its manifest's
    /// `max_results`. A corpus with no record, or a value outside 1 to
    /// [`MAX_RESULTS_CEILING`], has [`DEFAULT_MAX_RESULTS`].
    pub fn max_results(&self) -> Result<u32> {
        let recorded: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'max_results'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(recorded
            .and_then(|n| n.parse::<u32>().ok())
            .filter(|n| (1..=MAX_RESULTS_CEILING).contains(n))
            .unwrap_or(DEFAULT_MAX_RESULTS))
    }

    /// Records the most results one call returns ([`Store::max_results`]).
    pub fn set_max_results(&self, max_results: u32) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO meta (key, value) VALUES ('max_results', ?1)",
            [max_results.to_string()],
        )?;
        Ok(())
    }

    /// The limit a `search` or `grep` runs with, for the one its caller
    /// `asked` for or left out, from one read of [`Store::max_results`].
    ///
    /// A limit over the cap is lowered to it: a caller that asks for more
    /// than one call returns wants as many as it can have, so it gets
    /// those and is told, not an error that costs it a second call. Left
    /// out, the limit is [`DEFAULT_SEARCH_LIMIT`], or the cap when that is
    /// less, and is never reported as lowered.
    pub fn result_limit(&self, asked: Option<u32>) -> Result<ResultLimit> {
        let max_results = self.max_results()?;
        Ok(ResultLimit {
            limit: asked.unwrap_or(DEFAULT_SEARCH_LIMIT).min(max_results),
            lowered_to: asked
                .is_some_and(|asked| asked > max_results)
                .then_some(max_results),
            max_results,
        })
    }

    /// [`Store::max_results`] as a `usize`, for cutting a listing.
    pub(super) fn max_results_len(&self) -> Result<usize> {
        Ok(usize::try_from(self.max_results()?).unwrap_or(usize::MAX))
    }

    /// Whether `path`, less the `exclude` globs, keeps no indexed file of
    /// any current source, whatever its language or role: a query through
    /// them searched nothing. False with neither, without a look. A call
    /// makes this one indexed lookup only when it found nothing, to tell a
    /// wrong path from a true absence.
    pub(super) fn path_keeps_no_file(&self, paths: &[String], exclude: &[String]) -> Result<bool> {
        if paths.is_empty() && exclude.is_empty() {
            return Ok(false);
        }
        let path = single_path(paths);
        let sql = format!(
            "SELECT NOT EXISTS (
               SELECT 1 FROM document d JOIN source s ON s.id = d.source_id
               WHERE s.is_current AND (?1 IS NULL OR d.path GLOB ?1){})",
            glob_clauses(paths, exclude.len(), 2)
        );
        let mut values: Vec<&dyn rusqlite::ToSql> = vec![&path];
        values.extend(glob_values(paths, exclude));
        Ok(self
            .conn
            .prepare_cached(&sql)?
            .query_row(&values[..], |row| row.get(0))?)
    }

    /// The model whose vectors the dense ranking reads: the one the corpus
    /// records, when its schema has the chunk hashes the ranking joins on
    /// (a file at an older, read-compatible schema has none).
    fn dense_model(&self) -> Result<Option<String>> {
        if self.schema_version()? < super::EMBED_HASH_VERSION {
            return Ok(None);
        }
        self.embeddings_model()
    }

    /// The best `query.limit` chunks by the fusion of BM25's ranking and
    /// the dense one ([`rrf`]): BM25's first [`FUSE_BM25`] in its final
    /// order (role weights and name boosts applied), and the
    /// [`FUSE_DENSE`] chunks whose `model` vectors are nearest `vector`
    /// among the current chunks `query`'s filters keep, fused with
    /// [`RRF_K`] and [`RRF_DENSE_WEIGHT`]. Each result's score is its
    /// fused one. With no chunk on the dense side, the search is BM25's.
    ///
    /// `more` is set when a larger limit would return more: the fusion
    /// holds more chunks than the limit, or one of its two lists was
    /// itself cut. A list that was cut is at least as long as the limit,
    /// and the chunk it left out is in neither list (were it in the other
    /// one, the fusion would already be longer than the limit), so a
    /// larger limit brings it in.
    fn fused(
        &self,
        fts: &str,
        names: &[String],
        query: &SearchQuery<'_>,
        vector: &[i8],
        model: &str,
    ) -> Result<SearchResults> {
        let snapshot = self.conn.unchecked_transaction()?;
        let (dense, dense_more) = self.dense_ranked(vector, model, query)?;
        let (scored, more) = if dense.is_empty() {
            let (ranked, _, more) = self.rank(fts, names, query, precut_size(query))?;
            (ranked, more)
        } else {
            let deep = SearchQuery {
                limit: query.limit.max(FUSE_BM25),
                ..*query
            };
            let (bm25, _, bm25_more) = self.rank(fts, names, &deep, precut_size(&deep))?;
            let bm25: Vec<i64> = bm25.into_iter().map(|(id, _)| id).collect();
            let mut fused = rrf_scored(&bm25, &dense, RRF_K, RRF_DENSE_WEIGHT);
            let more = bm25_more || dense_more || fused.len() > query.limit as usize;
            fused.truncate(query.limit as usize);
            (fused, more)
        };
        let results = scored
            .into_iter()
            .map(|(id, score)| self.ranked_result(id, score))
            .collect::<Result<_>>();
        snapshot.finish()?;
        Ok(SearchResults {
            results: results?,
            more,
            ..SearchResults::default()
        })
    }

    /// The dense ranking: the [`FUSE_DENSE`] current chunks passing
    /// `query`'s filters whose `model` vector has the largest dot product
    /// with `vector`, or `query.limit` when that is more, best first, in
    /// one pass over [`DENSE`]. A chunk with no vector, or one of another
    /// length, is left out. The flag says whether the pass saw more chunks
    /// than the shortlist holds: it visits every candidate anyway, so
    /// counting them costs nothing.
    fn dense_ranked(
        &self,
        vector: &[i8],
        model: &str,
        query: &SearchQuery<'_>,
    ) -> Result<(Vec<i64>, bool)> {
        use std::cmp::Reverse;
        let mut stmt =
            self.conn
                .prepare_cached(&self.narrowed(DENSE.into(), DENSE_PATH, 5, query))?;
        let only = query.only.map(|scope| scope == Scope::Spec);
        let path = single_path(query.path);
        let mut values: Vec<&dyn rusqlite::ToSql> = vec![&model, &query.language, &path, &only];
        values.extend(glob_values(query.path, query.exclude));
        let mut rows = stmt.query(&values[..])?;
        // A corpus whose `max_results` is above the shortlist still gets
        // as many results as it asks for.
        let keep = FUSE_DENSE.max(usize::try_from(query.limit).unwrap_or(usize::MAX));
        // The worst of the shortlist on top, to be dropped first. An
        // internal search's limit has no cap, so past the ceiling the heap
        // grows only as chunks are found.
        let room = keep.min(MAX_RESULTS_CEILING as usize) + 1;
        let mut best: std::collections::BinaryHeap<Reverse<DenseHit>> =
            std::collections::BinaryHeap::with_capacity(room);
        // How many chunks had a vector to rank.
        let mut seen = 0_usize;
        while let Some(row) = rows.next()? {
            let rusqlite::types::ValueRef::Blob(stored) = row.get_ref(5)? else {
                continue;
            };
            if stored.len() != vector.len() {
                continue;
            }
            seen += 1;
            let dot = dot_bytes(stored, vector);
            if best.len() == keep && best.peek().is_some_and(|Reverse(worst)| dot < worst.dot) {
                continue;
            }
            best.push(Reverse(DenseHit {
                dot,
                source: Reverse(row.get(1)?),
                path: Reverse(row.get(2)?),
                start: Reverse(row.get(3)?),
                end: Reverse(row.get(4)?),
                id: Reverse(row.get(0)?),
            }));
            if best.len() > keep {
                best.pop();
            }
        }
        // Ascending `Reverse` is best first.
        let ranked = best
            .into_sorted_vec()
            .into_iter()
            .map(|Reverse(hit)| hit.id.0)
            .collect();
        Ok((ranked, seen > keep))
    }

    /// The best `query.limit` chunks that `chunk_fts` matches for `fts`,
    /// best first, within `query.only`.
    ///
    /// Ranking runs in two phases: phase 1 scores the matches and keeps the
    /// best `query.limit` chunk IDs ([`Store::rank`]); [`FETCH`] then reads
    /// text and snippets for those IDs alone.
    fn ranked(
        &self,
        fts: &str,
        names: &[String],
        query: &SearchQuery<'_>,
    ) -> Result<SearchResults> {
        self.ranked_with(fts, names, query, precut_size(query))
    }

    /// [`Store::ranked`] with the pre-cut's size given: `None` scores every
    /// match. Tests compare the two.
    fn ranked_with(
        &self,
        fts: &str,
        names: &[String],
        query: &SearchQuery<'_>,
        precut: Option<u32>,
    ) -> Result<SearchResults> {
        // One read transaction holds both phases, so an index run that
        // commits between them can't take away a chunk phase 1 chose.
        let snapshot = self.conn.unchecked_transaction()?;
        let (ranked, _, more) = self.rank(fts, names, query, precut)?;
        let results = ranked
            .into_iter()
            .map(|(id, score)| self.ranked_result(id, score))
            .collect::<Result<_>>();
        snapshot.finish()?;
        Ok(SearchResults {
            results: results?,
            more,
            ..SearchResults::default()
        })
    }

    /// Phase 1: the best `query.limit` chunk IDs and their scores, how
    /// they were found, and whether a match ranks below them.
    ///
    /// Every statement is asked for one row more than `query.limit`
    /// ([`Store::rank_rows`]). The rows come in one total order, so the
    /// first `query.limit` of them are the rows a statement asked for
    /// exactly that many returns, and the extra one, dropped here, says a
    /// larger limit would return more.
    ///
    /// [`RANK`], [`RANK_BOOSTED`] or [`RANK_LEGACY`] scores every match.
    /// With a `precut` of `n`, [`PRECUT`] first takes the `n` best matches
    /// by their BM25 score alone, reading only the full-text index, adds
    /// every chunk a name boost could lift ([`BOOSTED_CHUNKS`]), and the
    /// same statement's `_CUT` form scores those candidates alone. That
    /// answer stands when it is provably the full statement's: the pre-cut
    /// held every match, or the last of `query.limit` results scores
    /// strictly more than any match left out could. A match left out is
    /// not boosted and its BM25 score is at most the pre-cut's last,
    /// `raw_n`, so it scores at most `raw_n` × [`MAX_ROLE_WEIGHT`].
    /// Otherwise the full statement runs, as it does for a search with more
    /// than [`MAX_PRECUT_NAMES`] boosted names, and when the candidates hold
    /// no row past the limit while matches were left out: one of those
    /// might be the next result, and only the full statement knows.
    ///
    /// Before the pre-cut, a query of several terms tries to leave the
    /// chunks that hold only its common ones unscored
    /// ([`Store::rank_rare`]).
    fn rank(
        &self,
        fts: &str,
        names: &[String],
        query: &SearchQuery<'_>,
        precut: Option<u32>,
    ) -> Result<(Ranked, Phase1, bool)> {
        // Too many names would make the boost lookup's keys too many.
        let precut = precut.filter(|_| names.len() <= MAX_PRECUT_NAMES);
        // The old delimiter lookup can match a stored name containing the
        // delimiter across two eligible names. Retain it for multi-name
        // searches so even those unusual stored symbols rank identically.
        let (full, cut, bound_names, keys) = match names {
            [] => (RANK, RANK_CUT, String::new(), Vec::new()),
            [_] => (
                RANK_BOOSTED,
                RANK_BOOSTED_CUT,
                serde_json::to_string(names).expect("strings serialize to JSON"),
                names.to_vec(),
            ),
            _ => {
                let mut joined = String::from("\u{1f}");
                for name in names {
                    joined.push_str(name);
                    joined.push('\u{1f}');
                }
                let keys = if precut.is_some() {
                    boost_keys(names)
                } else {
                    Vec::new()
                };
                (RANK_LEGACY, RANK_LEGACY_CUT, joined, keys)
            }
        };
        if let Some(n) = precut {
            if let Some((ranked, more)) = self.rank_rare(cut, fts, &bound_names, &keys, query, n)? {
                return Ok((ranked, Phase1::Rare, more));
            }
            if let Some(ranked) = self.rank_cut(cut, fts, &bound_names, &keys, query, n)? {
                return Ok(ranked);
            }
        }
        let mut ranked = self.rank_rows(full, fts, &bound_names, query, None)?;
        let more = cut_to_limit(&mut ranked, query.limit);
        Ok((ranked, Phase1::Full, more))
    }

    /// The `_CUT` statement `sql` over the chunks holding one of the query's
    /// rarer terms and the chunks the boost `keys` name, or `None` when that
    /// can't be shown to be the full statement's answer or would not be
    /// cheaper than a pre-cut of `n`.
    ///
    /// `bm25()` is most of a search's time, and most matches hold only a
    /// common term: `TokenEndpoint` matches every chunk with `token` in it.
    /// The `_CUT` statement walks every match but scores its candidates
    /// alone, so this skips `bm25()` for the rest. It is exact: a chunk left
    /// out holds only the other terms, so each adds less than
    /// [`MAX_TERM_FACTOR`] times its IDF, and it is not boosted. Their sum
    /// times [`MAX_ROLE_WEIGHT`] is more than it can score, and the answer
    /// stands when the last of `query.limit` results scores strictly more.
    ///
    /// It starts from the rarest terms that more than `query.limit` chunks
    /// may hold, and enough of them that the rest hold at most [`RARE_REST`]
    /// of the bound. When the rest could still reach the last result, enough
    /// of them join the candidates that they no longer can, since more
    /// candidates never lower the last score.
    fn rank_rare(
        &self,
        sql: &str,
        fts: &str,
        bound_names: &str,
        keys: &[String],
        query: &SearchQuery<'_>,
        n: u32,
    ) -> Result<Option<(Ranked, bool)>> {
        let terms = query_terms(query.text);
        if !(2..=MAX_RARE_TERMS).contains(&terms.len()) {
            return Ok(None);
        }
        let mut count = self.conn.prepare_cached(TERM_MATCHES)?;
        let mut terms = terms
            .iter()
            .map(|term| {
                let term = join_terms(std::slice::from_ref(term), "");
                let matches = count.query_row([&term], |row| row.get::<_, u32>(0))?;
                Ok((matches, term))
            })
            .collect::<Result<Vec<_>>>()?;
        terms.retain(|&(matches, _)| matches > 0);
        terms.sort_unstable();
        let matches = |terms: &[(u32, String)]| -> u64 {
            terms.iter().map(|&(matches, _)| u64::from(matches)).sum()
        };
        let total = matches(&terms);
        // The pre-cut would hold every match, and that is cheaper still.
        if total < u64::from(n) {
            return Ok(None);
        }
        // The largest chunk ID is at least the number of rows, and an IDF
        // grows with that number, so none here is below FTS5's own.
        let rows: u32 = self
            .conn
            .prepare_cached("SELECT coalesce(max(id), 0) FROM chunk")?
            .query_row([], |row| row.get(0))?;
        let bound = |terms: &[(u32, String)]| -> f64 {
            let idfs: f64 = terms
                .iter()
                .map(|&(matches, _)| idf(rows, matches).max(MIN_IDF))
                .sum();
            // The margin covers rounding here and in FTS5's own sum.
            idfs * MAX_TERM_FACTOR * MAX_ROLE_WEIGHT * (1.0 + 1e-9)
        };
        let mut rare = 0;
        while rare < terms.len()
            && (matches(&terms[..rare]) <= u64::from(query.limit)
                || bound(&terms[rare..]) > RARE_REST * bound(&terms))
        {
            rare += 1;
        }
        loop {
            let (held, rest) = terms.split_at(rare);
            if rest.is_empty() || matches(held) * RARE_SHARE > total {
                return Ok(None);
            }
            let any: Vec<&str> = held.iter().map(|(_, term)| term.as_str()).collect();
            let mut stmt = self.conn.prepare_cached(MATCHES)?;
            let mut candidates: Vec<i64> = stmt
                .query_map([any.join(" OR ")], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            self.add_boosted_chunks(keys, &mut candidates)?;
            let candidates = serde_json::to_string(&candidates).expect("IDs serialize to JSON");
            let mut ranked = self.rank_rows(sql, fts, bound_names, query, Some(&candidates))?;
            // With no row past the limit, a chunk left out might be next.
            if !cut_to_limit(&mut ranked, query.limit) {
                return Ok(None);
            }
            let Some(&(_, last)) = ranked.last() else {
                return Ok(None);
            };
            if last > bound(rest) {
                return Ok(Some((ranked, true)));
            }
            while rare < terms.len() && last <= bound(&terms[rare..]) {
                rare += 1;
            }
        }
    }

    /// Adds to `candidates` every chunk the boost `keys` name.
    fn add_boosted_chunks(&self, keys: &[String], candidates: &mut Vec<i64>) -> Result<()> {
        if keys.is_empty() {
            return Ok(());
        }
        let mut stmt = self.conn.prepare_cached(BOOSTED_CHUNKS)?;
        let keys = serde_json::to_string(keys).expect("strings serialize to JSON");
        for id in stmt.query_map([keys], |row| row.get(0))? {
            candidates.push(id?);
        }
        Ok(())
    }

    /// The `_CUT` statement `sql` over the pre-cut of `n` and the chunks the
    /// boost `keys` name, or `None` when its answer can't be shown to be the
    /// full statement's.
    fn rank_cut(
        &self,
        sql: &str,
        fts: &str,
        bound_names: &str,
        keys: &[String],
        query: &SearchQuery<'_>,
        n: u32,
    ) -> Result<Option<(Ranked, Phase1, bool)>> {
        let (w_symbol, w_path, w_text) = COLUMN_WEIGHTS;
        let mut stmt = self.conn.prepare_cached(PRECUT)?;
        let precut: Vec<(i64, f64)> = stmt
            .query_map(params![fts, w_symbol, w_path, w_text, n], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        // Every statement matches the same full-text query, so no match
        // here is no result anywhere.
        if precut.is_empty() {
            return Ok(Some((Vec::new(), Phase1::Empty, false)));
        }
        let complete = precut.len() < n as usize;
        let mut candidates: Vec<i64> = precut.iter().map(|&(id, _)| id).collect();
        // A complete pre-cut already holds every chunk a boost could lift
        // into the results, since a result must match.
        if !complete {
            self.add_boosted_chunks(keys, &mut candidates)?;
        }
        let candidates = serde_json::to_string(&candidates).expect("IDs serialize to JSON");
        let mut ranked = self.rank_rows(sql, fts, bound_names, query, Some(&candidates))?;
        let more = cut_to_limit(&mut ranked, query.limit);
        // Fewer than `n` rows: the pre-cut held every match, so the
        // candidates' extra row is the only way there can be more.
        if complete {
            return Ok(Some((ranked, Phase1::Complete, more)));
        }
        let Some(&(_, raw_n)) = precut.last() else {
            return Ok(None);
        };
        // No row past `query.limit`: the filters dropped candidates. With
        // fewer rows than the limit, a match left out might take their
        // place; with exactly the limit, one might be the next result, and
        // the candidates can't say whether any passes the filters.
        if !more {
            return Ok(None);
        }
        let Some(&(_, last)) = ranked.last() else {
            return Ok(None);
        };
        // Strictly greater: a match left out can neither pass the last
        // result nor tie with it and win the tie-break. The extra row is a
        // match the filters keep, so there is more whatever was left out.
        Ok((last > raw_n * MAX_ROLE_WEIGHT).then_some((ranked, Phase1::Proved, true)))
    }

    /// The search statement `sql` as this file can run it. A file read at
    /// a schema from before chunks had their own role has no such columns,
    /// so there every chunk takes its document's role and weight, which is
    /// what the same file answered when it was written.
    fn for_schema<'a>(&self, sql: &'a str) -> std::borrow::Cow<'a, str> {
        if self.chunk_roles {
            return std::borrow::Cow::Borrowed(sql);
        }
        std::borrow::Cow::Owned(
            sql.replace(CHUNK_WEIGHT, "d.role_weight")
                .replace(CHUNK_ROLE, "d.role"),
        )
    }

    /// `sql` with the clauses for what only some queries narrow by: several
    /// paths, excludes and no test code. They follow the statement's own
    /// path clause, `anchor`, and bind from `?first` on, as [`glob_values`]
    /// orders them. A query with none of them gets `sql` back as it is, so
    /// it runs the statement, and the plan, it would without this.
    ///
    /// Leaving out test code reads the chunk's role, or its document's,
    /// from rows the statement reads anyway. A file from before chunks had
    /// a role has only its documents'.
    ///
    /// # Panics
    ///
    /// When a query narrows and `sql` has no `anchor`: the statements are
    /// constants of this file, so that is a bug in it, and running the
    /// statement without the filters would return what was to be left out.
    fn narrowed<'a>(
        &self,
        sql: std::borrow::Cow<'a, str>,
        anchor: &str,
        first: usize,
        query: &SearchQuery<'_>,
    ) -> std::borrow::Cow<'a, str> {
        let mut extra = glob_clauses(query.path, query.exclude.len(), first);
        if query.no_tests {
            let role = if self.chunk_roles {
                CHUNK_ROLE
            } else {
                "d.role"
            };
            extra.push_str(" AND ");
            extra.push_str(role);
            extra.push_str(" IS NOT 'test'");
        }
        if extra.is_empty() {
            return sql;
        }
        // In every build: a statement that lost its path clause would run
        // without the filters, and a search asked to leave out tests or
        // paths would return them. Stopping is the safe answer to that.
        assert!(
            sql.contains(anchor),
            "a search statement has no `{anchor}` to narrow after"
        );
        std::borrow::Cow::Owned(sql.replacen(anchor, &format!("{anchor}{extra}"), 1))
    }

    /// Runs the phase 1 statement `sql` for `query`, over the candidates
    /// `cut` (a JSON array of chunk IDs) for a `_CUT` statement. It asks
    /// for one row more than `query.limit`, which [`cut_to_limit`] drops:
    /// the statement has scored and ordered its matches by then, so the
    /// extra row costs one more entry in its sort.
    fn rank_rows(
        &self,
        sql: &str,
        fts: &str,
        bound_names: &str,
        query: &SearchQuery<'_>,
        cut: Option<&str>,
    ) -> Result<Ranked> {
        let (w_symbol, w_path, w_text) = COLUMN_WEIGHTS;
        let sql = self.narrowed(self.for_schema(sql), RANK_PATH, 12, query);
        let mut stmt = self.conn.prepare_cached(&sql)?;
        let only = query.only.map(|scope| scope == Scope::Spec);
        let rows_asked = query.limit.saturating_add(1);
        let path = single_path(query.path);
        let mut values: Vec<&dyn rusqlite::ToSql> = vec![
            &fts,
            &bound_names,
            &w_symbol,
            &w_path,
            &w_text,
            &query.language,
            &path,
            &rows_asked,
            &NAME_BOOST,
            &only,
        ];
        // `?11` is the candidates, which only a `_CUT` statement names. A
        // full statement with globs binds past it, so it is bound there
        // too, as NULL.
        let mut globs = glob_values(query.path, query.exclude).peekable();
        if cut.is_some() || globs.peek().is_some() {
            values.push(&cut);
        }
        values.extend(globs);
        let rows = stmt.query_map(&values[..], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The search result for the chunk `id`, which ranked with `score`. A
    /// fetched document stored without its text is a spec; one stored with
    /// its text is a generic page.
    fn ranked_result(&self, id: i64, score: f64) -> Result<SearchResult> {
        let mut stmt = self.conn.prepare_cached(&self.for_schema(FETCH))?;
        let result = stmt.query_row([id], |row| {
            let kind: String = row.get(0)?;
            let start: u32 = row.get(1)?;
            let end: u32 = row.get(2)?;
            let number: Option<String> = row.get(3)?;
            let parent_number: Option<String> = row.get(4)?;
            let text: String = row.get(5)?;
            let path: String = row.get(6)?;
            let dirty: bool = row.get(7)?;
            let source: String = row.get(8)?;
            let source_kind: String = row.get(9)?;
            let revision: String = row.get(10)?;
            let has_text: bool = row.get(13)?;
            let fetched = source_kind == "document";
            let is_spec = fetched && !has_text;
            let (snippet, snippet_truncated) = snippet(&text);
            let role = stored_role(row, 16)?.as_str();
            let citation = if is_spec {
                spec_citation(&source, &revision, &kind, number, parent_number)
            } else if fetched {
                document_citation(&source, &revision, start, end)
            } else {
                code_citation(&source, &revision, &path, start, end)
            };
            // A spec's citation already names its section.
            let heading = |i| -> rusqlite::Result<Option<String>> {
                Ok(if is_spec { None } else { row.get(i)? })
            };
            Ok(SearchResult {
                citation,
                kind,
                symbol: row.get(12)?,
                title: heading(14)?,
                anchor: heading(15)?,
                role,
                score,
                indexed_at: row.get(11)?,
                dirty: (!fetched).then_some(dirty),
                snippet,
                snippet_truncated,
                older_versions: None,
            })
        })?;
        Ok(result)
    }

    /// Sets each spec result's `older_versions`. Search reads only current
    /// versions, so each result's document is current.
    fn add_older_versions<'a>(
        &self,
        results: impl IntoIterator<Item = &'a mut SearchResult>,
    ) -> Result<()> {
        let mut by_name: HashMap<String, Option<Vec<String>>> = HashMap::new();
        for r in results {
            let Some((name, _)) = r.citation.split_once('@') else {
                continue;
            };
            if !by_name.contains_key(name) {
                let older = match self.current_document(name)? {
                    Some(current) => self.older_versions(name, current.id())?,
                    None => None,
                };
                by_name.insert(name.to_owned(), older);
            }
            r.older_versions.clone_from(&by_name[name]);
        }
        Ok(())
    }

    /// The [`query_names`] shared by at least one and at most
    /// [`MAX_NAME_DEFINITIONS`] definitions, counting a method that shares
    /// its enclosing class's name with that class.
    fn boosted_names(&self, text: &str) -> Result<Vec<String>> {
        let mut count = self.conn.prepare_cached(BOOSTED_NAME_COUNT)?;
        let mut names = Vec::new();
        for name in query_names(text) {
            let defined: u32 = count.query_row([&name], |row| row.get(0))?;
            if (1..=MAX_NAME_DEFINITIONS).contains(&defined) {
                names.push(name);
            }
        }
        Ok(names)
    }

    /// Refuses an index older than its maximum age with
    /// [`Error::StaleIndex`], unless `allow_stale` is set, when the age
    /// decides its freshness: it holds a git or document source, or none.
    /// A corpus of local checkouts is never refused on age; whether one
    /// changed is [`Store::query_staleness`], which queries report and
    /// never refuse on. Only an old index pays for the source lookup.
    ///
    /// Every query calls this first with its own `allow_stale`, so it is
    /// where a changed checkout would refuse rather than warn: return an
    /// error here when `self.query_staleness(allow_stale)?` is stale.
    pub fn check_fresh(&self, allow_stale: bool) -> Result<()> {
        let freshness = self.freshness()?;
        if freshness.is_stale() && !allow_stale && self.judged_by_age()? {
            return Err(Error::StaleIndex {
                corpus: self.corpus_name(),
                indexed_at: freshness.indexed_at,
                max_age_days: freshness.max_age_days,
            });
        }
        Ok(())
    }

    /// The corpus's name: its file's name without `.db`.
    fn corpus_name(&self) -> String {
        self.path
            .file_stem()
            .map_or_else(String::new, |s| s.to_string_lossy().into_owned())
    }
}

/// Registers codecite's SQL functions, once per connection:
/// `codecite_role_weight(path, source_kind, has_text)` and
/// `codecite_name_key(name)`. Search reads the stored `document.role_weight`
/// and `symbol.name_key` instead (#251), so no query of codecite's calls
/// these two; they compute the stored values for ad hoc SQL. The role
/// weight is the path convention's: a source whose manifest gives role
/// globs stores weights this function does not know (#300).
pub(super) fn register_functions(conn: &Connection) -> rusqlite::Result<()> {
    conn.create_scalar_function(
        "codecite_role_weight",
        3,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let path: String = ctx.get(0)?;
            let source_kind: String = ctx.get(1)?;
            let has_text: bool = ctx.get(2)?;
            Ok(Role::of_stored(&path, &source_kind, has_text).weight())
        },
    )?;
    conn.create_scalar_function(
        "codecite_name_key",
        1,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| Ok(ctx.get::<Option<String>>(0)?.map(|name| name_key(&name))),
    )?;
    // `codecite_lines(document_text.text, start, end)`: a chunk's text when the
    // chunk stores none, cut from its document's. Readers call it as
    // `coalesce(c.text, codecite_lines(t.text, c.start_line, c.end_line))`,
    // which reads the document's text only for a chunk without its own.
    conn.create_scalar_function(
        "codecite_lines",
        3,
        FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
        |ctx| {
            let Some(text) = ctx.get_raw(0).as_str_or_null()? else {
                return Ok(None);
            };
            let (start, end): (u32, u32) = (ctx.get(1)?, ctx.get(2)?);
            Ok(super::lines::line_span(text, start, end).map(str::to_owned))
        },
    )
}

/// The role weight phase 1 multiplies a chunk's BM25 score by: the chunk's
/// own when it stores one (test code inside a source file, #528), its
/// document's otherwise. Both are columns of rows the statement reads
/// anyway.
macro_rules! chunk_weight {
    () => {
        "coalesce(c.role_weight, d.role_weight)"
    };
}

/// The role [`FETCH`] reports: the chunk's own, or its document's.
macro_rules! chunk_role {
    () => {
        "coalesce(c.role, d.role)"
    };
}

/// [`chunk_weight!`] and [`chunk_role!`], for [`Store::for_schema`] to
/// replace.
const CHUNK_WEIGHT: &str = chunk_weight!();
const CHUNK_ROLE: &str = chunk_role!();

/// Phase 1's statements share one text: `$score` multiplies the weighted
/// BM25 score, `$joins` adds tables, and `$cut` adds a `WHERE` clause. The
/// full statements pass an empty `$cut`; the `_CUT` ones restrict the
/// matches to the chunk IDs of the JSON array `?11`, the candidates of a
/// pre-cut ([`PRECUT`]). Being one text, the two forms score, filter and
/// order the same way, so a chunk ranks the same in both.
macro_rules! rank_sql {
    ($score:literal, $joins:literal, $cut:expr) => {
        concat!(
            "SELECT c.id,
       -bm25(chunk_fts, ?3, ?4, ?5) * ",
            chunk_weight!(),
            $score,
            " AS score
     FROM chunk_fts
     JOIN chunk c ON c.id = chunk_fts.rowid
     JOIN document d ON d.id = c.document_id
     JOIN source s ON s.id = d.source_id",
            $joins,
            "
     WHERE chunk_fts MATCH ?1",
            $cut,
            " AND s.is_current
       AND (?6 IS NULL OR d.language = ?6)
       AND (?7 IS NULL OR d.path GLOB ?7)
       AND (?10 IS NULL OR (d.role = 'spec') = ?10)
     -- Break ties on what the result cites, not on c.id: a chunk ID
     -- records when the chunk was written, and a reindex keeps the
     -- IDs of unchanged files, so ID order differs from a fresh index.
     ORDER BY score DESC, s.name, d.path, c.start_line, c.end_line
     LIMIT ?8"
        )
    };
}

/// The dense ranking's candidates: every current chunk that `?2`
/// (language), `?3` (path glob) and `?4` (only specs, or none) keep, as
/// phase 1's statements filter them, with its source, path and lines for
/// ties and model `?1`'s vector for the text it was embedded as, which its
/// stored `embed_sha256` names. A chunk with no stored hash, or no vector
/// under it, is not a candidate. `CROSS JOIN` keeps the vectors the inner
/// loop, looked up by primary key: the scan is over the filtered chunks,
/// never over the vectors, and reads no text.
const DENSE: &str = "SELECT c.id, s.name, d.path, c.start_line, c.end_line, e.vector
     FROM chunk c
     JOIN document d ON d.id = c.document_id
     JOIN source s ON s.id = d.source_id
     CROSS JOIN embedding e ON e.chunk_sha256 = c.embed_sha256 AND e.model = ?1
     WHERE s.is_current
       AND (?2 IS NULL OR d.language = ?2)
       AND (?3 IS NULL OR d.path GLOB ?3)
       AND (?4 IS NULL OR (d.role = 'spec') = ?4)";

/// The path clause of phase 1's statements and of [`DENSE`], which
/// [`Store::narrowed`] writes a query's other filters after.
const RANK_PATH: &str = "AND (?7 IS NULL OR d.path GLOB ?7)";
const DENSE_PATH: &str = "AND (?3 IS NULL OR d.path GLOB ?3)";

/// When no names can be boosted, rank without probing the symbol table.
/// Multiplying by 1.0 keeps the arithmetic identical to `RANK_BOOSTED`.
/// Parameters use the same numbering as `RANK_BOOSTED`.
macro_rules! rank_plain {
    ($cut:expr) => {
        rank_sql!(" * 1.0", "", $cut)
    };
}

/// Phase 1 with one boosted name: SQLite materializes the matching symbol
/// IDs from the JSON array `?2`, then checks candidates against that set.
macro_rules! rank_boosted {
    ($cut:expr) => {
        rank_sql!(
            "
         * CASE WHEN c.symbol_id IN (
                  SELECT id FROM symbol WHERE name_key IN (
                    SELECT value FROM json_each(?2)
                  )
                ) THEN ?9 ELSE 1.0 END",
            "",
            $cut
        )
    };
}

/// Retain the original name comparison for queries with several boosted
/// names: `?2` holds each name between U+001F separators.
macro_rules! rank_legacy {
    ($cut:expr) => {
        rank_sql!(
            "
         * CASE WHEN instr(?2, char(31) || sym.name_key || char(31)) > 0
                THEN ?9 ELSE 1.0 END",
            "
     LEFT JOIN symbol sym ON sym.id = c.symbol_id",
            $cut
        )
    };
}

/// The `WHERE` clause that restricts a `_CUT` statement to the pre-cut's
/// candidates. The unary `+` keeps the test out of FTS5's hands: given a
/// rowid constraint, FTS5 looks every candidate up in the match's doclists,
/// rereading a common word's doclist once per candidate (Linux
/// `task_struct`: 570,000 page reads at a pre-cut of 200). Without it FTS5
/// walks the match once and SQLite drops the rows the test fails.
macro_rules! cut {
    () => {
        " AND +chunk_fts.rowid IN (SELECT value FROM json_each(?11))"
    };
}

/// Phase 1 with no boosted name: scores every match.
const RANK: &str = rank_plain!("");
/// Phase 1 with one boosted name.
const RANK_BOOSTED: &str = rank_boosted!("");
/// Phase 1 with several boosted names.
const RANK_LEGACY: &str = rank_legacy!("");
/// [`RANK`] over the candidates `?11` alone.
const RANK_CUT: &str = rank_plain!(cut!());
/// [`RANK_BOOSTED`] over the candidates `?11` alone.
const RANK_BOOSTED_CUT: &str = rank_boosted!(cut!());
/// [`RANK_LEGACY`] over the candidates `?11` alone.
const RANK_LEGACY_CUT: &str = rank_legacy!(cut!());

/// The pre-cut of phase 1: the best `?5` matches by their weighted BM25
/// score alone, before the role weight and the name boost, best first.
/// It reads the full-text index and nothing else: no chunk, document or
/// source row. The column weights `?2`, `?3` and `?4` are phase 1's, so
/// each `raw` is the same number the full statement multiplies.
const PRECUT: &str = "SELECT rowid, -bm25(chunk_fts, ?2, ?3, ?4) AS raw
     FROM chunk_fts
     WHERE chunk_fts MATCH ?1
     ORDER BY raw DESC
     LIMIT ?5";

/// How many chunks match the full-text query `?1`.
const TERM_MATCHES: &str = "SELECT count(*) FROM chunk_fts WHERE chunk_fts MATCH ?1";

/// The chunks that match the full-text query `?1`, unscored.
const MATCHES: &str = "SELECT rowid FROM chunk_fts WHERE chunk_fts MATCH ?1";

/// FTS5's IDF of a term that `matches` of `rows` chunks hold, before it
/// raises one that isn't positive to [`MIN_IDF`].
fn idf(rows: u32, matches: u32) -> f64 {
    let (rows, matches) = (f64::from(rows), f64::from(matches));
    ((rows - matches + 0.5) / (matches + 0.5)).ln()
}

/// Cuts phase 1's rows, asked for with one more than `limit`
/// ([`Store::rank_rows`]), to `limit`, and says whether there was a row to
/// drop: a match ranking below the last one kept.
fn cut_to_limit(ranked: &mut Ranked, limit: u32) -> bool {
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let more = ranked.len() > limit;
    ranked.truncate(limit);
    more
}

/// The pre-cut's size for `query`, or `None` to score every match.
///
/// A filter (language, path, exclude, no tests, `only`) skips the pre-cut.
/// The full statement computes BM25 only for the matches the filter keeps, while [`PRECUT`]
/// computes it for every match, which on a warm page cache costs more than
/// the chunk reads it saves: a path filter's search took twice as long on
/// FHIR and Kubernetes with the pre-cut.
fn precut_size(query: &SearchQuery<'_>) -> Option<u32> {
    let filtered = query.language.is_some()
        || !query.path.is_empty()
        || !query.exclude.is_empty()
        || query.no_tests
        || query.only.is_some();
    (!filtered).then(|| PRECUT_FACTOR.saturating_mul(query.limit))
}

/// The chunks of the symbols whose name key is in the JSON array `?1`:
/// every chunk a name boost could lift, matched or not.
const BOOSTED_CHUNKS: &str = "SELECT c.id
     FROM symbol sym
     JOIN chunk c ON c.symbol_id = sym.id
     WHERE sym.name_key IN (SELECT value FROM json_each(?1))";

/// Every stored name key the legacy statement's `instr` test boosts for
/// `names`: each run of consecutive names joined with U+001F. The test
/// looks for U+001F, the key, U+001F inside U+001F, the names, U+001F, and
/// no name is empty or holds U+001F, so a key it finds starts at the start
/// of one name and ends at the end of a later one.
fn boost_keys(names: &[String]) -> Vec<String> {
    let mut keys = Vec::new();
    for i in 0..names.len() {
        for j in i..names.len() {
            keys.push(names[i..=j].join("\u{1f}"));
        }
    }
    keys
}

/// Phase 2 of a search: what a result shows of the chunk `?1`, its text
/// included. A chunk of a document that stores its text stores none of its
/// own, so its text is cut from the document's.
const FETCH: &str = concat!(
    "SELECT c.kind, c.start_line, c.end_line, c.number, p.number,
       coalesce(c.text, codecite_lines(t.text, c.start_line, c.end_line)), d.path,
       d.dirty, s.name, s.kind, s.revision, s.indexed_at, sym.display_name,
       t.document_id IS NOT NULL, c.title, c.anchor, ",
    chunk_role!(),
    "
     FROM chunk c
     JOIN document d ON d.id = c.document_id
     LEFT JOIN document_text t ON t.document_id = d.id
     JOIN source s ON s.id = d.source_id
     LEFT JOIN chunk p ON p.id = c.parent_id
     LEFT JOIN symbol sym ON sym.id = c.symbol_id
     WHERE c.id = ?1"
);

/// How many definitions share the name key `?1`. A method nested in a class
/// of the same name in the same file (a Java or C# constructor, say) counts
/// with that class, in every language. Other methods, and classes in
/// different files, count separately.
const BOOSTED_NAME_COUNT: &str = "SELECT count(*)
    FROM symbol s
    WHERE s.name_key = ?1
      AND NOT (coalesce(s.kind, '') = 'method' AND EXISTS (
        SELECT 1 FROM symbol parent
        WHERE parent.document_id = s.document_id
          AND parent.kind = 'class'
          AND parent.display_name = s.display_name
          AND parent.start_line <= s.start_line
          AND parent.end_line >= s.end_line
      ))";

/// Turns the user's text into an FTS5 query, or `None` when it has no
/// terms.
///
/// Each term is quoted, so FTS5 reads it as a plain string and never as
/// syntax (`AND`, `NEAR`, `col:`, `*`), and the terms are joined with `OR`.
fn fts_query(text: &str) -> Option<String> {
    let terms = query_terms(text);
    (!terms.is_empty()).then(|| join_terms(&terms, " OR "))
}

/// The query's terms, as the index splits text, lowercased and without
/// repeats, in the order they first appear.
fn query_terms(text: &str) -> Vec<String> {
    // The tokenizer folds case, so `NEAR` and `near` are one term.
    let mut seen: Vec<String> = Vec::new();
    for term in text_terms(text).to_lowercase().split(' ') {
        if !term.is_empty() && !seen.iter().any(|t| t == term) {
            seen.push(term.to_owned());
        }
    }
    seen
}

/// Each term quoted, with `"` doubled, joined with `op`.
fn join_terms(terms: &[String], op: &str) -> String {
    let quoted: Vec<String> = terms
        .iter()
        .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
        .collect();
    quoted.join(op)
}

/// The names a query can mean: each word, and all the words run together,
/// so `validate token` names both `validate` and `validateToken`. Each is a
/// [`name_key`].
fn query_names(text: &str) -> Vec<String> {
    let mut names: Vec<String> = text
        .split(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
        .map(name_key)
        .filter(|w| !w.is_empty())
        .collect();
    if names.len() > 1 {
        names.push(names.concat());
    }
    let mut seen = std::collections::HashSet::new();
    names.retain(|name| seen.insert(name.clone()));
    names
}

/// A name as the search compares it: lowercase, without `_` or `-`.
pub(super) fn name_key(name: &str) -> String {
    name.chars()
        .filter(|&c| c != '_' && c != '-')
        .flat_map(char::to_lowercase)
        .collect()
}

/// `repo@sha:path#L10-L42`, or `#L10` for one line.
pub(super) fn code_citation(
    source: &str,
    revision: &str,
    path: &str,
    start: u32,
    end: u32,
) -> String {
    if start == end {
        format!("{source}@{revision}:{path}#L{start}")
    } else {
        format!("{source}@{revision}:{path}#L{start}-L{end}")
    }
}

/// `doc@sha256:<12 hex>#L3-L9`, or `#L3` for one line: lines of a fetched
/// document that is not a spec.
pub(super) fn document_citation(doc: &str, sha256: &str, start: u32, end: u32) -> String {
    let hash = sha256.get(..12).unwrap_or(sha256);
    if start == end {
        format!("{doc}@sha256:{hash}#L{start}")
    } else {
        format!("{doc}@sha256:{hash}#L{start}-L{end}")
    }
}

/// `doc@sha256:<12 hex>#section-<n>`, or `…#section-<n>/step-<k>` for a step,
/// whose section is its parent's number.
pub(super) fn spec_citation(
    doc: &str,
    sha256: &str,
    kind: &str,
    number: Option<String>,
    parent_number: Option<String>,
) -> String {
    let hash = sha256.get(..12).unwrap_or(sha256);
    let number = number.unwrap_or_default();
    match (kind, parent_number) {
        ("step", Some(section)) => format!("{doc}@sha256:{hash}#section-{section}/step-{number}"),
        _ => format!("{doc}@sha256:{hash}#section-{number}"),
    }
}

/// The first [`MAX_SNIPPET_LINES`] lines of a chunk's text, cut to
/// [`MAX_SNIPPET_BYTES`], and whether anything was left out.
pub(super) fn snippet(text: &str) -> (String, bool) {
    let mut lines = text.lines();
    let kept: Vec<&str> = lines.by_ref().take(MAX_SNIPPET_LINES).collect();
    let more_lines = lines.next().is_some();
    let joined = kept.join("\n");
    let (cut, over) = byte_prefix(&joined, MAX_SNIPPET_BYTES);
    (cut.to_owned(), over || more_lines)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkRecord, Citation, DocumentRecord, Keyword, SourceRecord, SymbolRecord};
    use std::path::{Path, PathBuf};

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
    /// The one function named `validate`. Its long body dilutes its BM25
    /// score below another chunk's.
    const VALIDATE: &str = "pub fn validate(token: &str) -> Result<Claims, Error> {
    let claims = decode(token)?;
    check_expiry(&claims)?;
    check_audience(&claims)
}";
    const SHA256: &str = "1a2b3c4d5e6f00000000000000000000000000000000000000000000000000ff";
    // The original join-based query is retained as a correctness oracle.
    const ORIGINAL_RANK: &str = "SELECT c.id,
       -bm25(chunk_fts, ?3, ?4, ?5) * coalesce(c.role_weight, d.role_weight)
         * CASE WHEN instr(?2, char(31) || sym.name_key || char(31)) > 0
                THEN ?9 ELSE 1.0 END AS score
     FROM chunk_fts
     JOIN chunk c ON c.id = chunk_fts.rowid
     JOIN document d ON d.id = c.document_id
     JOIN source s ON s.id = d.source_id
     LEFT JOIN symbol sym ON sym.id = c.symbol_id
     WHERE chunk_fts MATCH ?1 AND s.is_current
       AND (?6 IS NULL OR d.language = ?6)
       AND (?7 IS NULL OR d.path GLOB ?7)
       AND (?10 IS NULL OR (d.role = 'spec') = ?10)
     ORDER BY score DESC, s.name, d.path, c.start_line, c.end_line
     LIMIT ?8";

    /// A store holding a small fixture corpus, in its own directory.
    struct Fixture {
        store: Store,
        dir: tempfile::TempDir,
    }

    impl Fixture {
        fn search(&self, text: &str) -> Vec<SearchResult> {
            self.store.search(&query(text)).unwrap()
        }

        fn citations(&self, query: &SearchQuery<'_>) -> Vec<String> {
            let results = self.store.search(query).unwrap();
            results.into_iter().map(|r| r.citation).collect()
        }

        fn path(&self) -> PathBuf {
            self.dir.path().join("demo.db")
        }

        fn raw(&self) -> rusqlite::Connection {
            rusqlite::Connection::open(self.path()).unwrap()
        }
    }

    fn query(text: &str) -> SearchQuery<'_> {
        SearchQuery {
            text,
            language: None,
            path: &[],
            exclude: &[],
            no_tests: false,
            only: None,
            limit: 10,
            allow_stale: false,
            dense: None,
        }
    }

    fn code_source(name: &str) -> SourceRecord<'_> {
        SourceRecord {
            name,
            kind: "local",
            url: "/src/app",
            revision: HEAD,
            is_current: true,
            obsoleted_by: None,
            updated_by: None,
            role_globs: None,
        }
    }

    fn chunk<'a>(
        kind: &'a str,
        lines: (u32, u32),
        text: &'a str,
        symbol: Option<&'a str>,
    ) -> ChunkRecord<'a> {
        ChunkRecord {
            kind,
            start_line: lines.0,
            end_line: lines.1,
            text,
            number: None,
            anchor: None,
            title: None,
            parent: None,
            strength: &[],
            symbol: symbol.map(|name| SymbolRecord {
                id: format!("codecite . app . {name}()."),
                display_name: name,
                kind: "function",
            }),
            test: false,
        }
    }

    fn file<'a>(
        path: &'a str,
        language: &'a str,
        dirty: bool,
        chunks: Vec<ChunkRecord<'a>>,
    ) -> DocumentRecord<'a> {
        DocumentRecord {
            path,
            language: Some(language),
            content_hash: path.as_bytes(),
            size_bytes: 1,
            dirty,
            text: None,
            chunks,
        }
    }

    /// One spec version: section 4.3 with step 2, which holds MUST.
    fn spec<'a>(text: &'a str) -> DocumentRecord<'a> {
        let section = ChunkRecord {
            kind: "section",
            number: Some("4.3"),
            anchor: Some("checking"),
            title: Some("Checking DPoP Proofs"),
            ..chunk("section", (10, 20), "Checking DPoP Proofs", None)
        };
        let step = ChunkRecord {
            kind: "step",
            number: Some("2"),
            anchor: Some("checking"),
            parent: Some(0),
            strength: &[Keyword::Must],
            ..chunk("step", (12, 13), text, None)
        };
        DocumentRecord {
            path: "rfc9449",
            language: None,
            content_hash: text.as_bytes(),
            size_bytes: 1,
            dirty: false,
            text: None,
            chunks: vec![section, step],
        }
    }

    fn spec_source<'a>(sha256: &'a str, is_current: bool) -> SourceRecord<'a> {
        SourceRecord {
            name: "rfc9449",
            kind: "document",
            url: "https://www.rfc-editor.org/rfc/rfc9449.html",
            revision: sha256,
            is_current,
            obsoleted_by: None,
            updated_by: None,
            role_globs: None,
        }
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let docs = [
            // Says "validate" most often, but defines nothing by that name.
            file(
                "src/checks.rs",
                "rust",
                false,
                vec![chunk(
                    "function",
                    (1, 3),
                    "fn checks() { validate(); validate(); validate(); }",
                    Some("checks"),
                )],
            ),
            file(
                "src/validate.rs",
                "rust",
                true,
                vec![chunk("function", (5, 9), VALIDATE, Some("validate"))],
            ),
            file(
                "web/validate_token.ts",
                "typescript",
                false,
                vec![chunk(
                    "function",
                    (1, 9),
                    "export function validateToken(token) { return validate(token); }",
                    Some("validateToken"),
                )],
            ),
            file(
                "README.md",
                "markdown",
                false,
                vec![chunk(
                    "section",
                    (1, 2),
                    "# App\nValidates the token.",
                    None,
                )],
            ),
        ];
        for doc in &docs {
            store.write_document(app, doc).unwrap();
        }
        let old = "a".repeat(64);
        let current = store.upsert_source(&spec_source(SHA256, true)).unwrap();
        store
            .write_document(current, &spec("The jti MUST be unique."))
            .unwrap();
        let older = store.upsert_source(&spec_source(&old, false)).unwrap();
        store
            .write_document(older, &spec("The jti MUST be unique, said the old one."))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        drop(store);
        let store = Store::open_read_only(&dir.path().join("demo.db")).unwrap();
        Fixture { store, dir }
    }

    /// Moves the corpus's `indexed_at` back by `days`.
    fn backdate(path: &Path, days: u32) {
        rusqlite::Connection::open(path)
            .unwrap()
            .execute(
                "UPDATE meta SET value = strftime('%Y-%m-%dT%H:%M:%SZ', 'now', ?1)
                 WHERE key = 'indexed_at'",
                [format!("-{days} days")],
            )
            .unwrap();
    }

    #[test]
    fn a_spec_result_names_its_documents_older_versions() {
        let f = fixture();
        let results = f.search("jti unique");
        let spec = results.iter().find(|r| r.role == "spec").unwrap();
        assert_eq!(
            spec.older_versions.as_deref(),
            Some(&["rfc9449@sha256:aaaaaaaaaaaa".to_owned()][..])
        );
        assert!(
            results
                .iter()
                .filter(|r| r.role != "spec")
                .all(|r| r.older_versions.is_none())
        );
    }

    #[test]
    fn an_exact_symbol_name_comes_first() {
        let f = fixture();
        let results = f.search("validate");
        assert_eq!(results[0].symbol.as_deref(), Some("validate"));
        assert_eq!(
            results[0].citation,
            format!("app@{HEAD}:src/validate.rs#L5-L9")
        );
        // The printed score is the one the order uses.
        let scores: Vec<f64> = results.iter().map(|r| r.score).collect();
        assert!(scores.windows(2).all(|w| w[0] >= w[1]), "{scores:?}");
    }

    #[test]
    fn a_symbol_named_by_any_query_word_comes_first() {
        let f = fixture();
        for text in ["validate rust", "how does validate work", "VALIDATE"] {
            let results = f.search(text);
            assert_eq!(results[0].symbol.as_deref(), Some("validate"), "{text}");
        }
        // The words run together name `validateToken`, and `_` is ignored.
        assert_eq!(
            f.search("validate_token")[0].symbol.as_deref(),
            Some("validateToken")
        );
    }

    #[test]
    fn source_outranks_the_tests_and_examples_that_use_it() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        // The same text in each, so only the role tells them apart, and an
        // unrelated file so the term is not in every document.
        let text = "app.add_middleware(TokenMiddleware)";
        let docs = [
            ("tests/test_app.py", text),
            ("examples/app.py", text),
            ("src/app.py", text),
            ("src/other.py", "def unrelated(): pass"),
        ];
        for (path, text) in docs {
            let doc = file(
                path,
                "python",
                false,
                vec![chunk("window", (1, 1), text, None)],
            );
            store.write_document(app, &doc).unwrap();
        }
        store.set_indexed_at(30).unwrap();
        let results = store.search(&query("add middleware")).unwrap();
        let roles: Vec<&str> = results.iter().map(|r| r.role).collect();
        assert_eq!(roles, ["source", "example", "test"], "{results:?}");

        // The weight is read from the document row, not worked out again
        // for each candidate: a stored weight is what the score multiplies.
        store
            .conn
            .execute(
                "UPDATE document SET role_weight = 2.0 WHERE path = 'tests/test_app.py'",
                [],
            )
            .unwrap();
        let results = store.search(&query("add middleware")).unwrap();
        let roles: Vec<&str> = results.iter().map(|r| r.role).collect();
        assert_eq!(roles, ["test", "source", "example"], "{results:?}");
    }

    #[test]
    fn test_code_inside_a_source_file_ranks_as_a_test_files_does() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        // The same text three times, so only the role tells the chunks
        // apart: in a source file, in a test inside that file and in a
        // test file.
        let text = "validate_nonce(token, audience)";
        let in_file_test = ChunkRecord {
            test: true,
            ..chunk("function", (10, 10), text, Some("nonce_is_checked"))
        };
        let docs = [
            file(
                "src/validate.rs",
                "rust",
                false,
                vec![chunk("function", (1, 1), text, Some("check")), in_file_test],
            ),
            file(
                "tests/validate.rs",
                "rust",
                false,
                vec![chunk(
                    "function",
                    (1, 1),
                    text,
                    Some("nonce_in_a_test_file"),
                )],
            ),
        ];
        for doc in &docs {
            store.write_document(app, doc).unwrap();
        }
        store.set_indexed_at(30).unwrap();
        let results = store.search(&query("validate nonce audience")).unwrap();
        let got: Vec<(&str, &str)> = results
            .iter()
            .map(|r| (r.symbol.as_deref().unwrap(), r.role))
            .collect();
        // Path, then line, breaks the tie between the two tests.
        assert_eq!(
            got,
            [
                ("check", "source"),
                ("nonce_is_checked", "test"),
                ("nonce_in_a_test_file", "test"),
            ],
            "{results:?}"
        );
        // The in-file test carries the role and weight a test file's
        // document does; every other chunk stores none of its own.
        let stored: Vec<(Option<String>, Option<f64>)> = store
            .conn
            .prepare("SELECT role, role_weight FROM chunk ORDER BY id")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let test = (Some("test".to_owned()), Some(Role::Test.weight()));
        assert_eq!(stored, [(None, None), test, (None, None)]);
        // Same weight, and the symbol's length is all that tells the two
        // tests' scores apart.
        assert!(results[0].score > 2.0 * results[1].score, "{results:?}");
        assert!(results[2].score > 0.9 * results[1].score, "{results:?}");

        // A query that asks for the test by name still finds it first: the
        // name boost outweighs the role, as it does for a test file's.
        for name in ["nonce_is_checked", "nonce_in_a_test_file"] {
            let results = store.search(&query(name)).unwrap();
            assert_eq!(results[0].symbol.as_deref(), Some(name), "{results:?}");
            assert_eq!(results[0].role, "test");
        }

        // The pre-cut and the full statement agree on it.
        let q = query("validate nonce audience");
        let fts = fts_query(q.text).unwrap();
        let full = store.ranked_with(&fts, &[], &q, None).unwrap();
        let cut = store.ranked_with(&fts, &[], &q, Some(1)).unwrap();
        assert_eq!(full.results, cut.results);
        assert_eq!(full.results[1].role, "test");
        drop(store);

        // The file as schema 21 left it has no role on a chunk. It is
        // read-compatible: every chunk there has its document's role.
        let path = dir.path().join("demo.db");
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch(
            "ALTER TABLE chunk DROP COLUMN role;
             ALTER TABLE chunk DROP COLUMN role_weight;
             UPDATE meta SET value = '21' WHERE key = 'schema_version';",
        )
        .unwrap();
        drop(raw);
        let store = Store::open_read_only(&path).unwrap();
        assert!(store.schema_warning().is_some());
        let results = store.search(&query("validate nonce audience")).unwrap();
        let roles: Vec<&str> = results.iter().map(|r| r.role).collect();
        assert_eq!(roles, ["source", "source", "test"], "{results:?}");
    }

    #[test]
    fn name_lookups_use_the_name_key_index() {
        let f = fixture();
        for (sql, params) in [
            (BOOSTED_NAME_COUNT, 1),
            (super::super::definition::SIMILAR_NAMES, 2),
        ] {
            let plan: Vec<String> = f
                .store
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map(
                    rusqlite::params_from_iter(["validate", "10"].iter().take(params)),
                    |row| row.get(3),
                )
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            assert!(
                plan.iter().any(|step| step.contains("symbol_name_key")),
                "{sql}: {plan:?}"
            );
        }
    }

    #[test]
    fn ranking_reads_no_text() {
        // Phase 1 orders every match, so it must not read a chunk's or a
        // document's text; phase 2 reads it for the results only.
        assert!(!RANK.contains("text"), "{RANK}");
        assert!(FETCH.contains("c.text"), "{FETCH}");
    }

    #[test]
    fn a_symbol_match_outranks_the_same_words_in_text() {
        let f = fixture();
        let results = f.search("validate token");
        assert_eq!(results[0].symbol.as_deref(), Some("validateToken"));
    }

    #[test]
    fn results_carry_their_citation_and_freshness() {
        let f = fixture();
        let results = f.search("validate");
        let code = results
            .iter()
            .find(|r| r.symbol.as_deref() == Some("validate"))
            .unwrap();
        assert_eq!(code.kind, "function");
        assert_eq!(code.dirty, Some(true));
        assert_eq!(code.snippet, VALIDATE);
        assert!(!code.snippet_truncated);
        assert_eq!(code.indexed_at.len(), "2026-10-20T06:00:00Z".len());
        assert!(matches!(code.citation.parse(), Ok(Citation::Code(_))));

        let results = f.search("jti");
        assert_eq!(results.len(), 1, "only the current version");
        let step = &results[0];
        assert_eq!(
            step.citation,
            "rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2"
        );
        assert!(matches!(step.citation.parse(), Ok(Citation::Spec(_))));
        assert_eq!(step.kind, "step");
        assert_eq!(step.dirty, None);
        assert_eq!(step.snippet, "The jti MUST be unique.");
        let section = &f.search("checking dpop")[0];
        assert_eq!(section.citation, "rfc9449@sha256:1a2b3c4d5e6f#section-4.3");
    }

    #[test]
    fn json_has_the_documented_shape() {
        let f = fixture();
        let code = serde_json::to_value(&f.search("validate")[0]).unwrap();
        assert_eq!(
            code["citation"],
            format!("app@{HEAD}:src/validate.rs#L5-L9")
        );
        assert_eq!(code["symbol"], "validate");
        assert_eq!(code["dirty"], true);
        assert!(code["score"].is_f64());
        assert_eq!(code["role"], "source");
        let spec = serde_json::to_value(&f.search("jti")[0]).unwrap();
        // A `Value`'s keys are sorted. A spec result has no symbol or dirty;
        // this one's document has an older version pinned.
        let keys: Vec<&String> = spec.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "citation",
                "indexed_at",
                "kind",
                "older_versions",
                "role",
                "score",
                "snippet",
                "snippet_truncated"
            ]
        );
    }

    #[test]
    fn search_json_has_no_license_or_instruction() {
        let f = fixture();
        for query in ["validate", "jti"] {
            let results = f.search(query);
            assert!(!results.is_empty(), "{query}");
            for result in results {
                let json = serde_json::to_value(&result).unwrap();
                let object = json.as_object().unwrap();
                let named = |key: &String| key.starts_with("license") || key == "instruction";
                assert!(!object.keys().any(named), "{json}");
            }
        }
    }

    #[test]
    fn filters_narrow_the_results() {
        let f = fixture();
        let by_language = SearchQuery {
            language: Some("typescript"),
            ..query("validate")
        };
        assert_eq!(
            f.citations(&by_language),
            [format!("app@{HEAD}:web/validate_token.ts#L1-L9")]
        );
        let by_path = SearchQuery {
            path: &["src/*".to_owned()],
            ..query("validate")
        };
        let paths = f.citations(&by_path);
        assert_eq!(paths.len(), 2, "{paths:?}");
        assert!(paths.iter().all(|c| c.contains(":src/")), "{paths:?}");
        let limited = SearchQuery {
            limit: 1,
            ..query("validate")
        };
        assert_eq!(f.citations(&limited).len(), 1);
        let nothing = SearchQuery {
            language: Some("go"),
            ..query("validate")
        };
        assert!(f.citations(&nothing).is_empty());
    }

    fn globs(globs: &[&str]) -> Vec<String> {
        globs.iter().map(|g| (*g).to_owned()).collect()
    }

    #[test]
    fn several_paths_keep_a_file_any_of_them_matches() {
        let f = fixture();
        let at = |path: &[&str]| {
            f.citations(&SearchQuery {
                path: &globs(path),
                ..query("validate")
            })
        };
        let all = f.citations(&query("validate"));
        let (src, web) = (at(&["src/*"]), at(&["web/*"]));
        assert_eq!((src.len(), web.len()), (2, 1), "{src:?} {web:?}");
        // Both globs' files, in the order the whole list has them.
        let both = at(&["src/*", "web/*"]);
        let expected: Vec<String> = all
            .iter()
            .filter(|c| src.contains(c) || web.contains(c))
            .cloned()
            .collect();
        assert_eq!(both, expected);
        assert_eq!(both.len(), 3);
        // A glob that matches no file adds none, and the order of the
        // globs changes nothing.
        assert_eq!(at(&["src/*", "nowhere/*"]), src);
        assert_eq!(at(&["web/*", "src/*"]), both);
        // An exclude takes its files out of what the paths keep.
        let q = SearchQuery {
            path: &globs(&["src/*", "web/*"]),
            exclude: &globs(&["*checks*", "*.ts"]),
            ..query("validate")
        };
        assert_eq!(
            f.citations(&q),
            [format!("app@{HEAD}:src/validate.rs#L5-L9")]
        );
    }

    #[test]
    fn an_exclude_leaves_its_files_out_of_every_ranking() {
        let f = fixture();
        let all = f.citations(&query("validate"));
        let q = SearchQuery {
            exclude: &globs(&["src/*", "README*"]),
            ..query("validate")
        };
        let kept: Vec<String> = all
            .iter()
            .filter(|c| !c.contains(":src/") && !c.contains("README"))
            .cloned()
            .collect();
        assert!(!kept.is_empty() && kept.len() < all.len(), "{all:?}");
        assert_eq!(f.citations(&q), kept);
        // The cut statement leaves them out as the full one does.
        let fts = fts_query(q.text).unwrap();
        for precut in [None, Some(1), Some(50)] {
            let found = f.store.ranked_with(&fts, &[], &q, precut).unwrap();
            let cited: Vec<String> = found.results.into_iter().map(|r| r.citation).collect();
            assert_eq!(cited, kept, "{precut:?}");
        }
        // With a boosted name, and with several: the other two statements.
        for text in ["validate", "validate checks"] {
            let q = SearchQuery {
                exclude: &globs(&["src/validate*"]),
                ..query(text)
            };
            let cited = f.citations(&q);
            let whole: Vec<String> = f
                .citations(&query(text))
                .into_iter()
                .filter(|c| !c.contains("src/validate"))
                .collect();
            assert_eq!(cited, whole, "{text}");
        }

        // The dense ranking, alone and fused.
        let (_dir, store) = embedded();
        let dense = SearchQuery {
            exclude: &globs(&["web/*", "*beta*"]),
            ..dense_query("nomatch")
        };
        assert_eq!(
            cited(&store.search(&dense).unwrap()),
            [
                format!("app@{HEAD}:src/gamma.rs#L1"),
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2".to_owned(),
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3".to_owned(),
            ]
        );
        let several = SearchQuery {
            path: &globs(&["web/*", "src/beta*"]),
            ..dense_query("nomatch")
        };
        assert_eq!(
            cited(&store.search(&several).unwrap()),
            [
                format!("app@{HEAD}:web/delta.ts#L1"),
                format!("app@{HEAD}:src/beta.rs#L1"),
            ]
        );
        let fused = SearchQuery {
            exclude: &globs(&["src/alpha*", "web/*"]),
            ..dense_query("widget sprocket")
        };
        let results = store.search(&fused).unwrap();
        let whole = store.search(&dense_query("widget sprocket")).unwrap();
        assert!(cited(&whole).iter().any(|c| c.contains("alpha")));
        assert!(cited(&whole).iter().any(|c| c.contains("web/")));
        assert!(!results.is_empty());
        assert!(
            !cited(&results)
                .iter()
                .any(|c| c.contains("alpha") || c.contains("web/")),
            "{results:?}"
        );
        store.set_retrieval(Retrieval::Dense).unwrap();
        let model = FakeModel::new(TEST_MODEL);
        let q = SearchQuery {
            exclude: &globs(&["web/*"]),
            limit: 1,
            ..query("widget")
        };
        assert_eq!(
            cited(&store.search_with_model(&q, Some(&model)).unwrap()),
            [format!("app@{HEAD}:src/gamma.rs#L1")]
        );
    }

    #[test]
    fn a_query_that_narrows_by_nothing_new_runs_the_statements_it_did() {
        let f = fixture();
        let one = globs(&["src/*"]);
        for q in [
            query("validate"),
            SearchQuery {
                path: &one,
                ..query("validate")
            },
        ] {
            for sql in [
                RANK,
                RANK_BOOSTED,
                RANK_LEGACY,
                RANK_CUT,
                RANK_BOOSTED_CUT,
                RANK_LEGACY_CUT,
            ] {
                assert!(matches!(
                    f.store.narrowed(sql.into(), RANK_PATH, 12, &q),
                    std::borrow::Cow::Borrowed(same) if same == sql
                ));
            }
            assert!(matches!(
                f.store.narrowed(DENSE.into(), DENSE_PATH, 5, &q),
                std::borrow::Cow::Borrowed(DENSE)
            ));
        }
        // Each narrowing is a clause after the statement's own path
        // clause, in every statement, and never a join.
        let several = globs(&["src/*", "web/*"]);
        let q = SearchQuery {
            path: &several,
            exclude: &one,
            no_tests: true,
            ..query("validate")
        };
        for (sql, anchor, first) in [
            (RANK, RANK_PATH, 12),
            (RANK_BOOSTED, RANK_PATH, 12),
            (RANK_LEGACY, RANK_PATH, 12),
            (RANK_CUT, RANK_PATH, 12),
            (RANK_BOOSTED_CUT, RANK_PATH, 12),
            (RANK_LEGACY_CUT, RANK_PATH, 12),
            (DENSE, DENSE_PATH, 5),
        ] {
            let narrowed = f.store.narrowed(sql.into(), anchor, first, &q);
            let clauses = format!(
                "{anchor} AND (d.path GLOB ?{first} OR d.path GLOB ?{}) \
                 AND d.path NOT GLOB ?{} AND coalesce(c.role, d.role) IS NOT 'test'",
                first + 1,
                first + 2
            );
            assert!(narrowed.contains(&clauses), "{narrowed}");
            assert_eq!(narrowed.replace(&clauses, anchor), sql);
        }
    }

    #[test]
    fn a_statement_without_its_path_clause_is_never_run_unnarrowed() {
        let f = fixture();
        let unanchored = "SELECT c.id FROM chunk c JOIN document d ON d.id = c.document_id";
        // Nothing to add: the statement comes back as it is.
        assert_eq!(
            f.store
                .narrowed(unanchored.into(), RANK_PATH, 12, &query("validate")),
            unanchored
        );
        let one = globs(&["src/*"]);
        let several = globs(&["src/*", "web/*"]);
        for q in [
            SearchQuery {
                no_tests: true,
                ..query("validate")
            },
            SearchQuery {
                exclude: &one,
                ..query("validate")
            },
            SearchQuery {
                path: &several,
                ..query("validate")
            },
        ] {
            let narrowed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                f.store
                    .narrowed(unanchored.into(), RANK_PATH, 12, &q)
                    .into_owned()
            }));
            assert!(narrowed.is_err(), "{q:?} ran {narrowed:?}");
        }
    }

    /// `src/validate.rs` with a function and a test of it inside the file,
    /// and `tests/validate.rs`, all saying the same words.
    fn with_tests() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let text = "validate_nonce(token, audience)";
        let in_file_test = ChunkRecord {
            test: true,
            ..chunk("function", (10, 10), text, Some("nonce_is_checked"))
        };
        let docs = [
            file(
                "src/validate.rs",
                "rust",
                false,
                vec![chunk("function", (1, 1), text, Some("check")), in_file_test],
            ),
            file(
                "tests/validate.rs",
                "rust",
                false,
                vec![chunk("function", (1, 1), text, Some("in_a_test_file"))],
            ),
        ];
        for doc in &docs {
            store.write_document(app, doc).unwrap();
        }
        store.set_indexed_at(30).unwrap();
        (dir, store)
    }

    #[test]
    fn no_tests_leaves_out_test_files_and_the_tests_inside_other_files() {
        let (dir, store) = with_tests();
        let symbols = |store: &Store, q: &SearchQuery<'_>| -> Vec<String> {
            let found = store.search_results(q, None).unwrap();
            assert!(!found.path_keeps_no_file);
            found
                .results
                .into_iter()
                .map(|r| r.symbol.unwrap())
                .collect()
        };
        let q = query("validate nonce audience");
        let no_tests = SearchQuery {
            no_tests: true,
            ..q.clone()
        };
        assert_eq!(
            symbols(&store, &q),
            ["check", "nonce_is_checked", "in_a_test_file"]
        );
        assert_eq!(symbols(&store, &no_tests), ["check"]);
        // The kept result scores what it did: nothing about it changed.
        let whole = store.search(&q).unwrap();
        assert_eq!(store.search(&no_tests).unwrap(), whole[..1]);
        // A test asked for by name is still left out.
        let named = SearchQuery {
            no_tests: true,
            ..query("nonce_is_checked")
        };
        assert_eq!(symbols(&store, &named), ["check"]);
        // With the other filters.
        let narrowed = SearchQuery {
            path: &globs(&["src/*", "tests/*"]),
            exclude: &globs(&["nowhere/*"]),
            ..no_tests.clone()
        };
        assert_eq!(symbols(&store, &narrowed), ["check"]);
        // Only tests under the path: files exist there, so the path is
        // not what kept nothing.
        let only_tests = SearchQuery {
            path: &globs(&["tests/*"]),
            ..no_tests.clone()
        };
        assert!(symbols(&store, &only_tests).is_empty());
        drop(store);

        // A file from before chunks had a role marks no test inside a
        // source file, so only the test file is left out.
        let path = dir.path().join("demo.db");
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch(
            "ALTER TABLE chunk DROP COLUMN role;
             ALTER TABLE chunk DROP COLUMN role_weight;
             UPDATE meta SET value = '21' WHERE key = 'schema_version';",
        )
        .unwrap();
        drop(raw);
        let store = Store::open_read_only(&path).unwrap();
        let mut kept = symbols(&store, &no_tests);
        kept.sort();
        assert_eq!(kept, ["check", "nonce_is_checked"]);
    }

    #[test]
    fn no_tests_holds_for_the_dense_ranking() {
        let (_dir, store) = embedded();
        store
            .conn
            .execute_batch(
                "UPDATE document SET role = 'test' WHERE path = 'web/delta.ts';
                 UPDATE chunk SET role = 'test'
                 WHERE document_id = (SELECT id FROM document WHERE path = 'src/gamma.rs');",
            )
            .unwrap();
        let q = SearchQuery {
            no_tests: true,
            ..dense_query("nomatch")
        };
        assert_eq!(
            cited(&store.search(&q).unwrap()),
            [
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2".to_owned(),
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3".to_owned(),
                format!("app@{HEAD}:src/beta.rs#L1"),
            ]
        );
    }

    #[test]
    fn too_many_paths_or_excludes_are_an_error_naming_the_cap() {
        let f = fixture();
        let many = |n: usize| (0..n).map(|i| format!("gen{i}/*")).collect::<Vec<_>>();
        let (most, over) = (many(MAX_PATH_GLOBS), many(MAX_PATH_GLOBS + 1));
        let mut paths = most.clone();
        paths[0] = "src/*".into();
        let at_cap = SearchQuery {
            path: &paths,
            exclude: &most,
            ..query("validate")
        };
        assert_eq!(f.citations(&at_cap).len(), 2);
        let err = f
            .store
            .search(&SearchQuery {
                path: &over,
                ..query("validate")
            })
            .unwrap_err();
        assert_eq!(err.kind(), "bad_path");
        assert_eq!(
            err.to_string(),
            "invalid path glob \"gen32/*\": it is one of 33 paths, and a call takes at most 32; \
             cover several paths with one glob, such as `src/*`"
        );
        let over_excludes = SearchQuery {
            exclude: &over,
            ..query("validate")
        };
        let err = f.store.search(&over_excludes).unwrap_err();
        assert_eq!(
            err.to_string(),
            "invalid path glob \"gen32/*\": it is one of 33 excludes, and a call takes at most \
             32; cover several paths with one glob, such as `*tests/*`"
        );
        let err = f.store.search_with_model(&over_excludes, None).unwrap_err();
        assert_eq!(err.kind(), "bad_path");
        // A brace in any path or exclude, wherever it is in the list.
        for (path, exclude) in [
            (&["src/*", "{a,b}/*"][..], &[][..]),
            (&[][..], &["src/*", "{a,b}/*"][..]),
        ] {
            let err = f
                .store
                .search(&SearchQuery {
                    path: &globs(path),
                    exclude: &globs(exclude),
                    ..query("validate")
                })
                .unwrap_err();
            assert!(
                matches!(&err, Error::BadPath { glob, .. } if glob == "{a,b}/*"),
                "{err:?}"
            );
        }
    }

    #[test]
    fn several_paths_and_excludes_that_keep_no_file_say_so() {
        let f = fixture();
        let at = |text, path: &[&str], exclude: &[&str]| {
            let q = SearchQuery {
                path: &globs(path),
                exclude: &globs(exclude),
                ..query(text)
            };
            f.store.search_results(&q, None).unwrap()
        };
        // No glob of several matches a file.
        assert!(at("validate", &["python/*", "go/*"], &[]).path_keeps_no_file);
        // The excludes leave out all the paths keep, or every file.
        assert!(at("validate", &["src/*", "web/*"], &["*.rs", "*.ts"]).path_keeps_no_file);
        assert!(at("validate", &[], &["*"]).path_keeps_no_file);
        // One glob of several keeps a file that holds no such word.
        for (path, exclude) in [
            (&["python/*", "src/*"][..], &[][..]),
            (&["src/*", "web/*"][..], &["*.rs"][..]),
            (&[][..], &["src/*"][..]),
        ] {
            let absent = at("zzzz", path, exclude);
            assert!(absent.results.is_empty());
            assert!(!absent.path_keeps_no_file, "{path:?} {exclude:?}");
        }
        let hit = at("validate", &["python/*", "src/*"], &["nowhere/*"]);
        assert!(!hit.results.is_empty() && !hit.path_keeps_no_file);
    }

    #[test]
    fn only_keeps_spec_or_code_results() {
        let f = fixture();
        let specs = SearchQuery {
            only: Some(Scope::Spec),
            ..query("validate jti")
        };
        assert_eq!(
            f.citations(&specs),
            ["rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2"]
        );
        let code = SearchQuery {
            only: Some(Scope::Code),
            ..query("validate jti")
        };
        let citations = f.citations(&code);
        assert!(!citations.is_empty());
        assert!(
            citations.iter().all(|c| c.starts_with("app@")),
            "{citations:?}"
        );
    }

    /// A store where short code chunks that repeat `token_type_hint`
    /// outscore the long spec section that defines it once.
    fn buried_spec() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        for i in 0..4 {
            let path = format!("src/c{i}.py");
            let text = "token_type_hint = 'token_type_hint'";
            let doc = file(
                &path,
                "python",
                false,
                vec![chunk("window", (1, 1), text, None)],
            );
            store.write_document(app, &doc).unwrap();
        }
        let defines = "The client MAY pass a token_type_hint parameter. \
            The authorization server looks up the token and revokes it; \
            an unknown hint is ignored and the server searches all types.";
        let doc = file(
            "src/other.py",
            "python",
            false,
            vec![chunk("window", (1, 1), "def unrelated(): pass", None)],
        );
        store.write_document(app, &doc).unwrap();
        let spec_id = store.upsert_source(&spec_source(SHA256, true)).unwrap();
        store.write_document(spec_id, &spec(defines)).unwrap();
        store.set_indexed_at(30).unwrap();
        (dir, store)
    }

    #[test]
    fn results_are_in_one_score_order_across_code_and_specs() {
        let (_dir, store) = buried_spec();
        let results = store.search(&query("token_type_hint")).unwrap();
        assert!(
            results.windows(2).all(|w| w[0].score >= w[1].score),
            "{results:?}"
        );
        // The spec section ranks where its own score puts it: below the
        // four code chunks that repeat the term.
        let spec = results.iter().position(|r| r.role == "spec");
        assert_eq!(spec, Some(4), "{results:?}");
        let specs = SearchQuery {
            only: Some(Scope::Spec),
            ..query("token_type_hint")
        };
        let only = store.search(&specs).unwrap();
        assert_eq!(only.len(), 1, "{only:?}");
        assert_eq!(only[0].role, "spec");
    }

    #[test]
    fn unboosted_rank_does_not_join_symbol_rows() {
        let fixture = fixture();
        let sql = format!("EXPLAIN QUERY PLAN {RANK}");
        let mut stmt = fixture.store.conn.prepare(&sql).unwrap();
        let details: Vec<String> = stmt
            .query_map(
                params![
                    "\"app\"",
                    "\u{1f}",
                    10.0,
                    5.0,
                    1.0,
                    None::<&str>,
                    None::<&str>,
                    10,
                    3.0,
                    None::<bool>
                ],
                |row| row.get(3),
            )
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            !details.iter().any(|line| line.contains("sym")),
            "unboosted ranking must not probe symbols: {details:?}"
        );
    }

    #[test]
    fn boosted_rank_materializes_matching_symbol_ids_without_per_hit_join() {
        let fixture = fixture();
        let sql = format!("EXPLAIN QUERY PLAN {RANK_BOOSTED}");
        let mut stmt = fixture.store.conn.prepare(&sql).unwrap();
        let details: Vec<String> = stmt
            .query_map(
                params![
                    "\"validate\"",
                    "[\"validate\"]",
                    10.0,
                    5.0,
                    1.0,
                    None::<&str>,
                    None::<&str>,
                    10,
                    3.0,
                    None::<bool>
                ],
                |row| row.get(3),
            )
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            !details.iter().any(|line| line.contains("SEARCH sym USING")),
            "boosted ranking must not join symbols per candidate: {details:?}"
        );
        assert!(
            details.iter().any(|line| line.contains("symbol_name_key")),
            "{details:?}"
        );
    }

    #[test]
    fn unboosted_rank_matches_the_original_scores_order_and_filters() {
        let fixture = fixture();
        let cases = [
            query("validate"),
            SearchQuery {
                limit: 1,
                ..query("validate")
            },
            SearchQuery {
                language: Some("rust"),
                ..query("validate")
            },
            SearchQuery {
                path: &["web/*".to_owned()],
                ..query("validate")
            },
            SearchQuery {
                only: Some(Scope::Code),
                ..query("validate token")
            },
            SearchQuery {
                only: Some(Scope::Spec),
                ..query("jti")
            },
            query("nothingmatches"),
        ];
        for q in cases {
            let fts = fts_query(q.text).unwrap();
            let run = |sql| {
                let mut statement = fixture.store.conn.prepare(sql).unwrap();
                let rows = statement
                    .query_map(
                        params![
                            fts,
                            "\u{1f}",
                            10.0,
                            5.0,
                            1.0,
                            q.language,
                            single_path(q.path),
                            q.limit,
                            NAME_BOOST,
                            q.only.map(|s| s == Scope::Spec)
                        ],
                        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?.to_bits())),
                    )
                    .unwrap();
                rows.collect::<rusqlite::Result<Vec<_>>>().unwrap()
            };
            assert_eq!(run(RANK), run(ORIGINAL_RANK), "query {q:?}");
        }
    }

    #[test]
    fn boosted_rank_matches_the_original_scores_order_and_filters() {
        let fixture = fixture();
        let cases = [
            query("validate"),
            SearchQuery {
                limit: 1,
                ..query("validate")
            },
            SearchQuery {
                language: Some("rust"),
                ..query("validate")
            },
            SearchQuery {
                path: &["web/*".to_owned()],
                ..query("validate")
            },
            SearchQuery {
                only: Some(Scope::Code),
                ..query("validate token")
            },
            SearchQuery {
                only: Some(Scope::Spec),
                ..query("jti")
            },
        ];
        for q in cases {
            let fts = fts_query(q.text).unwrap();
            let names = fixture.store.boosted_names(q.text).unwrap();
            let json = serde_json::to_string(&names).unwrap();
            let mut legacy = String::from("\u{1f}");
            for name in &names {
                legacy.push_str(name);
                legacy.push('\u{1f}');
            }
            let run = |sql, bound_names: &str| {
                let mut statement = fixture.store.conn.prepare(sql).unwrap();
                let rows = statement
                    .query_map(
                        params![
                            fts,
                            bound_names,
                            10.0,
                            5.0,
                            1.0,
                            q.language,
                            single_path(q.path),
                            q.limit,
                            NAME_BOOST,
                            q.only.map(|s| s == Scope::Spec)
                        ],
                        |row| Ok((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?.to_bits())),
                    )
                    .unwrap();
                rows.collect::<rusqlite::Result<Vec<_>>>().unwrap()
            };
            assert_eq!(
                run(RANK_BOOSTED, &json),
                run(ORIGINAL_RANK, &legacy),
                "query {q:?}"
            );
        }
    }

    /// Runs a phase 1 statement for `q` with the names bound as `?2` and,
    /// for a `_CUT` statement, the candidates `cut` as `?11`: each result's
    /// chunk ID and the bits of its score.
    fn rank_rows(
        store: &Store,
        sql: &str,
        q: &SearchQuery<'_>,
        bound_names: &str,
        cut: Option<&[i64]>,
    ) -> Vec<(i64, u64)> {
        let fts = fts_query(q.text).unwrap();
        let mut statement = store.conn.prepare(sql).unwrap();
        let mut bound: Vec<Box<dyn rusqlite::ToSql>> = vec![
            Box::new(fts),
            Box::new(bound_names.to_owned()),
            Box::new(10.0),
            Box::new(5.0),
            Box::new(1.0),
            Box::new(q.language.map(str::to_owned)),
            Box::new(single_path(q.path).map(str::to_owned)),
            Box::new(q.limit),
            Box::new(NAME_BOOST),
            Box::new(q.only.map(|s| s == Scope::Spec)),
        ];
        if let Some(cut) = cut {
            bound.push(Box::new(serde_json::to_string(cut).unwrap()));
        }
        let rows = statement
            .query_map(rusqlite::params_from_iter(bound.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, f64>(1)?.to_bits()))
            })
            .unwrap();
        rows.collect::<rusqlite::Result<Vec<_>>>().unwrap()
    }

    /// Every chunk ID `chunk_fts` matches for `text`.
    fn matching_rowids(store: &Store, text: &str) -> Vec<i64> {
        let fts = fts_query(text).unwrap();
        let mut stmt = store
            .conn
            .prepare("SELECT rowid FROM chunk_fts WHERE chunk_fts MATCH ?1")
            .unwrap();
        stmt.query_map([fts], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    /// The names bound as `?2` for `sql`: a JSON array for the boosted
    /// statements, the U+001F-separated list for the legacy ones.
    fn bound_names_for(sql: &str, names: &[String]) -> String {
        if sql == RANK_BOOSTED || sql == RANK_BOOSTED_CUT {
            serde_json::to_string(names).unwrap()
        } else {
            let mut joined = String::from("\u{1f}");
            for name in names {
                joined.push_str(name);
                joined.push('\u{1f}');
            }
            joined
        }
    }

    #[test]
    fn restricted_rank_matches_full_rank_on_its_candidates() {
        let f = fixture();
        let cases = [
            query("validate"),
            SearchQuery {
                limit: 1,
                ..query("validate token")
            },
            SearchQuery {
                path: &["web/*".to_owned()],
                ..query("validate")
            },
            SearchQuery {
                only: Some(Scope::Spec),
                ..query("jti")
            },
            query("nothingmatches"),
        ];
        for q in cases {
            let names = f.store.boosted_names(q.text).unwrap();
            let every = matching_rowids(&f.store, q.text);
            for (full, cut) in [
                (RANK, RANK_CUT),
                (RANK_BOOSTED, RANK_BOOSTED_CUT),
                (RANK_LEGACY, RANK_LEGACY_CUT),
            ] {
                let bound = bound_names_for(full, &names);
                assert_eq!(
                    rank_rows(&f.store, cut, &q, &bound, Some(&every)),
                    rank_rows(&f.store, full, &q, &bound, None),
                    "query {q:?}"
                );
            }
        }
    }

    #[test]
    fn restricted_rank_keeps_only_its_candidates() {
        let f = fixture();
        let q = query("validate");
        let every = rank_rows(&f.store, RANK, &q, "", None);
        assert!(every.len() > 2, "{every:?}");
        let some: Vec<i64> = every.iter().skip(1).map(|&(id, _)| id).collect();
        let restricted = rank_rows(&f.store, RANK_CUT, &q, "", Some(&some));
        assert_eq!(restricted, every[1..]);
    }

    #[test]
    fn restricted_rank_looks_up_rowids() {
        let f = fixture();
        for sql in [RANK_CUT, RANK_BOOSTED_CUT, RANK_LEGACY_CUT] {
            let plan: Vec<String> = f
                .store
                .conn
                .prepare(&format!("EXPLAIN QUERY PLAN {sql}"))
                .unwrap()
                .query_map(
                    params![
                        "\"validate\"",
                        "[\"validate\"]",
                        10.0,
                        5.0,
                        1.0,
                        None::<&str>,
                        None::<&str>,
                        10,
                        3.0,
                        None::<bool>,
                        "[1, 2]"
                    ],
                    |row| row.get(3),
                )
                .unwrap()
                .collect::<rusqlite::Result<_>>()
                .unwrap();
            // FTS5 walks the match once and the IN test drops a match
            // before its chunk row is read: each table behind the match is
            // looked up by ID, never scanned.
            assert!(
                plan.iter().any(|step| step.contains("json_each")),
                "{sql}: {plan:?}"
            );
            // FTS5's index string starts `=` when it takes a rowid
            // constraint: it then looks each candidate up in the match's
            // doclists, rereading them once per candidate.
            let fts: Vec<&String> = plan
                .iter()
                .filter(|step| step.starts_with("SCAN chunk_fts"))
                .collect();
            assert!(
                !fts.is_empty() && fts.iter().all(|step| !step.contains(":=")),
                "{sql}: {plan:?}"
            );
            for table in ["c", "d", "s", "sym"] {
                assert!(
                    plan.iter().all(|step| {
                        let scanned = format!("SCAN {table}");
                        step != &scanned && !step.starts_with(&format!("{scanned} "))
                    }),
                    "{sql}: {plan:?}"
                );
            }
        }
    }

    #[test]
    fn precut_returns_the_best_raw_scores() {
        let f = fixture();
        let fts = fts_query("validate token").unwrap();
        let precut = |n: u32| -> Vec<(i64, f64)> {
            let mut stmt = f.store.conn.prepare(PRECUT).unwrap();
            stmt.query_map(params![fts, 10.0, 5.0, 1.0, n], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
        };
        let every = precut(100);
        assert_eq!(
            every.len(),
            matching_rowids(&f.store, "validate token").len()
        );
        assert!(every.windows(2).all(|w| w[0].1 >= w[1].1), "{every:?}");
        assert!(every.iter().all(|&(_, raw)| raw > 0.0), "{every:?}");
        assert_eq!(precut(2), every[..2]);
    }

    #[test]
    fn boosted_chunks_are_the_chunks_of_the_named_symbols() {
        let f = fixture();
        let mut stmt = f.store.conn.prepare(BOOSTED_CHUNKS).unwrap();
        let ids: Vec<i64> = stmt
            .query_map(["[\"validate\", \"checks\"]"], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let mut symbols: Vec<String> = ids
            .iter()
            .map(|&id| {
                f.store
                    .conn
                    .query_row(
                        "SELECT sym.display_name FROM chunk c
                         JOIN symbol sym ON sym.id = c.symbol_id WHERE c.id = ?1",
                        [id],
                        |row| row.get(0),
                    )
                    .unwrap()
            })
            .collect();
        symbols.sort();
        assert_eq!(symbols, ["checks", "validate"]);
    }

    #[test]
    fn boost_keys_cover_every_legacy_match() {
        let names: Vec<String> = ["foo", "bar", "foobar"].map(String::from).into();
        let mut keys = boost_keys(&names);
        keys.sort();
        let mut expected = vec![
            "foo",
            "bar",
            "foobar",
            "foo\u{1f}bar",
            "bar\u{1f}foobar",
            "foo\u{1f}bar\u{1f}foobar",
        ];
        expected.sort_unstable();
        assert_eq!(keys, expected);
        // Each key is one the legacy `instr` test matches, and a key the
        // test matches that is not listed would have to start or end
        // inside a name.
        let haystack = format!("\u{1f}{}\u{1f}", names.join("\u{1f}"));
        for key in &keys {
            assert!(haystack.contains(&format!("\u{1f}{key}\u{1f}")), "{key:?}");
        }
        assert!(boost_keys(&[]).is_empty());
    }

    /// Phase 1 for `q` with a pre-cut of `precut`, checked against the full
    /// statement: the same IDs and score bits in the same order. Returns how
    /// the pre-cut answered.
    fn assert_precut_ranks_as_full(store: &Store, q: &SearchQuery<'_>, precut: u32) -> Phase1 {
        assert_precuts_rank_as_full(store, q, &[precut])[0]
    }

    /// [`assert_precut_ranks_as_full`] for each of `precuts`, scoring every
    /// match once.
    fn assert_precuts_rank_as_full(
        store: &Store,
        q: &SearchQuery<'_>,
        precuts: &[u32],
    ) -> Vec<Phase1> {
        let fts = fts_query(q.text).unwrap();
        let names = store.boosted_names(q.text).unwrap();
        let bits = |rows: Vec<(i64, f64)>| -> Vec<(i64, u64)> {
            rows.into_iter().map(|(id, s)| (id, s.to_bits())).collect()
        };
        let (full, how, more) = store.rank(&fts, &names, q, None).unwrap();
        assert_eq!(how, Phase1::Full);
        // `more` is set exactly when a larger limit returns more rows.
        let every = SearchQuery {
            limit: 1_000_000,
            ..q.clone()
        };
        let (all, _, all_more) = store.rank(&fts, &names, &every, None).unwrap();
        assert!(!all_more, "query {q:?}");
        assert_eq!(more, all.len() > q.limit as usize, "query {q:?}");
        let full = bits(full);
        // The rows are the first of the rows a larger limit returns.
        let prefix: Vec<(i64, f64)> = all.into_iter().take(q.limit as usize).collect();
        assert_eq!(full, bits(prefix), "query {q:?}");
        precuts
            .iter()
            .map(|&precut| {
                let (cut, how, cut_more) = store.rank(&fts, &names, q, Some(precut)).unwrap();
                assert_eq!(bits(cut), full, "query {q:?}, pre-cut {precut}");
                assert_eq!(cut_more, more, "query {q:?}, pre-cut {precut}");
                how
            })
            .collect()
    }

    #[test]
    fn precut_of_one_falls_back_or_proves() {
        let f = fixture();
        let texts = [
            "validate",
            "validate token",
            "jti",
            "token",
            "app",
            "unique",
            "checks validate",
            "nothingmatches",
        ];
        for text in texts {
            for limit in [1, 2, 3, 10] {
                let cases = [
                    SearchQuery {
                        limit,
                        ..query(text)
                    },
                    SearchQuery {
                        limit,
                        language: Some("rust"),
                        ..query(text)
                    },
                    SearchQuery {
                        limit,
                        path: &["web/*".to_owned()],
                        ..query(text)
                    },
                    SearchQuery {
                        limit,
                        only: Some(Scope::Spec),
                        ..query(text)
                    },
                    SearchQuery {
                        limit,
                        only: Some(Scope::Code),
                        ..query(text)
                    },
                ];
                for q in cases {
                    for precut in 1..=6 {
                        assert_precut_ranks_as_full(&f.store, &q, precut);
                    }
                }
            }
        }
        // The search itself answers as the full statement does.
        let q = query("validate token");
        let fts = fts_query(q.text).unwrap();
        let names = f.store.boosted_names(q.text).unwrap();
        assert_eq!(
            f.store.search(&q).unwrap(),
            f.store.ranked_with(&fts, &names, &q, None).unwrap().results
        );
    }

    #[test]
    fn only_an_unfiltered_search_precuts() {
        let q = SearchQuery {
            limit: 3,
            ..query("token")
        };
        assert_eq!(precut_size(&q), Some(3 * PRECUT_FACTOR));
        let filtered = [
            SearchQuery {
                language: Some("rust"),
                ..q.clone()
            },
            SearchQuery {
                path: &["web/*".to_owned()],
                ..q.clone()
            },
            SearchQuery {
                only: Some(Scope::Code),
                ..q.clone()
            },
            SearchQuery {
                path: &["web/*".to_owned(), "src/*".to_owned()],
                ..q.clone()
            },
            SearchQuery {
                exclude: &["web/*".to_owned()],
                ..q.clone()
            },
            SearchQuery {
                no_tests: true,
                ..q.clone()
            },
        ];
        for q in filtered {
            assert_eq!(precut_size(&q), None, "{q:?}");
        }
    }

    #[test]
    fn a_boosted_chunk_outside_the_cut_still_wins() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let long = format!("fn frobnicate() {{ {} }}", "let x = y + z; ".repeat(40));
        let paths: Vec<String> = (0..6).map(|i| format!("src/use{i}.rs")).collect();
        for path in &paths {
            let used = chunk("function", (1, 1), "frobnicate frobnicate", None);
            store
                .write_document(app, &file(path, "rust", false, vec![used]))
                .unwrap();
        }
        let definition = chunk("function", (1, 3), &long, Some("frobnicate"));
        store
            .write_document(app, &file("src/frob.rs", "rust", false, vec![definition]))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        // The definition's BM25 score alone is the lowest of the matches.
        let fts = fts_query("frobnicate").unwrap();
        let mut stmt = store.conn.prepare(PRECUT).unwrap();
        let precut: Vec<i64> = stmt
            .query_map(params![fts, 10.0, 5.0, 1.0, 100], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        drop(stmt);
        let q = SearchQuery {
            limit: 1,
            ..query("frobnicate")
        };
        let names = store.boosted_names(q.text).unwrap();
        let (full, _, _) = store.rank(&fts, &names, &q, None).unwrap();
        assert_eq!(precut.last(), Some(&full[0].0), "{precut:?} {full:?}");
        let how = assert_precut_ranks_as_full(&store, &q, 1);
        assert_eq!(how, Phase1::Proved);
        let results = store.search(&q).unwrap();
        assert_eq!(results[0].symbol.as_deref(), Some("frobnicate"));
    }

    #[test]
    fn a_search_without_a_match_scores_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let definition = chunk("function", (1, 1), "fn frobnicate() {}", Some("frobnicate"));
        store
            .write_document(app, &file("src/frob.rs", "rust", false, vec![definition]))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        let q = query("nothingmatches");
        let how = assert_precut_ranks_as_full(&store, &q, 20);
        assert_eq!(how, Phase1::Empty);
        assert!(store.search(&q).unwrap().is_empty());
    }

    #[test]
    fn too_many_boosted_names_skip_the_precut() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let names: Vec<String> = (0..=MAX_PRECUT_NAMES).map(|i| format!("frob{i}")).collect();
        for name in &names {
            let text = format!("fn {name}() {{}}");
            let path = format!("src/{name}.rs");
            let definition = chunk("function", (1, 1), &text, Some(name));
            store
                .write_document(app, &file(&path, "rust", false, vec![definition]))
                .unwrap();
        }
        store.set_indexed_at(30).unwrap();
        let text = names.join(" ");
        let q = SearchQuery {
            limit: 1,
            ..query(&text)
        };
        assert_eq!(
            store.boosted_names(q.text).unwrap().len(),
            MAX_PRECUT_NAMES + 1
        );
        // A pre-cut of 1 leaves matches out, so without the cap it would
        // look up the boosted chunks; with it the full statement runs.
        assert_eq!(assert_precut_ranks_as_full(&store, &q, 1), Phase1::Full);
        // At the cap, the pre-cut still runs and answers.
        let text = names[..MAX_PRECUT_NAMES].join(" ");
        let q = SearchQuery {
            limit: names.len() as u32,
            ..query(&text)
        };
        assert_eq!(
            assert_precut_ranks_as_full(&store, &q, 20),
            Phase1::Complete
        );
    }

    #[test]
    fn tied_raw_scores_at_the_cut_fall_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let paths: Vec<String> = (0..5).map(|i| format!("src/same{i}.rs")).collect();
        for path in paths.iter().rev() {
            let same = chunk("function", (1, 1), "quux appears here", None);
            store
                .write_document(app, &file(path, "rust", false, vec![same]))
                .unwrap();
        }
        store.set_indexed_at(30).unwrap();
        for limit in 1..=4 {
            let q = SearchQuery {
                limit,
                ..query("quux")
            };
            for precut in limit..5 {
                let how = assert_precut_ranks_as_full(&store, &q, precut);
                assert_eq!(how, Phase1::Full, "limit {limit}, pre-cut {precut}");
            }
            assert_eq!(assert_precut_ranks_as_full(&store, &q, 6), Phase1::Complete);
        }
    }

    #[test]
    fn old_versions_in_the_cut_fall_back() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let shas: Vec<String> = (0..4).map(|i| format!("{i}").repeat(64)).collect();
        for sha in &shas {
            let old = store.upsert_source(&spec_source(sha, false)).unwrap();
            store
                .write_document(old, &spec("jti jti jti MUST"))
                .unwrap();
        }
        let current = store.upsert_source(&spec_source(SHA256, true)).unwrap();
        store
            .write_document(current, &spec("The jti MUST be unique among all proofs."))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        let q = SearchQuery {
            limit: 1,
            ..query("jti")
        };
        for precut in 1..=4 {
            let how = assert_precut_ranks_as_full(&store, &q, precut);
            assert_eq!(how, Phase1::Full, "pre-cut {precut}");
        }
        assert_eq!(assert_precut_ranks_as_full(&store, &q, 6), Phase1::Complete);
    }

    /// A small linear congruential generator: deterministic, so a failing
    /// corpus is the same on every run.
    struct Lcg(u64);

    impl Lcg {
        fn below(&mut self, n: usize) -> usize {
            self.0 = self
                .0
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((self.0 >> 33) % n as u64) as usize
        }
    }

    #[test]
    fn random_corpora_rank_as_the_full_query() {
        const WORDS: [&str; 40] = [
            "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota", "kappa",
            "lambda", "mu", "nu", "xi", "omicron", "pi", "rho", "sigma", "tau", "upsilon", "phi",
            "chi", "psi", "omega", "parse", "token", "render", "cache", "index", "query", "fetch",
            "store", "frame", "event", "queue", "batch", "field", "value", "scope", "graph",
        ];
        const DIRS: [&str; 5] = ["src", "tests", "examples", "docs", "lib"];
        let mut rng = Lcg(342);
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let sources = [
            store.upsert_source(&code_source("app")).unwrap(),
            store.upsert_source(&code_source("lib")).unwrap(),
        ];
        let mut docs = Vec::new();
        for i in 0..300 {
            let len = 1 + rng.below(30);
            let text: Vec<&str> = (0..len).map(|_| WORDS[rng.below(WORDS.len())]).collect();
            let symbol = match rng.below(3) {
                0 => None,
                1 => Some(WORDS[rng.below(WORDS.len())].to_owned()),
                _ => Some(format!(
                    "{}_{}",
                    WORDS[rng.below(WORDS.len())],
                    WORDS[rng.below(WORDS.len())]
                )),
            };
            let path = format!("{}/f{i}.rs", DIRS[rng.below(DIRS.len())]);
            docs.push((rng.below(2), path, text.join(" "), symbol));
        }
        for (i, (source, path, text, symbol)) in docs.iter().enumerate() {
            let mut c = chunk("function", (1, 2), text, None);
            c.symbol = symbol.as_deref().map(|name| SymbolRecord {
                id: format!("codecite . app . f{i}/{name}()."),
                display_name: name,
                kind: "function",
            });
            store
                .write_document(sources[*source], &file(path, "rust", false, vec![c]))
                .unwrap();
        }
        store.set_indexed_at(30).unwrap();
        let mut proved = 0;
        let mut fell_back = 0;
        for _ in 0..100 {
            let words: Vec<&str> = (0..1 + rng.below(3))
                .map(|_| WORDS[rng.below(WORDS.len())])
                .collect();
            let text = words.join(" ");
            let path = [vec![], vec!["src/*".to_owned()], vec!["tests/*".to_owned()]][rng.below(3)]
                .clone();
            for limit in [1, 5, 10] {
                let q = SearchQuery {
                    limit,
                    path: &path,
                    ..query(&text)
                };
                for how in assert_precuts_rank_as_full(&store, &q, &[1, 2, 3, 5, 8, 13, 21, 40]) {
                    match how {
                        Phase1::Proved => proved += 1,
                        Phase1::Full => fell_back += 1,
                        Phase1::Complete | Phase1::Empty | Phase1::Rare => {}
                    }
                }
            }
        }
        // Both answers are exercised.
        assert!(proved > 50 && fell_back > 50, "{proved} {fell_back}");
    }

    /// A corpus in `src/` of 800 chunks of other words, 200 that hold
    /// `common` and five that also hold `scarce`, and what the test writes
    /// after them.
    fn common_and_scarce(dir: &Path, more: &[(&str, &str, Option<&str>)]) -> Store {
        let mut store = Store::open_read_write(&dir.join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let other = (1..=800)
            .map(|line| chunk("function", (line, line), "other words here", None))
            .collect();
        store
            .write_document(app, &file("src/other.rs", "rust", false, other))
            .unwrap();
        let mut write = |path: &str, text: &str, symbol: Option<&str>| {
            let c = chunk("function", (1, 1), text, symbol);
            store
                .write_document(app, &file(path, "rust", false, vec![c]))
                .unwrap();
        };
        for i in 0..200 {
            write(&format!("src/c{i}.rs"), "common words here", None);
        }
        for i in 0..5 {
            write(&format!("src/s{i}.rs"), "common scarce words", None);
        }
        for &(path, text, symbol) in more {
            write(path, text, symbol);
        }
        store.set_indexed_at(30).unwrap();
        store
    }

    #[test]
    fn matches_of_a_common_term_alone_go_unscored() {
        let dir = tempfile::tempdir().unwrap();
        let store = common_and_scarce(dir.path(), &[]);
        let q = |text, limit| SearchQuery {
            limit,
            ..query(text)
        };
        for limit in 1..=4 {
            let how = assert_precut_ranks_as_full(&store, &q("common scarce", limit), 20);
            assert_eq!(how, Phase1::Rare, "limit {limit}");
        }
        // The rarer term's chunks don't fill the list, one term has no
        // rarer one beside it, and a pre-cut that holds every match is
        // cheaper.
        for (text, limit, precut, expected) in [
            ("common scarce", 5, 20, Phase1::Proved),
            ("scarce", 1, 2, Phase1::Full),
            ("common", 1, 20, Phase1::Full),
            ("common absent", 1, 20, Phase1::Full),
            ("common scarce", 1, 500, Phase1::Complete),
            ("common scarce a b c d e f g", 1, 20, Phase1::Proved),
        ] {
            let how = assert_precut_ranks_as_full(&store, &q(text, limit), precut);
            assert_eq!(how, expected, "{text}, limit {limit}, pre-cut {precut}");
        }
    }

    #[test]
    fn a_boosted_chunk_without_the_rarer_term_still_wins() {
        let dir = tempfile::tempdir().unwrap();
        // `common` names this definition, which holds no `scarce`. Its
        // role is source; the chunks with `scarce` are tests.
        let mut more = vec![("src/def.rs", "common common common", Some("common"))];
        let tests: Vec<String> = (0..5).map(|i| format!("tests/t{i}.rs")).collect();
        more.extend(tests.iter().map(|path| (path.as_str(), "scarce", None)));
        let store = common_and_scarce(dir.path(), &more);
        let q = SearchQuery {
            limit: 6,
            ..query("common scarce")
        };
        assert_eq!(store.boosted_names(q.text).unwrap(), ["common"]);
        let how = assert_precut_ranks_as_full(&store, &q, 20);
        assert_eq!(how, Phase1::Rare);
        let cited: Vec<String> = store
            .search(&q)
            .unwrap()
            .into_iter()
            .map(|r| r.citation)
            .collect();
        assert!(cited.iter().any(|c| c.contains("src/def.rs")), "{cited:?}");
    }

    #[test]
    fn random_corpora_with_common_and_rare_words_rank_as_the_full_query() {
        const DIRS: [&str; 5] = ["src", "tests", "examples", "docs", "lib"];
        let mut rng = Lcg(490);
        // Word `w` is in about one chunk of `w + 1`: a few common words and
        // a long tail of rare ones, as in code.
        let word = |rng: &mut Lcg| format!("w{}", 60 / (1 + rng.below(60)) - 1);
        let (mut rare, mut other) = (0, 0);
        for _ in 0..4 {
            let dir = tempfile::tempdir().unwrap();
            let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
            let app = store.upsert_source(&code_source("app")).unwrap();
            for i in 0..500 {
                let words: Vec<String> = (0..1 + rng.below(12)).map(|_| word(&mut rng)).collect();
                let symbol = (rng.below(3) == 0).then(|| word(&mut rng));
                // Some paths repeat, so chunk IDs outrun the rows.
                let path = format!("{}/f{}.rs", DIRS[rng.below(DIRS.len())], rng.below(400));
                let mut c = chunk("function", (1, 2), "", None);
                let text = words.join(" ");
                c.text = &text;
                c.symbol = symbol.as_deref().map(|name| SymbolRecord {
                    id: format!("codecite . app . f{i}/{name}()."),
                    display_name: name,
                    kind: "function",
                });
                store
                    .write_document(app, &file(&path, "rust", false, vec![c]))
                    .unwrap();
            }
            store.set_indexed_at(30).unwrap();
            for _ in 0..100 {
                let words: Vec<String> = (0..2 + rng.below(4)).map(|_| word(&mut rng)).collect();
                let text = words.join(" ");
                for limit in [1, 3, 10] {
                    let q = SearchQuery {
                        limit,
                        ..query(&text)
                    };
                    match assert_precut_ranks_as_full(&store, &q, 20) {
                        Phase1::Rare => rare += 1,
                        _ => other += 1,
                    }
                }
            }
        }
        // Both answers are exercised.
        assert!(rare > 100 && other > 100, "{rare} {other}");
    }

    #[test]
    fn multi_name_search_keeps_the_original_separator_matching_semantics() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        for (i, name) in ["foo", "bar", "foo\u{1f}bar"].into_iter().enumerate() {
            let path = format!("src/s{i}.rs");
            let mut definition = chunk("function", (1, 1), "foo bar", None);
            definition.symbol = Some(SymbolRecord {
                id: format!("codecite . app . s{i}()."),
                display_name: name,
                kind: "function",
            });
            store
                .write_document(app, &file(&path, "rust", false, vec![definition]))
                .unwrap();
        }
        store.set_indexed_at(30).unwrap();
        let q = query("foo bar");
        let actual = store.search(&q).unwrap();
        let fts = fts_query(q.text).unwrap();
        let mut legacy_names = String::from("\u{1f}");
        for name in store.boosted_names(q.text).unwrap() {
            legacy_names.push_str(&name);
            legacy_names.push('\u{1f}');
        }
        let mut stmt = store.conn.prepare(ORIGINAL_RANK).unwrap();
        let ranks: Vec<(i64, f64)> = stmt
            .query_map(
                params![
                    fts,
                    legacy_names,
                    10.0,
                    5.0,
                    1.0,
                    None::<&str>,
                    None::<&str>,
                    10,
                    NAME_BOOST,
                    None::<bool>
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        let expected: Vec<SearchResult> = ranks
            .into_iter()
            .map(|(id, score)| store.ranked_result(id, score).unwrap())
            .collect();
        assert_eq!(actual, expected);
    }

    #[test]
    fn query_names_are_each_word_and_all_of_them() {
        assert_eq!(query_names("validate"), ["validate"]);
        assert_eq!(
            query_names("Token-Validation  middleware!"),
            ["tokenvalidation", "middleware", "tokenvalidationmiddleware"]
        );
        assert!(query_names("--").is_empty());
        assert_eq!(query_names("foo bar foo"), ["foo", "bar", "foobarfoo"]);
    }

    #[test]
    fn a_name_many_helpers_share_is_not_boosted() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        // Four test helpers named `app`, and the source that says it most.
        for i in 0..4 {
            let path = format!("src/h{i}.py");
            let name = format!("codecite . app . h{i}/app().");
            let mut helper = chunk("function", (1, 1), "def app(): return 1", None);
            helper.symbol = Some(SymbolRecord {
                id: name,
                display_name: "app",
                kind: "function",
            });
            store
                .write_document(app, &file(&path, "python", false, vec![helper]))
                .unwrap();
        }
        let mut create = chunk("function", (1, 1), "def create(): return App()", None);
        create.symbol = Some(SymbolRecord {
            id: "codecite . app . main/create().".into(),
            display_name: "create",
            kind: "function",
        });
        store
            .write_document(app, &file("src/main.py", "python", false, vec![create]))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        // `search` registers the name function `boosted_names` needs.
        store.search(&query("app")).unwrap();
        assert_eq!(store.boosted_names("app create").unwrap(), ["create"]);
    }

    #[test]
    fn java_constructors_count_with_their_enclosing_class_for_name_boosts() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let mut class = chunk("class", (1, 20), "class Widget {}", None);
        class.symbol = Some(SymbolRecord {
            id: "codecite . app . Widget.java/Widget#".into(),
            display_name: "Widget",
            kind: "class",
        });
        let mut chunks = vec![class];
        for (i, line) in [2, 4, 6].into_iter().enumerate() {
            let mut constructor = chunk("function", (line, line), "Widget() {}", None);
            constructor.symbol = Some(SymbolRecord {
                id: format!("codecite . app . Widget.java/Widget#Widget(+{i})."),
                display_name: "Widget",
                kind: "method",
            });
            chunks.push(constructor);
        }
        store
            .write_document(app, &file("Widget.java", "java", false, chunks))
            .unwrap();
        assert_eq!(store.boosted_names("Widget").unwrap(), ["widget"]);
    }

    #[test]
    fn same_name_methods_count_with_their_class_in_any_language() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let mut class = chunk("class", (1, 20), "class Widget {}", None);
        class.symbol = Some(SymbolRecord {
            id: "codecite . app . Widget.cs/Widget#".into(),
            display_name: "Widget",
            kind: "class",
        });
        let mut chunks = vec![class];
        for (i, line) in [2, 4, 6].into_iter().enumerate() {
            let mut constructor = chunk("function", (line, line), "Widget() {}", None);
            constructor.symbol = Some(SymbolRecord {
                id: format!("codecite . app . Widget.cs/Widget#Widget(+{i})."),
                display_name: "Widget",
                kind: "method",
            });
            chunks.push(constructor);
        }
        store
            .write_document(app, &file("Widget.cs", "csharp", false, chunks))
            .unwrap();
        assert_eq!(store.boosted_names("Widget").unwrap(), ["widget"]);
    }

    #[test]
    fn distinct_java_classes_still_count_separately_for_name_boosts() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        for i in 0..4 {
            let path = format!("p{i}/Widget.java");
            let mut class = chunk("class", (1, 1), "class Widget {}", None);
            class.symbol = Some(SymbolRecord {
                id: format!("codecite . app . p{i}/Widget.java/Widget#"),
                display_name: "Widget",
                kind: "class",
            });
            store
                .write_document(app, &file(&path, "java", false, vec![class]))
                .unwrap();
        }
        assert!(store.boosted_names("Widget").unwrap().is_empty());
    }

    /// A corpus with a repository README split at its headings and a
    /// fetched page that is not a spec, stored with its text, next to the
    /// spec fixture.
    fn documents() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let readme = ChunkRecord {
            anchor: Some("install"),
            title: Some("Install"),
            ..chunk(
                "section",
                (4, 7),
                "## Install\nRun cargo install widget.",
                None,
            )
        };
        store
            .write_document(app, &file("README.md", "markdown", false, vec![readme]))
            .unwrap();
        let page_text = "# Notes\n\n## Rollout\nShip the widget behind a flag.\n";
        let rollout = ChunkRecord {
            anchor: Some("rollout"),
            title: Some("Rollout"),
            ..chunk(
                "section",
                (3, 4),
                "## Rollout\nShip the widget behind a flag.",
                None,
            )
        };
        let notes = store
            .upsert_source(&SourceRecord {
                name: "notes",
                ..spec_source(SHA256, true)
            })
            .unwrap();
        let page = DocumentRecord {
            path: "notes",
            language: Some("markdown"),
            text: Some(page_text),
            ..file("notes", "markdown", false, vec![rollout])
        };
        store.write_document(notes, &page).unwrap();
        let rfc = store
            .upsert_source(&spec_source(&"b".repeat(64), true))
            .unwrap();
        store
            .write_document(rfc, &spec("The widget MUST be unique."))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        drop(store);
        let store = Store::open_read_only(&dir.path().join("demo.db")).unwrap();
        (dir, store)
    }

    #[test]
    fn snippets_come_from_the_text_each_document_kept() {
        // A code file and a generic page keep their text in
        // `document_text` and their chunks store none, so the snippet is
        // cut from that table; a spec keeps none and its chunks' own text
        // is the snippet.
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let code_text = "use std::io;\nfn gadget_widget() {}\n";
        let code = DocumentRecord {
            text: Some(code_text),
            ..file(
                "src/gadget.rs",
                "rust",
                false,
                vec![chunk(
                    "function",
                    (2, 2),
                    "fn gadget_widget() {}",
                    Some("gadget_widget"),
                )],
            )
        };
        store.write_document(app, &code).unwrap();
        let notes = store
            .upsert_source(&SourceRecord {
                name: "notes",
                ..spec_source(SHA256, true)
            })
            .unwrap();
        let page = DocumentRecord {
            text: Some("# Notes\n\n## Rollout\nShip the widget behind a flag.\n"),
            ..file(
                "notes",
                "markdown",
                false,
                vec![chunk(
                    "section",
                    (3, 4),
                    "## Rollout\nShip the widget behind a flag.",
                    None,
                )],
            )
        };
        store.write_document(notes, &page).unwrap();
        let rfc = store
            .upsert_source(&spec_source(&"b".repeat(64), true))
            .unwrap();
        store
            .write_document(rfc, &spec("The widget MUST be unique."))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        let stored: i64 = store
            .conn
            .query_row(
                "SELECT count(*) FROM chunk WHERE text IS NOT NULL AND kind != 'step'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        // Only the spec's section stores its own text (its step matches).
        assert_eq!(stored, 1);
        drop(store);
        let store = Store::open_read_only(&dir.path().join("demo.db")).unwrap();
        let results = store.search(&query("widget")).unwrap();
        let snippet = |prefix: &str| {
            results
                .iter()
                .find(|r| r.citation.starts_with(prefix))
                .unwrap_or_else(|| panic!("no {prefix} result in {results:?}"))
                .snippet
                .clone()
        };
        assert_eq!(snippet("app@"), "fn gadget_widget() {}");
        assert_eq!(
            snippet("notes@"),
            "## Rollout\nShip the widget behind a flag."
        );
        assert_eq!(snippet("rfc9449@"), "The widget MUST be unique.");
    }

    #[test]
    fn a_repository_heading_hit_carries_its_title_and_anchor() {
        let (_dir, store) = documents();
        let results = store.search(&query("install")).unwrap();
        let readme = &results[0];
        assert_eq!(readme.citation, format!("app@{HEAD}:README.md#L4-L7"));
        assert_eq!(readme.kind, "section");
        assert_eq!(readme.title.as_deref(), Some("Install"));
        assert_eq!(readme.anchor.as_deref(), Some("install"));
        let json = serde_json::to_value(readme).unwrap();
        assert_eq!(
            (&json["title"], &json["anchor"]),
            (&"Install".into(), &"install".into())
        );
    }

    #[test]
    fn a_generic_document_hit_is_cited_by_its_lines() {
        let (_dir, store) = documents();
        let results = store.search(&query("rollout flag")).unwrap();
        let page = results
            .iter()
            .find(|r| r.citation.starts_with("notes@"))
            .expect("the page is searched");
        assert_eq!(page.citation, "notes@sha256:1a2b3c4d5e6f#L3-L4");
        assert!(matches!(page.citation.parse(), Ok(Citation::Document(_))));
        assert_eq!(page.kind, "section");
        assert_eq!(page.role, "docs");
        assert_eq!(page.title.as_deref(), Some("Rollout"));
        assert_eq!(page.anchor.as_deref(), Some("rollout"));
        assert_eq!(page.dirty, None);
        // The page is not a spec, so `only = spec` leaves it out and
        // `only = code` keeps it with the repository's documents.
        let only = |scope| {
            let q = SearchQuery {
                only: Some(scope),
                ..query("widget")
            };
            store
                .search(&q)
                .unwrap()
                .into_iter()
                .map(|r| r.citation)
                .collect::<Vec<_>>()
        };
        let specs = only(Scope::Spec);
        assert_eq!(
            specs,
            [format!(
                "rfc9449@sha256:{}#section-4.3/step-2",
                "b".repeat(12)
            )]
        );
        let rest = only(Scope::Code);
        assert!(rest.iter().any(|c| c.starts_with("notes@")), "{rest:?}");
        assert!(!rest.iter().any(|c| c.starts_with("rfc9449@")), "{rest:?}");
    }

    #[test]
    fn a_spec_hit_carries_no_title_or_anchor() {
        let (_dir, store) = documents();
        let q = SearchQuery {
            only: Some(Scope::Spec),
            ..query("widget")
        };
        let spec = &store.search(&q).unwrap()[0];
        assert_eq!(
            (spec.title.as_deref(), spec.anchor.as_deref()),
            (None, None)
        );
        let json = serde_json::to_value(spec).unwrap();
        assert!(json.get("title").is_none() && json.get("anchor").is_none());
    }

    #[test]
    fn query_syntax_is_searched_as_words() {
        let f = fixture();
        for text in [
            "validate AND",
            "NEAR(validate",
            "path:validate",
            "\"validate*",
        ] {
            let results = f.store.search(&query(text)).unwrap();
            assert!(!results.is_empty(), "{text}");
        }
        assert_eq!(
            fts_query("say \"hi\" NEAR x*").as_deref(),
            Some("\"say\" OR \"hi\" OR \"near\" OR \"x\"")
        );
    }

    /// A store with three spec sections and no code.
    fn specs(sections: &[&'static str]) -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let id = store.upsert_source(&spec_source(SHA256, true)).unwrap();
        let numbers = ["1", "2", "3", "4", "5"];
        let chunks = sections
            .iter()
            .zip(numbers)
            .map(|(&text, number)| ChunkRecord {
                number: Some(number),
                ..chunk("section", (1, 1), text, None)
            })
            .collect();
        let doc = DocumentRecord {
            chunks,
            ..spec("unused")
        };
        store.write_document(id, &doc).unwrap();
        store.set_indexed_at(30).unwrap();
        (dir, store)
    }

    fn spec_citations(store: &Store, text: &str) -> Vec<String> {
        let results = store.search(&query(text)).unwrap();
        results.into_iter().map(|r| r.citation).collect()
    }

    #[test]
    fn search_is_not_stemmed_and_keeps_stopwords() {
        let f = fixture();
        let code = |text| SearchQuery {
            only: Some(Scope::Code),
            ..query(text)
        };
        // The README says "Validates the token." Unstemmed, "validated" is
        // another word.
        assert!(f.citations(&code("validated")).is_empty());
        assert_eq!(
            f.citations(&code("validates")),
            [format!("app@{HEAD}:README.md#L1-L2")]
        );
        assert_eq!(
            f.citations(&code("the")),
            [format!("app@{HEAD}:README.md#L1-L2")]
        );
        // Specs are searched the same way.
        let (_dir, store) = specs(&[
            "The client authenticates with the authorization server.",
            "It is what it is: this is the section that says is and the.",
            "Clients are registered by the server.",
        ]);
        let section = |n: &str| format!("rfc9449@sha256:1a2b3c4d5e6f#section-{n}");
        assert!(spec_citations(&store, "authentication").is_empty());
        assert_eq!(spec_citations(&store, "authenticates"), [section("1")]);
        assert_eq!(spec_citations(&store, "is"), [section("2")]);
    }

    #[test]
    fn an_empty_query_is_an_error() {
        let f = fixture();
        for text in ["", "   ", "-- !!"] {
            let err = f.store.search(&query(text)).unwrap_err();
            assert!(matches!(err, Error::EmptyQuery), "{text:?}: {err:?}");
        }
    }

    #[test]
    fn a_path_glob_with_brace_alternatives_is_an_error() {
        for glob in [
            "{a,b}.py",
            "src/*.{rs,ts}",
            "a/{b,{c,d}}/e",
            "[x]{a,b}",
            "{a,{b}}",
            "{x{y},z}",
            "src/{lib,{x}}.rs",
        ] {
            let err = check_path_glob(Some(glob)).unwrap_err();
            assert_eq!(err.kind(), "bad_path", "{glob}");
            assert!(err.to_string().contains(glob), "{err}");
        }
        // No alternatives: a brace alone, a comma outside braces, braces
        // in a class, and a `[` that opens no class.
        for glob in [
            "src/*",
            "{{name}}/x",
            "a,b",
            "{a}",
            "}a,b{",
            "[{]a,b[}]",
            "[]{]a,b}",
            "[^{]a,b}",
            "{a}/b,c}",
            "a[b",
        ] {
            assert!(check_path_glob(Some(glob)).is_ok(), "{glob}");
        }
        assert!(check_path_glob(Some("a[b{c,d}")).is_err());
        assert!(check_path_glob(None).is_ok());
        // A glob longer than the limit is refused, and the error quotes
        // only its start. Two-byte characters: the limit is in bytes.
        let most = "é".repeat(MAX_PATH_GLOB_BYTES / 2);
        assert!(check_path_glob(Some(&most)).is_ok());
        let long = format!("src/{most}");
        let err = check_path_glob(Some(&long)).unwrap_err();
        assert_eq!(err.kind(), "bad_path");
        let said = err.to_string();
        assert!(
            said.ends_with("it is 1028 bytes long, and a path glob holds at most 1024"),
            "{said}"
        );
        assert!(said.starts_with("invalid path glob \"src/é"), "{said}");
        assert!(said.len() < 200, "{said}");
        // Before the braces are read, however many there are.
        let braces = "{a,b}".repeat(1 << 20);
        let err = check_path_glob(Some(&braces)).unwrap_err();
        assert!(err.to_string().contains("bytes long"), "{err}");
        // A search refuses one where it used to find nothing.
        let f = fixture();
        let braces = SearchQuery {
            path: &["{src,web}/*".to_owned()],
            ..query("jti")
        };
        let err = f.store.search(&braces).unwrap_err();
        assert!(matches!(err, Error::BadPath { .. }), "{err:?}");
        let err = f.store.search_with_model(&braces, None).unwrap_err();
        assert!(matches!(err, Error::BadPath { .. }), "{err:?}");
    }

    /// Sets the fixture corpus's `max_results` record through a raw
    /// connection, as an index run would.
    fn set_cap(path: &Path, cap: &str) {
        rusqlite::Connection::open(path)
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('max_results', ?1)",
                [cap],
            )
            .unwrap();
    }

    #[test]
    fn the_max_results_record_defaults_to_50_and_is_read() {
        let f = fixture();
        assert_eq!(f.store.max_results().unwrap(), DEFAULT_MAX_RESULTS);
        assert_eq!(DEFAULT_MAX_RESULTS, 50);
        for cap in ["1", "7", "500"] {
            set_cap(&f.path(), cap);
            assert_eq!(f.store.max_results().unwrap().to_string(), cap);
        }
        // A record this build can't use reads as the default.
        for cap in ["0", "501", "-3", "many"] {
            set_cap(&f.path(), cap);
            assert_eq!(f.store.max_results().unwrap(), 50, "{cap}");
        }
    }

    #[test]
    fn a_limit_over_the_corpus_cap_is_lowered_to_it() {
        let f = fixture();
        let over = |limit| SearchQuery {
            limit,
            ..query("validate")
        };
        let found = |limit| f.store.search_results(&over(limit), None).unwrap();
        // The default cap: 50 is served as asked, 51 at 50.
        let at_cap = found(50);
        assert_eq!(at_cap.limit_lowered_to, None);
        assert!(!at_cap.results.is_empty());
        let lowered = found(51);
        assert_eq!(lowered.limit_lowered_to, Some(50));
        assert_eq!(lowered.results, at_cap.results);
        assert_eq!(lowered.more, at_cap.more);
        // Lowered, the cap cuts what the default took: the list is the
        // one a limit of exactly the cap returns.
        set_cap(&f.path(), "1");
        let one = found(1);
        assert_eq!((one.results.len(), one.limit_lowered_to), (1, None));
        for limit in [2, 500, u32::MAX] {
            let cut = found(limit);
            assert_eq!(cut.limit_lowered_to, Some(1), "{limit}");
            assert_eq!(cut.results, one.results, "{limit}");
            assert_eq!(cut.more, one.more, "{limit}");
        }
        assert_eq!(f.store.search(&over(2)).unwrap(), one.results);
        // A limit the caller left out is the default, lowered to the cap,
        // and is never reported as lowered.
        set_cap(&f.path(), "3");
        let resolved = |asked| {
            let limit = f.store.result_limit(asked).unwrap();
            (limit.limit, limit.lowered_to, limit.max_results())
        };
        assert_eq!(resolved(None), (3, None, 3));
        assert_eq!(resolved(Some(3)), (3, None, 3));
        assert_eq!(resolved(Some(4)), (3, Some(3), 3));
        assert_eq!(found(3).limit_lowered_to, None);
        // A lookup codecite makes on its own is not held to the cap.
        set_cap(&f.path(), "1");
        let all = f.store.search_internal(&over(50)).unwrap();
        assert!(all.len() > 1, "{all:?}");
        let all = f.store.search_with_model_internal(&over(50), None).unwrap();
        assert!(all.len() > 1, "{all:?}");
        // Raised, it takes more than the default did.
        set_cap(&f.path(), "200");
        assert_eq!(resolved(None), (DEFAULT_SEARCH_LIMIT, None, 200));
        assert_eq!(found(200).limit_lowered_to, None);
        assert_eq!(found(201).limit_lowered_to, Some(200));
    }

    #[test]
    fn a_cap_lowered_after_the_limit_is_resolved_changes_nothing() {
        let f = fixture();
        let left_out = f.store.result_limit(None).unwrap();
        let asked = f.store.result_limit(Some(51)).unwrap();
        // An index run lowers the cap before the search runs.
        set_cap(&f.path(), "1");
        let at = |limit| {
            f.store
                .search_results_at(&query("validate"), limit, None)
                .unwrap()
        };
        let found = at(left_out);
        assert_eq!(found.limit_lowered_to, None);
        assert!(found.results.len() > 1, "{found:?}");
        // A limit the caller set says the cap it was held to.
        let found = at(asked);
        assert_eq!(found.limit_lowered_to, Some(50));
        assert!(found.results.len() > 1, "{found:?}");
    }

    #[test]
    fn a_path_that_keeps_no_file_is_told_from_no_result() {
        let f = fixture();
        let at = |text, path| {
            let q = SearchQuery {
                path: &[String::from(path)],
                ..query(text)
            };
            f.store.search_results(&q, None).unwrap()
        };
        // No indexed file is under the glob: nothing was searched.
        let wrong = at("validate", "python/src/*");
        assert!(wrong.results.is_empty());
        assert!(wrong.path_keeps_no_file);
        // Files are under it and none holds the word: a true absence.
        let absent = at("zzzz", "*");
        assert!(absent.results.is_empty());
        assert!(!absent.path_keeps_no_file);
        // A result, or no path at all, never sets it.
        let hit = at("validate", "*");
        assert!(!hit.results.is_empty());
        assert!(!hit.path_keeps_no_file);
        let none = f.store.search_results(&query("zzzz"), None).unwrap();
        assert!(!none.path_keeps_no_file);
        // The JSON leaves both notes out unless they say something.
        let json = serde_json::to_value(&absent).unwrap();
        assert_eq!(json, serde_json::json!({"results": [], "more": false}));
        let json = serde_json::to_value(&wrong).unwrap();
        assert_eq!(json["path_keeps_no_file"], true);
    }

    #[test]
    fn a_stale_index_is_refused_unless_allowed() {
        let f = fixture();
        backdate(&f.path(), 31);
        let err = f.store.search(&query("validate")).unwrap_err();
        assert!(
            matches!(
                &err,
                Error::StaleIndex { corpus, max_age_days: 30, .. } if corpus == "demo"
            ),
            "{err:?}"
        );
        let stale = SearchQuery {
            allow_stale: true,
            ..query("validate")
        };
        let results = f.store.search(&stale).unwrap();
        assert!(!results.is_empty());
        // Staleness is reported whatever the limit.
        let over = SearchQuery {
            limit: 51,
            ..query("validate")
        };
        assert_eq!(f.store.search(&over).unwrap_err().kind(), "stale_index");
        let err = f.store.search_with_model(&over, None).unwrap_err();
        assert_eq!(err.kind(), "stale_index");
        let err = f.store.search_internal(&over).unwrap_err();
        assert_eq!(err.kind(), "stale_index");
        let over_stale = SearchQuery {
            allow_stale: true,
            ..over
        };
        assert!(f.store.search(&over_stale).is_ok());

        backdate(&f.path(), 29);
        assert!(f.store.search(&query("validate")).is_ok());
    }

    #[test]
    fn the_stored_max_age_wins_and_defaults_to_30() {
        let f = fixture();
        backdate(&f.path(), 8);
        f.raw()
            .execute("UPDATE meta SET value = '7' WHERE key = 'max_age_days'", [])
            .unwrap();
        assert!(f.store.freshness().unwrap().is_stale());
        f.raw()
            .execute("DELETE FROM meta WHERE key = 'max_age_days'", [])
            .unwrap();
        let freshness = f.store.freshness().unwrap();
        assert_eq!(freshness.max_age_days, DEFAULT_MAX_AGE_DAYS);
        assert!(!freshness.is_stale());
    }

    #[test]
    fn a_corpus_never_indexed_is_invalid() {
        let f = fixture();
        f.raw()
            .execute("DELETE FROM meta WHERE key = 'indexed_at'", [])
            .unwrap();
        let err = f.store.search(&query("validate")).unwrap_err();
        assert!(matches!(err, Error::InvalidCorpus { .. }), "{err:?}");
    }

    #[test]
    fn snippets_stop_at_40_lines() {
        let text: String = (1..=50).map(|i| format!("line {i}\n")).collect();
        let (s, truncated) = snippet(&text);
        assert_eq!(s.lines().count(), MAX_SNIPPET_LINES);
        assert!(s.ends_with("line 40"));
        assert!(truncated);
        let forty: String = (1..=40).map(|i| format!("line {i}\n")).collect();
        assert!(!snippet(&forty).1);
    }

    #[test]
    fn snippets_stop_at_the_byte_budget_on_a_character_boundary() {
        // One long line, with a two-byte `é` across the budget.
        let text = format!("a{}", "é".repeat(MAX_SNIPPET_BYTES));
        let (s, truncated) = snippet(&text);
        assert!(truncated);
        assert_eq!(s.len(), MAX_SNIPPET_BYTES - 1);
        assert!(text.starts_with(&s));
        // CRLF lines are joined with `\n`, and the cut counts those bytes.
        let crlf = format!("a\r\n{}", "b".repeat(MAX_SNIPPET_BYTES));
        let (s, truncated) = snippet(&crlf);
        assert!(truncated);
        assert_eq!(s.len(), MAX_SNIPPET_BYTES);
        assert!(s.starts_with("a\nbbb"));
        // Text within the budget is whole.
        let short = "é".repeat(MAX_SNIPPET_BYTES / 2);
        assert_eq!(snippet(&short), (short.clone(), false));
    }

    /// The model a test corpus is embedded with.
    const TEST_MODEL: &str = "test-model@0000000";

    /// The query vector the embedded corpus's tests search with.
    const QUERY_VECTOR: [i8; 4] = [100, 0, 0, 0];

    /// A corpus whose chunks hold 4-dimension vectors under [`TEST_MODEL`],
    /// ordered by their dot product with [`QUERY_VECTOR`]: the old spec
    /// version's step is nearest, then `web/delta.ts`, `src/gamma.rs`, the
    /// current spec step and section, and `src/beta.rs`. `src/alpha.rs`
    /// has no vector. Only `alpha` and `beta` say `widget`.
    fn embedded() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        let rust = |path, text, name| {
            file(
                path,
                "rust",
                false,
                vec![chunk("function", (1, 1), text, Some(name))],
            )
        };
        let docs = [
            rust("src/alpha.rs", "fn alpha() { widget(); }", "alpha"),
            rust(
                "src/beta.rs",
                "fn beta() { widget(); widget(); widget(); }",
                "beta",
            ),
            rust("src/gamma.rs", "fn gamma() { sprocket(); }", "gamma"),
            file(
                "web/delta.ts",
                "typescript",
                false,
                vec![chunk(
                    "function",
                    (1, 1),
                    "function delta() { sprocket(); }",
                    Some("delta"),
                )],
            ),
        ];
        for doc in &docs {
            store.write_document(app, doc).unwrap();
        }
        let current = store.upsert_source(&spec_source(SHA256, true)).unwrap();
        store
            .write_document(current, &spec("The jti MUST be unique."))
            .unwrap();
        let old = "a".repeat(64);
        let older = store.upsert_source(&spec_source(&old, false)).unwrap();
        let old_step = "The jti MUST be unique, said the old one.";
        store.write_document(older, &spec(old_step)).unwrap();
        store.set_indexed_at(30).unwrap();

        let vector_for = |input: &str| -> Option<Vec<i8>> {
            let near = |x: i8, y: i8| Some(vec![x, y, 0, 0]);
            if input.starts_with("web/delta.ts") {
                near(120, 10)
            } else if input.starts_with("src/gamma.rs") {
                near(110, 0)
            } else if input.starts_with("rfc9449\nThe jti") {
                near(100, 0)
            } else if input.starts_with("rfc9449 Checking") {
                near(90, 0)
            } else if input.starts_with("src/beta.rs") {
                near(10, 0)
            } else {
                None
            }
        };
        let chunks = store.chunks_to_embed().unwrap();
        let hashes: Vec<(i64, [u8; 32])> = chunks.iter().map(|(id, h, _)| (*id, *h)).collect();
        store.set_embed_hashes(&hashes).unwrap();
        let mut rows: Vec<([u8; 32], Vec<i8>)> = chunks
            .into_iter()
            .filter_map(|(_, hash, input)| vector_for(&input).map(|v| (hash, v)))
            .collect();
        assert_eq!(rows.len(), 5, "every chunk but alpha's has a vector");
        let old_input = super::super::embedding::embed_text("rfc9449", None, old_step);
        rows.push((
            super::super::embedding::text_hash(&old_input),
            vec![127, 0, 0, 0],
        ));
        store.put_embeddings(TEST_MODEL, &rows).unwrap();
        store.set_embeddings_model(Some(TEST_MODEL)).unwrap();
        (dir, store)
    }

    /// A query model that hands back [`QUERY_VECTOR`], or fails, and counts
    /// its calls.
    struct FakeModel {
        id: &'static str,
        fail: bool,
        calls: std::sync::atomic::AtomicUsize,
    }

    impl FakeModel {
        fn new(id: &'static str) -> Self {
            FakeModel {
                id,
                fail: false,
                calls: std::sync::atomic::AtomicUsize::new(0),
            }
        }

        fn calls(&self) -> usize {
            self.calls.load(std::sync::atomic::Ordering::SeqCst)
        }
    }

    impl crate::EmbedQuery for FakeModel {
        fn model_id(&self) -> &str {
            self.id
        }

        fn embed_query(&self, _text: &str) -> Result<Vec<i8>> {
            self.calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            if self.fail {
                return Err(Error::Embed("the weights are corrupt".into()));
            }
            Ok(QUERY_VECTOR.to_vec())
        }
    }

    fn dense_query(text: &str) -> SearchQuery<'_> {
        SearchQuery {
            dense: Some(&QUERY_VECTOR),
            ..query(text)
        }
    }

    fn cited(results: &[SearchResult]) -> Vec<&str> {
        results.iter().map(|r| r.citation.as_str()).collect()
    }

    #[test]
    fn the_dense_scan_reads_each_vector_by_its_key() {
        let (_dir, store) = embedded();
        let plan: Vec<String> = store
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {DENSE}"))
            .unwrap()
            .query_map(
                params![TEST_MODEL, None::<&str>, None::<&str>, None::<bool>],
                |row| row.get(3),
            )
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        // It reads no text and hashes nothing: each chunk names its vector.
        assert!(!DENSE.contains("text"), "{DENSE}");
        assert!(!DENSE.contains("codecite_"), "{DENSE}");
        // The chunks are the outer loop, and no step scans the vectors.
        assert!(
            plan.iter()
                .any(|step| step.starts_with("SEARCH e USING PRIMARY KEY")),
            "{plan:?}"
        );
        assert!(
            !plan.iter().any(|step| step.starts_with("SCAN e")),
            "{plan:?}"
        );
    }

    #[test]
    fn a_chunk_without_its_embed_hash_has_no_dense_rank() {
        let (_dir, store) = embedded();
        store
            .conn
            .execute(
                "UPDATE chunk SET embed_sha256 = NULL
                 WHERE document_id = (SELECT id FROM document WHERE path = 'web/delta.ts')",
                [],
            )
            .unwrap();
        let citations: Vec<String> = store
            .search(&dense_query("nomatch"))
            .unwrap()
            .into_iter()
            .map(|r| r.citation)
            .collect();
        assert_eq!(citations.len(), 4, "{citations:?}");
        assert!(
            !citations.iter().any(|c| c.contains("delta")),
            "{citations:?}"
        );

        // A corpus embedded before chunks stored the hash: BM25 alone.
        let plain = store.search(&query("widget sprocket")).unwrap();
        store
            .conn
            .execute("UPDATE chunk SET embed_sha256 = NULL", [])
            .unwrap();
        assert_eq!(
            store.search(&dense_query("widget sprocket")).unwrap(),
            plain
        );
    }

    #[test]
    fn a_corpus_from_before_the_embed_hash_searches_by_bm25() {
        let (dir, store) = embedded();
        let plain = store.search(&query("widget sprocket")).unwrap();
        drop(store);
        // The file as schema 20 left it: vectors and a model record, but
        // no `chunk.embed_sha256`. It is read-compatible, so queries open it.
        let path = dir.path().join("demo.db");
        let raw = rusqlite::Connection::open(&path).unwrap();
        raw.execute_batch(
            "ALTER TABLE chunk DROP COLUMN embed_sha256;
             UPDATE meta SET value = '20' WHERE key = 'schema_version';",
        )
        .unwrap();
        drop(raw);
        let store = Store::open_read_only(&path).unwrap();
        assert!(store.schema_warning().is_some());
        let model = FakeModel::new(TEST_MODEL);
        assert_eq!(
            store
                .search_with_model(&query("widget sprocket"), Some(&model))
                .unwrap(),
            plain
        );
        assert_eq!(model.calls(), 0, "the model isn't loaded for it");
        assert_eq!(
            store.search(&dense_query("widget sprocket")).unwrap(),
            plain
        );
    }

    #[test]
    fn rrf_orders_by_fused_rank() {
        // 1: 1/61 + 0.5/63, 3: 1/63 + 0.5/61, 2: 1/62, 4: 0.5/62.
        assert_eq!(rrf(&[1, 2, 3], &[3, 4, 1], 60.0, 0.5), [1, 3, 2, 4]);
        // A list alone keeps its order; nothing in either is dropped.
        assert_eq!(rrf(&[5, 6], &[], 60.0, 0.5), [5, 6]);
        assert_eq!(rrf(&[], &[7, 8], 60.0, 0.5), [7, 8]);
        assert!(rrf(&[], &[], 60.0, 0.5).is_empty());
        // The weight decides between a BM25 first and a dense first.
        assert_eq!(rrf(&[1], &[2], 60.0, 0.5), [1, 2]);
        assert_eq!(rrf(&[1], &[2], 60.0, 2.0), [2, 1]);
        // k flattens the ranks: with a small k, BM25's first beats a chunk
        // second in both lists; with a large one, it doesn't.
        assert_eq!(rrf(&[1, 2], &[3, 2], 0.5, 0.5), [1, 2, 3]);
        assert_eq!(rrf(&[1, 2], &[3, 2], 600.0, 0.5), [2, 1, 3]);
    }

    #[test]
    fn without_a_query_vector_search_is_bm25_exactly() {
        let (_dir, store) = embedded();
        let fused = store.search(&dense_query("widget sprocket")).unwrap();
        let plain = store.search(&query("widget sprocket")).unwrap();
        assert_ne!(fused, plain, "the vector changes the ranking");
        // The same corpus without its vectors and model record.
        store.conn.execute("DELETE FROM embedding", []).unwrap();
        store.set_embeddings_model(None).unwrap();
        assert_eq!(store.search(&query("widget sprocket")).unwrap(), plain);
        // A vector with no model recorded is ignored.
        assert_eq!(
            store.search(&dense_query("widget sprocket")).unwrap(),
            plain
        );
    }

    #[test]
    fn chunks_without_vectors_still_rank_by_bm25() {
        let (_dir, store) = embedded();
        let results = store.search(&dense_query("widget")).unwrap();
        let citations = cited(&results);
        // alpha has no vector, and BM25 alone keeps it in the results.
        assert!(
            citations.iter().any(|c| c.contains(":src/alpha.rs#")),
            "{citations:?}"
        );
        // beta, first in both rankings, comes first.
        assert!(citations[0].contains(":src/beta.rs#"), "{citations:?}");
        // The chunks the dense ranking adds come after.
        assert!(
            citations.iter().any(|c| c.contains(":web/delta.ts#")),
            "{citations:?}"
        );
        assert!(
            results.windows(2).all(|w| w[0].score >= w[1].score),
            "{results:?}"
        );
    }

    #[test]
    fn dense_hits_obey_path_language_only_and_current_version() {
        let (_dir, store) = embedded();
        // `nomatch` matches no chunk's text, so every result is dense.
        let all = store.search(&dense_query("nomatch")).unwrap();
        assert_eq!(
            cited(&all),
            [
                format!("app@{HEAD}:web/delta.ts#L1"),
                format!("app@{HEAD}:src/gamma.rs#L1"),
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2".to_owned(),
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3".to_owned(),
                format!("app@{HEAD}:src/beta.rs#L1"),
            ],
            "the old version's step is nearest, and never a result"
        );
        let rust = SearchQuery {
            language: Some("rust"),
            ..dense_query("nomatch")
        };
        assert_eq!(
            cited(&store.search(&rust).unwrap()),
            [
                format!("app@{HEAD}:src/gamma.rs#L1"),
                format!("app@{HEAD}:src/beta.rs#L1"),
            ]
        );
        let web = SearchQuery {
            path: &["web/*".to_owned()],
            ..dense_query("nomatch")
        };
        assert_eq!(
            cited(&store.search(&web).unwrap()),
            [format!("app@{HEAD}:web/delta.ts#L1")]
        );
        let specs = SearchQuery {
            only: Some(Scope::Spec),
            ..dense_query("nomatch")
        };
        assert_eq!(
            cited(&store.search(&specs).unwrap()),
            [
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2",
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3",
            ]
        );
        let code = SearchQuery {
            only: Some(Scope::Code),
            limit: 2,
            ..dense_query("nomatch")
        };
        assert_eq!(
            cited(&store.search(&code).unwrap()),
            [
                format!("app@{HEAD}:web/delta.ts#L1"),
                format!("app@{HEAD}:src/gamma.rs#L1"),
            ]
        );
    }

    #[test]
    fn a_vector_of_another_length_or_model_is_skipped() {
        let (_dir, store) = embedded();
        // gamma's vector gets a fifth dimension, and another model has a
        // vector for every hash, nearer than any.
        store
            .conn
            .execute(
                "UPDATE embedding SET vector = vector || x'7f'
                 WHERE vector = x'6e000000'",
                [],
            )
            .unwrap();
        store
            .conn
            .execute(
                "INSERT INTO embedding (chunk_sha256, model, vector)
                 SELECT chunk_sha256, 'old-model@1111111', x'7f7f7f7f' FROM embedding",
                [],
            )
            .unwrap();
        let results = store.search(&dense_query("nomatch")).unwrap();
        let citations = cited(&results);
        assert_eq!(citations.len(), 4, "{citations:?}");
        assert!(
            !citations.iter().any(|c| c.contains("gamma")),
            "{citations:?}"
        );
    }

    #[test]
    fn search_with_model_fuses_only_for_the_corpus_model() {
        let (_dir, store) = embedded();
        let plain = store.search(&query("widget sprocket")).unwrap();
        let fused = store.search(&dense_query("widget sprocket")).unwrap();
        // No model: a build without the feature.
        assert_eq!(
            store
                .search_with_model(&query("widget sprocket"), None)
                .unwrap(),
            plain
        );
        // The corpus's model: the query is embedded once and fused.
        let model = FakeModel::new(TEST_MODEL);
        assert_eq!(
            store
                .search_with_model(&query("widget sprocket"), Some(&model))
                .unwrap(),
            fused
        );
        assert_eq!(model.calls(), 1);
        // Another model: never embedded, BM25 alone.
        let other = FakeModel::new("other-model@2222222");
        assert_eq!(
            store
                .search_with_model(&query("widget sprocket"), Some(&other))
                .unwrap(),
            plain
        );
        assert_eq!(other.calls(), 0);
        // A model that fails to embed the query: BM25 alone.
        let broken = FakeModel {
            fail: true,
            ..FakeModel::new(TEST_MODEL)
        };
        assert_eq!(
            store
                .search_with_model(&query("widget sprocket"), Some(&broken))
                .unwrap(),
            plain
        );
        // Embeddings switched off: the record goes, the vectors stay.
        store.set_embeddings_model(None).unwrap();
        assert_eq!(
            store
                .search_with_model(&query("widget sprocket"), Some(&model))
                .unwrap(),
            plain
        );
        assert_eq!(model.calls(), 1);
        // Recorded, but with no vector for the model: BM25 alone.
        store.set_embeddings_model(Some(TEST_MODEL)).unwrap();
        store.conn.execute("DELETE FROM embedding", []).unwrap();
        assert_eq!(
            store
                .search_with_model(&query("widget sprocket"), Some(&model))
                .unwrap(),
            plain
        );
        assert_eq!(model.calls(), 1);
    }

    #[test]
    fn the_retrieval_record_is_set_and_read() {
        // Embedded before the mode was recorded: it fused.
        let (_dir, store) = embedded();
        assert_eq!(store.retrieval().unwrap(), Retrieval::Hybrid);
        store.set_embeddings_model(None).unwrap();
        assert_eq!(store.retrieval().unwrap(), Retrieval::Bm25);
        for mode in [Retrieval::Dense, Retrieval::Hybrid, Retrieval::Bm25] {
            store.set_retrieval(mode).unwrap();
            assert_eq!(store.retrieval().unwrap(), mode);
        }
        store
            .conn
            .execute(
                "UPDATE meta SET value = 'sparse' WHERE key = 'retrieval'",
                [],
            )
            .unwrap();
        assert_eq!(store.retrieval().unwrap(), Retrieval::Bm25);
    }

    #[test]
    fn a_dense_corpus_ranks_by_the_vectors_alone() {
        let (_dir, store) = embedded();
        store.set_retrieval(Retrieval::Dense).unwrap();
        let model = FakeModel::new(TEST_MODEL);
        // The query's words match chunks BM25 ranks, but the order is the
        // dense one `nomatch` shows, with no BM25-only chunk in it.
        let dense = store
            .search_with_model(&query("widget sprocket"), Some(&model))
            .unwrap();
        let fused_by_nothing = store.search(&dense_query("nomatch")).unwrap();
        assert_eq!(cited(&dense), cited(&fused_by_nothing));
        assert!(
            !cited(&dense).iter().any(|c| c.contains("alpha")),
            "alpha has no vector: {dense:?}"
        );
        assert!(
            dense.windows(2).all(|w| w[0].score > w[1].score),
            "{dense:?}"
        );
        assert_eq!(model.calls(), 1);
        // Filters and the limit hold as they do for search.
        let rust = SearchQuery {
            language: Some("rust"),
            limit: 1,
            ..query("widget")
        };
        assert_eq!(
            cited(&store.search_with_model(&rust, Some(&model)).unwrap()),
            [format!("app@{HEAD}:src/gamma.rs#L1")]
        );
        // A hybrid corpus fuses instead, and a bm25 one never embeds.
        store.set_retrieval(Retrieval::Hybrid).unwrap();
        let fused = store
            .search_with_model(&query("widget sprocket"), Some(&model))
            .unwrap();
        assert_eq!(
            fused,
            store.search(&dense_query("widget sprocket")).unwrap()
        );
        assert_ne!(cited(&fused), cited(&dense));
        store.set_retrieval(Retrieval::Bm25).unwrap();
        let calls = model.calls();
        assert_eq!(
            store
                .search_with_model(&query("widget sprocket"), Some(&model))
                .unwrap(),
            store.search(&query("widget sprocket")).unwrap()
        );
        assert_eq!(model.calls(), calls, "a bm25 corpus embedded the query");
    }

    #[test]
    fn a_dense_corpus_without_its_vectors_falls_back_to_bm25() {
        let (_dir, store) = embedded();
        store.set_retrieval(Retrieval::Dense).unwrap();
        let plain = store.search(&query("widget")).unwrap();
        let other = FakeModel::new("other-model@2222222");
        assert_eq!(
            store
                .search_with_model(&query("widget"), Some(&other))
                .unwrap(),
            plain
        );
        assert_eq!(other.calls(), 0);
        let broken = FakeModel {
            fail: true,
            ..FakeModel::new(TEST_MODEL)
        };
        assert_eq!(
            store
                .search_with_model(&query("widget"), Some(&broken))
                .unwrap(),
            plain
        );
        assert_eq!(
            store.search_with_model(&query("widget"), None).unwrap(),
            plain
        );
        store.conn.execute("DELETE FROM embedding", []).unwrap();
        let model = FakeModel::new(TEST_MODEL);
        assert_eq!(
            store
                .search_with_model(&query("widget"), Some(&model))
                .unwrap(),
            plain
        );
        assert_eq!(model.calls(), 0);
    }

    /// `q` at each of `limits`, with the corpus's cap lifted: the results
    /// are the ones [`Store::search`] returns, and `more` is set exactly
    /// when one more than the limit returns a longer list.
    fn assert_more_is_exact(store: &Store, q: &SearchQuery<'_>, limits: &[u32]) -> Vec<bool> {
        limits
            .iter()
            .map(|&limit| {
                let at = SearchQuery { limit, ..q.clone() };
                let next = SearchQuery {
                    limit: limit + 1,
                    ..q.clone()
                };
                let found = store.search_as(&at, None).unwrap();
                let longer = store.search_as(&next, None).unwrap().results;
                assert!(found.results.len() <= limit as usize, "{at:?}");
                assert_eq!(
                    found.more,
                    longer.len() > found.results.len(),
                    "limit {limit}, {} results, {} at the next limit: {at:?}",
                    found.results.len(),
                    longer.len()
                );
                found.more
            })
            .collect()
    }

    #[test]
    fn more_says_a_larger_limit_returns_more() {
        let f = fixture();
        let all = f.search("jti token validate");
        let n = u32::try_from(all.len()).unwrap();
        assert!(n >= 3, "{all:?}");
        for limit in 1..=n + 1 {
            let q = SearchQuery {
                limit,
                ..query("jti token validate")
            };
            let found = f.store.search_results(&q, None).unwrap();
            // The same list, in the same order, as far as the limit goes.
            assert_eq!(found.results, all[..all.len().min(limit as usize)]);
            assert_eq!(found.more, limit < n, "limit {limit} of {n}");
            // The other entry points return that list too.
            assert_eq!(f.store.search(&q).unwrap(), found.results);
            assert_eq!(f.store.search_with_model(&q, None).unwrap(), found.results);
        }
        // Nothing matched: nothing more.
        let none = f.store.search_results(&query("zzzz"), None).unwrap();
        assert!(none.results.is_empty() && !none.more);
        // A filter's results are counted after the filter.
        for q in [
            SearchQuery {
                only: Some(Scope::Spec),
                ..query("jti token validate")
            },
            SearchQuery {
                only: Some(Scope::Code),
                ..query("jti token validate")
            },
            SearchQuery {
                language: Some("rust"),
                ..query("jti token validate")
            },
            SearchQuery {
                path: &["src/*".to_owned()],
                ..query("jti token validate")
            },
        ] {
            assert_more_is_exact(&f.store, &q, &[1, 2, 3, 4, 5, 10]);
        }
    }

    #[test]
    fn more_is_serialized_beside_the_results() {
        let f = fixture();
        let q = SearchQuery {
            limit: 1,
            ..query("jti token validate")
        };
        let json = serde_json::to_value(f.store.search_results(&q, None).unwrap()).unwrap();
        assert_eq!(json["more"], true);
        assert_eq!(json["results"].as_array().unwrap().len(), 1);
        let json = serde_json::to_value(f.store.search_results(&query("zzzz"), None).unwrap());
        assert_eq!(
            json.unwrap(),
            serde_json::json!({"results": [], "more": false})
        );
    }

    #[test]
    fn more_holds_on_a_fused_and_on_a_dense_corpus() {
        let (_dir, store) = embedded();
        let limits = [1, 2, 3, 4, 5, 6, 7, 10];
        // Fused: `widget` matches two chunks and the vectors add three.
        for text in ["widget", "widget sprocket", "nomatch"] {
            let said = assert_more_is_exact(&store, &dense_query(text), &limits);
            assert!(said[0] && !said[7], "{text}: {said:?}");
            let rust = SearchQuery {
                language: Some("rust"),
                ..dense_query(text)
            };
            assert_more_is_exact(&store, &rust, &limits);
        }
        // Dense alone: five current chunks have a vector.
        store.set_retrieval(Retrieval::Dense).unwrap();
        let model = FakeModel::new(TEST_MODEL);
        for limit in 1..=7 {
            let q = SearchQuery {
                limit,
                ..query("widget")
            };
            let found = store.search_results(&q, Some(&model)).unwrap();
            assert_eq!(found.results.len(), 5.min(limit as usize));
            assert_eq!(found.more, limit < 5, "limit {limit}");
            assert_eq!(
                store.search_with_model(&q, Some(&model)).unwrap(),
                found.results
            );
        }
    }

    #[test]
    fn a_huge_internal_limit_allocates_nothing_for_it() {
        // The internal searches aren't held to the corpus's cap. Room for
        // `u32::MAX` dense hits up front would be hundreds of gigabytes,
        // and a failed allocation aborts.
        let (_dir, store) = embedded();
        let model = FakeModel::new(TEST_MODEL);
        let at = |limit| SearchQuery {
            limit,
            ..query("widget sprocket")
        };
        for mode in [Retrieval::Hybrid, Retrieval::Dense] {
            store.set_retrieval(mode).unwrap();
            let all = store
                .search_with_model_internal(&at(50), Some(&model))
                .unwrap();
            assert!(!all.is_empty());
            let huge = store
                .search_with_model_internal(&at(u32::MAX), Some(&model))
                .unwrap();
            assert_eq!(huge, all, "{mode:?}");
        }
    }

    /// A corpus of `n` one-chunk files, each with a vector: every file says
    /// `gear`, and the first `cogs` say `cog` too.
    fn embedded_files(n: usize, cogs: usize) -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store.upsert_source(&code_source("app")).unwrap();
        for i in 0..n {
            let path = format!("src/f{i:03}.rs");
            let cog = if i < cogs { " cog" } else { "" };
            let text = format!("fn f{i}() {{ gear{cog} }}");
            let one = chunk("function", (1, 1), &text, None);
            store
                .write_document(app, &file(&path, "rust", false, vec![one]))
                .unwrap();
        }
        store.set_indexed_at(30).unwrap();
        let chunks = store.chunks_to_embed().unwrap();
        let hashes: Vec<(i64, [u8; 32])> = chunks.iter().map(|(id, h, _)| (*id, *h)).collect();
        store.set_embed_hashes(&hashes).unwrap();
        let rows: Vec<([u8; 32], Vec<i8>)> = chunks
            .into_iter()
            .enumerate()
            .map(|(i, (_, hash, _))| (hash, vec![(i % 120) as i8, (i / 120) as i8, 0, 0]))
            .collect();
        store.put_embeddings(TEST_MODEL, &rows).unwrap();
        store.set_embeddings_model(Some(TEST_MODEL)).unwrap();
        (dir, store)
    }

    #[test]
    fn more_is_exact_where_the_fusion_lists_stop() {
        // Limits on both sides of each list's length: BM25's 50 and the
        // dense ranking's 200.
        let limits = [1, 5, 49, 50, 51, 60, 199, 200, 201, 230, 259, 260, 261];
        let (_dir, store) = embedded_files(260, 60);
        store.set_max_results(MAX_RESULTS_CEILING).unwrap();
        // Every chunk matches and every chunk has a vector.
        let said = assert_more_is_exact(&store, &dense_query("gear"), &limits);
        assert_eq!(
            said,
            limits.map(|limit| limit < 260),
            "260 chunks at {limits:?}"
        );
        // 60 match; the dense ranking still holds every chunk.
        let said = assert_more_is_exact(&store, &dense_query("cog"), &limits);
        assert_eq!(said, limits.map(|limit| limit < 260));
        // Nothing matches: the dense ranking alone.
        let said = assert_more_is_exact(&store, &dense_query("nomatch"), &limits);
        assert_eq!(said, limits.map(|limit| limit < 260));
        // A dense corpus.
        store.set_retrieval(Retrieval::Dense).unwrap();
        let model = FakeModel::new(TEST_MODEL);
        for limit in limits {
            let q = SearchQuery {
                limit,
                ..query("gear")
            };
            let found = store.search_results(&q, Some(&model)).unwrap();
            assert_eq!(found.results.len(), 260.min(limit as usize));
            assert_eq!(found.more, limit < 260, "limit {limit}");
        }
    }
}
