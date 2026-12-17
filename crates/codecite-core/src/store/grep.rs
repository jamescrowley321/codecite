//! Grepping a corpus: the lines of its indexed text that match an exact
//! string or a regular expression, each cited, in index order.
//!
//! The scan is ripgrep's engine, linked as library crates: `grep-searcher`
//! runs a `grep-regex` matcher over a whole text at a time to find the
//! candidate lines, and each candidate, without its line ending, is
//! confirmed with the `regex` crate's [`Regex`] of the same pattern, so a
//! line matches exactly when that regex matches it on its own. Documents
//! are scanned in ordered parallel batches, and the scan stops once the
//! matches in index order reach the limit.
//!
//! A local source's file is read from its checkout when it is unchanged
//! since the index run (the size and mtime its freshness record holds);
//! every other file, and every git or document source, is read from its
//! stored text, which `read` cites.

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Condvar, Mutex, mpsc};

use grep_matcher::LineTerminator;
use grep_regex::{RegexMatcher, RegexMatcherBuilder};
use grep_searcher::sinks::Bytes;
use grep_searcher::{BinaryDetection, MmapChoice, Searcher, SearcherBuilder};
use regex::{Regex, RegexBuilder};
use regex_syntax::hir::Look;
use rusqlite::{Connection, OpenFlags, OptionalExtension, params};
use schemars::JsonSchema;
use serde::Serialize;

use super::read::{byte_prefix, file_lines};
use super::search::{MAX_SNIPPET_BYTES, Scope, code_citation, document_citation, spec_citation};
use super::{BUSY_TIMEOUT, Store, stored_role};
use crate::freshness::{Snapshot, Stat, read_unchanged};
use crate::{Error, Result, Role, SectionNumber};

/// How many documents a grep worker claims at a time. A batch's matches
/// go back to the caller together, so a smaller batch lets a grep with a
/// low limit stop sooner, and a larger one costs less coordination.
const BATCH: usize = 64;

/// How many batches a worker may run ahead of the one the caller is
/// waiting for, per worker: what bounds the matches held out of order.
const AHEAD_PER_WORKER: usize = 4;

/// The most threads `grep` scans on, whatever a manifest or
/// `.codecite.toml` sets: a committed setting must not make every grep
/// spawn thousands of threads.
pub const MAX_GREP_THREADS: u32 = 256;

/// A grep: the pattern, how to read it, the filters and how many matches to
/// return.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrepQuery<'a> {
    /// A regular expression (the `regex` crate's syntax), or with `fixed`
    /// the exact text to find. It is matched against one line at a time, so
    /// `^` and `$` are the line's ends.
    pub pattern: &'a str,
    /// Read the pattern as literal text rather than a regular expression.
    pub fixed: bool,
    /// Match letters whatever their case.
    pub ignore_case: bool,
    /// Only documents in this language, as the index names it (`rust`).
    pub language: Option<&'a str>,
    /// Only documents whose path matches this glob (SQLite `GLOB`: `*`
    /// matches any run of characters, `/` included, and case matters).
    pub path: Option<&'a str>,
    /// Only specs or only code. Without it, a grep covers both.
    pub only: Option<Scope>,
    /// The most matches to return.
    pub limit: u32,
    /// Grep an index older than its maximum age instead of refusing it.
    pub allow_stale: bool,
}

/// The matching lines, in index order: what `codecite grep --json` prints
/// and the MCP `grep` tool returns, as the same JSON.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct GrepResults {
    /// The matching lines; none when nothing matched.
    pub matches: Vec<GrepMatch>,
}

/// One matching line, cited.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct GrepMatch {
    /// Where the line is: `repo@sha:path#L12` for code,
    /// `doc@sha256:<12 hex>#L12` for a fetched document that is not a spec;
    /// for a spec, the step or section that holds it,
    /// `doc@sha256:<12 hex>#section-4.3[/step-2]`.
    pub citation: String,
    /// `code` for a line of a file, `document` for a line of a generic
    /// fetched document, `section` or `step` for a spec, as `read` names
    /// them.
    pub kind: String,
    /// What the line's document is for: `source`, `test`, `example`,
    /// `docs` or `spec`.
    pub role: &'static str,
    /// When the line's source was last indexed.
    pub indexed_at: String,
    /// For code, whether the file differed from the cited commit when it
    /// was indexed. Fetched documents have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dirty: Option<bool>,
    /// The line, at most 4 KiB of it (`MAX_SNIPPET_BYTES`, a snippet's
    /// budget): a minified file can hold a line of a megabyte. A cut keeps a
    /// prefix ending on a character boundary, with no marker in it; `read`
    /// the citation for the rest.
    pub text: String,
    /// Whether the byte budget cut `text` short of the whole line.
    pub truncated: bool,
}

/// A document row, as `grep` needs it.
struct DocRow {
    id: i64,
    source_id: i64,
    path: String,
    dirty: bool,
    source: String,
    source_kind: String,
    revision: String,
    indexed_at: String,
    /// Whether the document is stored with its text: every file, and a
    /// fetched document that is not a spec.
    has_text: bool,
    /// The stored text's length in bytes, when recorded.
    size_bytes: Option<i64>,
    /// The hash of the content the index stored, which a worker's own
    /// connection checks its text against.
    content_hash: Vec<u8>,
    /// What the document is for, as the write path stored it.
    role: Role,
}

impl DocRow {
    /// A fetched document: a spec, or a generic page with its text.
    fn is_fetched(&self) -> bool {
        self.source_kind == "document"
    }

    /// A spec: a fetched document stored as sections, with no text.
    fn is_spec(&self) -> bool {
        self.is_fetched() && !self.has_text
    }

    /// A match on this document's line, cited as `citation`.
    fn matched(&self, citation: String, kind: &str, line: &str) -> GrepMatch {
        let (text, truncated) = byte_prefix(line, MAX_SNIPPET_BYTES);
        self.cited(citation, kind, text.to_owned(), truncated)
    }

    /// A match on this document's line whose text is already cut to the
    /// snippet budget.
    fn cited(&self, citation: String, kind: &str, text: String, truncated: bool) -> GrepMatch {
        GrepMatch {
            citation,
            kind: kind.into(),
            role: self.role.as_str(),
            indexed_at: self.indexed_at.clone(),
            dirty: (!self.is_fetched()).then_some(self.dirty),
            text,
            truncated,
        }
    }

    /// The match a worker found on line `line.n` of this code file or
    /// generic document.
    fn line_match(&self, line: Line) -> GrepMatch {
        let n = u32::try_from(line.n).unwrap_or(u32::MAX);
        let (citation, kind) = if self.is_fetched() {
            (
                document_citation(&self.source, &self.revision, n, n),
                "document",
            )
        } else {
            (
                code_citation(&self.source, &self.revision, &self.path, n, n),
                "code",
            )
        };
        self.cited(citation, kind, line.text, line.truncated)
    }
}

/// A spec section's or step's place, as `grep` cites it.
struct SpecSpan {
    start: u32,
    end: u32,
    number: String,
}

/// A matching line a worker found: its number from 1, and its text cut to
/// the snippet budget.
struct Line {
    n: u64,
    text: String,
    truncated: bool,
}

impl Line {
    fn new(n: u64, line: &str) -> Line {
        let (text, truncated) = byte_prefix(line, MAX_SNIPPET_BYTES);
        Line {
            n,
            text: text.to_owned(),
            truncated,
        }
    }
}

/// What a worker found in one document.
enum Found {
    /// The matching lines of a code file or generic document, at most the
    /// limit of them.
    Lines(Vec<Line>),
    /// A spec, whose sections the caller greps in its turn.
    Spec,
    /// A document whose stored text a worker's connection no longer holds
    /// as listed: an index run committed since the list was read. The
    /// caller scans it through its own connection, which still reads the
    /// list's snapshot.
    Changed,
}

/// A local source's checkout, as far as `grep` may read it instead of
/// stored text.
struct Tree {
    /// The checkout's root, as the index stored it.
    root: PathBuf,
    /// The files whose size and mtime the index run recorded, and that
    /// weren't racy, by path from the root.
    files: HashMap<String, Stat>,
}

/// The pattern, compiled both ways, and how many matches a document may
/// give.
struct Scanner {
    /// The pattern as `regex` reads it, which decides every match.
    re: Regex,
    /// The same pattern for `grep-searcher`, which finds the candidate
    /// lines; `None` when its line-at-a-time meaning can't be kept (`\A`,
    /// `\z`) or `grep-regex` refuses it, which scans line by line instead.
    matcher: Option<RegexMatcher>,
    /// Whether the pattern asserts a line's end (`$`), which the matcher
    /// sees only before a `\n`: a CRLF line's `\r` sits between, so a text
    /// holding a `\r` is scanned line by line.
    ends_lines: bool,
    limit: usize,
}

impl Scanner {
    fn new(query: &GrepQuery<'_>, limit: usize) -> Result<Scanner> {
        let source = pattern_source(query)?;
        let re = RegexBuilder::new(&source)
            .case_insensitive(query.ignore_case)
            .build()
            .map_err(|err| Error::BadPattern {
                pattern: query.pattern.into(),
                reason: err.to_string(),
            })?;
        let (matcher, ends_lines) = line_matcher(&source, query.ignore_case);
        Ok(Scanner {
            re,
            matcher,
            ends_lines,
            limit,
        })
    }

    /// A searcher for this scanner's matcher, whose line terminator is
    /// the matcher's, `\n`: one per worker, reused.
    fn searcher() -> Searcher {
        SearcherBuilder::new()
            .line_number(true)
            .line_terminator(LineTerminator::byte(b'\n'))
            .binary_detection(BinaryDetection::none())
            // A BOM stays part of the first line, as it is in stored text.
            .bom_sniffing(false)
            .memory_map(MmapChoice::never())
            .build()
    }

    /// The matching lines of `text`, at most the limit of them; `None` when
    /// a line it would return isn't UTF-8.
    fn scan(&self, searcher: &mut Searcher, text: &[u8]) -> Option<Vec<Line>> {
        let Some(matcher) = &self.matcher else {
            return self.scan_lines(text);
        };
        if self.ends_lines && memchr::memchr(b'\r', text).is_some() {
            return self.scan_lines(text);
        }
        let mut lines = Vec::new();
        let mut utf8 = true;
        let searched = searcher.search_slice(
            matcher,
            text,
            Bytes(|n, line| {
                let line = line.strip_suffix(b"\n").unwrap_or(line);
                let line = line.strip_suffix(b"\r").unwrap_or(line);
                let Ok(line) = std::str::from_utf8(line) else {
                    utf8 = false;
                    return Ok(false);
                };
                if self.re.is_match(line) {
                    lines.push(Line::new(n, line));
                }
                Ok(lines.len() < self.limit)
            }),
        );
        // The sink returns no error of its own and a slice has no reads to
        // fail, so only a searcher refusing its configuration errs; the
        // line-by-line scan gives the same lines.
        if searched.is_err() {
            return self.scan_lines(text);
        }
        utf8.then_some(lines)
    }

    /// [`Scanner::scan`] without the searcher: `regex` on each line.
    fn scan_lines(&self, text: &[u8]) -> Option<Vec<Line>> {
        let text = std::str::from_utf8(text).ok()?;
        let mut lines = Vec::new();
        for (n, line) in (1..).zip(file_lines(text)) {
            if lines.len() >= self.limit {
                break;
            }
            if self.re.is_match(line) {
                lines.push(Line::new(n, line));
            }
        }
        Some(lines)
    }
}

/// What every grep worker shares: the scanner, the checkouts it may read,
/// and the corpus file, which a worker opens for stored text.
struct Scan<'a> {
    scanner: Scanner,
    trees: HashMap<i64, Tree>,
    corpus: &'a Path,
}

impl Scan<'_> {
    /// What `doc` holds that matches: read from its checkout when the
    /// file is unchanged there, else from its stored text through `conn`.
    fn document(
        &self,
        doc: &DocRow,
        conn: &mut Conn<'_>,
        searcher: &mut Searcher,
    ) -> Result<Found> {
        if doc.is_spec() {
            return Ok(Found::Spec);
        }
        if let Some(bytes) = self.unchanged(doc)
            && let Some(lines) = self.scanner.scan(searcher, &bytes)
        {
            return Ok(Found::Lines(lines));
        }
        let shared = matches!(conn, Conn::Shared(_));
        // The listed version's text only: a worker's own connection may
        // read a later commit than the list did.
        let mut stmt = conn.get(self.corpus)?.prepare_cached(
            "SELECT t.text FROM document_text t JOIN document d ON d.id = t.document_id
             WHERE t.document_id = ?1 AND d.content_hash = ?2",
        )?;
        let lines = stmt
            .query_row(params![doc.id, doc.content_hash], |row| {
                Ok(self.scanner.scan(searcher, row.get_ref(0)?.as_bytes()?))
            })
            .optional()?;
        match lines {
            Some(Some(lines)) => Ok(Found::Lines(lines)),
            None if !shared => Ok(Found::Changed),
            Some(None) => Err(Error::InvalidCorpus {
                path: self.corpus.to_owned(),
                reason: format!(
                    "its text for {} isn't UTF-8; re-run codecite index",
                    doc.path
                ),
            }),
            None => Err(Error::InvalidCorpus {
                path: self.corpus.to_owned(),
                reason: format!("it holds no text for {}; re-run codecite index", doc.path),
            }),
        }
    }

    /// `doc`'s file as its checkout holds it, when that is the text the
    /// index stored: a file of a local source whose size and mtime are
    /// still those the index run recorded, and whose size is the stored
    /// text's.
    fn unchanged(&self, doc: &DocRow) -> Option<Vec<u8>> {
        let tree = self.trees.get(&doc.source_id)?;
        let stat = *tree.files.get(&doc.path)?;
        if doc.size_bytes != i64::try_from(stat.size).ok() {
            return None;
        }
        read_unchanged(&tree.root, &doc.path, stat)
    }
}

/// A worker's connection to the corpus: the caller's own, or one opened
/// only when the worker first needs stored text.
enum Conn<'a> {
    Shared(&'a Connection),
    Own(Option<Connection>),
}

impl Conn<'_> {
    fn get(&mut self, corpus: &Path) -> Result<&Connection> {
        match self {
            Conn::Shared(conn) => Ok(conn),
            Conn::Own(conn) => {
                if conn.is_none() {
                    let opened = Connection::open_with_flags(
                        corpus,
                        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                    )?;
                    opened.busy_timeout(BUSY_TIMEOUT)?;
                    *conn = Some(opened);
                }
                Ok(conn.as_ref().expect("opened above"))
            }
        }
    }
}

impl Store {
    /// Returns at most `query.limit` lines that match `query.pattern`, in
    /// index order: sources in the order they were stored, then their
    /// documents by path, then lines. Nothing is scored.
    ///
    /// A code file is matched line by line, and each match cites its one
    /// line; so is a fetched document that is not a spec, cited by its
    /// lines. A spec has no stored text, so its sections are matched
    /// instead; a line inside one of a section's steps cites the step, any
    /// other line the section. A section whose number has no canonical
    /// citation, like an appendix's, is skipped. Only the current version
    /// of each document is grepped.
    ///
    /// A file of a local source is read from its checkout when its size
    /// and mtime are still those the index run recorded, which is taken
    /// to mean it holds the text `read` cites: as with git's own check, an
    /// edit that keeps both (`touch -r`, `cp -p`) goes unseen. Any other
    /// file, and every fetched document, is read from its stored text.
    /// The list of documents, the specs and every stored text come from
    /// one read snapshot, so an index run committing meanwhile changes
    /// nothing a grep sees. Documents are scanned on
    /// [`Store::grep_threads`] threads.
    ///
    /// A pattern that is empty, holds a newline (or `\n`, `\r`) or is not a
    /// valid regular expression is [`Error::BadPattern`]. An index older than
    /// its maximum age is [`Error::StaleIndex`] unless `query.allow_stale`
    /// is set.
    pub fn grep(&self, query: &GrepQuery<'_>) -> Result<Vec<GrepMatch>> {
        let threads = self.grep_threads()?;
        self.grep_on(query, threads, BATCH)
    }

    /// How many threads `grep` scans on: the corpus's `grep_threads`, as
    /// its index run recorded it from the manifest or `.codecite.toml`, or
    /// else the machine's available parallelism; at most
    /// [`MAX_GREP_THREADS`].
    pub fn grep_threads(&self) -> Result<usize> {
        let recorded: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM meta WHERE key = 'grep_threads'",
                [],
                |row| row.get(0),
            )
            .optional()?;
        let threads = recorded
            .and_then(|value| value.parse::<usize>().ok())
            .filter(|&threads| threads > 0)
            .unwrap_or_else(|| std::thread::available_parallelism().map_or(1, usize::from));
        Ok(threads.min(MAX_GREP_THREADS as usize))
    }

    /// Records the manifest's `grep_threads`, or removes the record when
    /// it sets none ([`Store::grep_threads`]).
    pub fn set_grep_threads(&self, threads: Option<u32>) -> Result<()> {
        match threads {
            Some(threads) => self.conn.execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('grep_threads', ?1)",
                [threads.to_string()],
            )?,
            None => self
                .conn
                .execute("DELETE FROM meta WHERE key = 'grep_threads'", [])?,
        };
        Ok(())
    }

    /// [`Store::grep`] on at most `threads` threads, `batch` documents to
    /// a claim.
    fn grep_on(
        &self,
        query: &GrepQuery<'_>,
        threads: usize,
        batch: usize,
    ) -> Result<Vec<GrepMatch>> {
        self.grep_listed(query, threads, batch, &|| {})
    }

    /// [`Store::grep_on`], calling `listed` once the documents are listed:
    /// where a test commits a change, as a concurrent index run would.
    fn grep_listed(
        &self,
        query: &GrepQuery<'_>,
        threads: usize,
        batch: usize,
        listed: &dyn Fn(),
    ) -> Result<Vec<GrepMatch>> {
        let limit = usize::try_from(query.limit).unwrap_or(usize::MAX);
        let scanner = Scanner::new(query, limit)?;
        self.check_fresh(query.allow_stale)?;
        let mut matches = Vec::new();
        if limit == 0 {
            return Ok(matches);
        }
        // One read snapshot for the list, the freshness records, the specs
        // and every text the caller reads, so an index run that commits
        // meanwhile changes nothing this grep sees. Inside the caller's
        // own transaction, that transaction is the snapshot.
        let snapshot = ReadSnapshot::begin(&self.conn)?;
        let docs = self.grep_documents(query)?;
        let scan = Scan {
            scanner,
            trees: self.grep_trees()?,
            corpus: &self.path,
        };
        listed();
        let batch = batch.max(1);
        let threads = threads.min(docs.len().div_ceil(batch));
        // Workers read through their own connections, which see only what
        // is committed: inside a transaction, the caller's sees more.
        if threads < 2 || !snapshot.ours() {
            let mut conn = Conn::Shared(&self.conn);
            let mut searcher = Scanner::searcher();
            for doc in &docs {
                let found = scan.document(doc, &mut conn, &mut searcher)?;
                if self.take(doc, found, &scan, &mut searcher, limit, &mut matches)? {
                    break;
                }
            }
            return Ok(matches);
        }
        let mut searcher = Scanner::searcher();
        ordered_batches(
            docs.len(),
            threads,
            batch,
            || (Conn::Own(None), Scanner::searcher()),
            |(conn, searcher), range: Range<usize>| {
                docs[range]
                    .iter()
                    .map(|doc| scan.document(doc, conn, searcher))
                    .collect::<Vec<_>>()
            },
            |range, found| {
                for (doc, found) in docs[range].iter().zip(found) {
                    if self.take(doc, found?, &scan, &mut searcher, limit, &mut matches)? {
                        return Ok(true);
                    }
                }
                Ok(false)
            },
        )?;
        Ok(matches)
    }

    /// Adds what a worker found in `doc` to `matches`, up to `limit`, and
    /// says whether the limit is reached. A spec, and a document whose
    /// text changed since the list was read, are scanned here, through
    /// the caller's connection and `searcher`.
    fn take(
        &self,
        doc: &DocRow,
        found: Found,
        scan: &Scan<'_>,
        searcher: &mut Searcher,
        limit: usize,
        matches: &mut Vec<GrepMatch>,
    ) -> Result<bool> {
        let found = match found {
            Found::Changed => scan.document(doc, &mut Conn::Shared(&self.conn), searcher)?,
            found => found,
        };
        match found {
            Found::Spec => self.grep_spec(doc, &scan.scanner.re, limit, matches)?,
            Found::Lines(lines) => {
                let room = limit.saturating_sub(matches.len());
                matches.extend(
                    lines
                        .into_iter()
                        .take(room)
                        .map(|line| doc.line_match(line)),
                );
            }
            // The caller's connection reads the list's snapshot, so its
            // text is always the listed one.
            Found::Changed => {}
        }
        Ok(matches.len() >= limit)
    }

    /// The current documents a grep covers, in index order: sources in the
    /// order they were stored, then documents by path. Without their text,
    /// which a sort would otherwise copy for every file before the first
    /// one is scanned.
    fn grep_documents(&self, query: &GrepQuery<'_>) -> Result<Vec<DocRow>> {
        let only_spec = query.only.map(|scope| scope == Scope::Spec);
        let mut docs = self.conn.prepare_cached(
            "SELECT d.id, s.id, d.path, d.dirty, s.name, s.kind, s.revision,
               s.indexed_at, t.document_id IS NOT NULL, d.size_bytes, d.role,
               d.content_hash
             FROM document d JOIN source s ON s.id = d.source_id
             LEFT JOIN document_text t ON t.document_id = d.id
             WHERE s.is_current
               AND (?1 IS NULL OR d.language = ?1)
               AND (?2 IS NULL OR d.path GLOB ?2)
               AND (?3 IS NULL OR (s.kind = 'document' AND t.document_id IS NULL) = ?3)
             ORDER BY s.id, d.path",
        )?;
        let mut rows = docs.query(params![query.language, query.path, only_spec])?;
        let mut out = Vec::new();
        while let Some(row) = rows.next()? {
            out.push(DocRow {
                id: row.get(0)?,
                source_id: row.get(1)?,
                path: row.get(2)?,
                dirty: row.get(3)?,
                source: row.get(4)?,
                source_kind: row.get(5)?,
                revision: row.get(6)?,
                indexed_at: row.get(7)?,
                has_text: row.get(8)?,
                size_bytes: row.get(9)?,
                role: stored_role(row, 10)?,
                content_hash: row.get(11)?,
            });
        }
        Ok(out)
    }

    /// Every current local source's checkout that grep may read, by source
    /// id: those with a freshness record that decodes. A file the record
    /// holds no stat for, or a digest (its mtime was racy, too close to the
    /// record's time to tell a later edit by), is left out, so it is read
    /// from stored text. A file from before the records has none.
    fn grep_trees(&self) -> Result<HashMap<i64, Tree>> {
        let has_records: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master
                            WHERE type = 'table' AND name = 'source_freshness')",
            [],
            |row| row.get(0),
        )?;
        let mut trees = HashMap::new();
        if !has_records {
            return Ok(trees);
        }
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.id, s.url, f.head, f.files, f.dirs, f.untracked, f.git_state
             FROM source s JOIN source_freshness f ON f.source_id = s.id
             WHERE s.kind = 'local' AND s.is_current",
        )?;
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let files: Vec<u8> = row.get(3)?;
            let dirs: Vec<u8> = row.get(4)?;
            let untracked: Vec<u8> = row.get(5)?;
            // A record that doesn't decode is as good as none: every file
            // is read from stored text.
            let Ok(snapshot) = Snapshot::decode(
                &self.path,
                row.get(2)?,
                &files,
                &dirs,
                &untracked,
                row.get(6)?,
            ) else {
                continue;
            };
            let files = snapshot
                .files
                .into_iter()
                .filter(|file| file.digest.is_none())
                .filter_map(|file| Some((file.path, file.stat?)))
                .collect();
            trees.insert(
                row.get(0)?,
                Tree {
                    root: PathBuf::from(row.get::<_, String>(1)?),
                    files,
                },
            );
        }
        Ok(trees)
    }

    /// Adds the matching lines of a spec's sections to `matches`, up to
    /// `limit`, each cited as the step that holds it or else its section.
    fn grep_spec(
        &self,
        doc: &DocRow,
        re: &Regex,
        limit: usize,
        matches: &mut Vec<GrepMatch>,
    ) -> Result<()> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT c.id, c.kind, c.start_line, c.end_line, c.number, c.parent_id,
               coalesce(c.text, codecite_lines(t.text, c.start_line, c.end_line))
             FROM chunk c JOIN document d ON d.id = c.document_id
             LEFT JOIN document_text t ON t.document_id = d.id
             WHERE c.document_id = ?1 AND c.kind IN ('section', 'step')
             ORDER BY c.start_line, c.id",
        )?;
        let mut sections: Vec<(i64, SpecSpan, String)> = Vec::new();
        let mut steps: HashMap<i64, Vec<SpecSpan>> = HashMap::new();
        let mut rows = stmt.query([doc.id])?;
        while let Some(row) = rows.next()? {
            let kind: String = row.get(1)?;
            let span = SpecSpan {
                start: row.get(2)?,
                end: row.get(3)?,
                number: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
            };
            let parent: Option<i64> = row.get(5)?;
            match (kind.as_str(), parent) {
                ("step", Some(parent)) => steps.entry(parent).or_default().push(span),
                ("section", _) => sections.push((row.get(0)?, span, row.get(6)?)),
                _ => {}
            }
        }
        // A section whose number no canonical citation can hold, like an
        // appendix's `A.1`, is left out: its match would carry a citation
        // `read` refuses.
        let citable = sections
            .iter()
            .filter(|(_, section, _)| section.number.parse::<SectionNumber>().is_ok());
        for (id, section, text) in citable {
            let section_steps = steps.get(id).map_or(&[][..], Vec::as_slice);
            for (n, line) in (section.start..).zip(file_lines(text)) {
                if matches.len() >= limit {
                    return Ok(());
                }
                if !re.is_match(line) {
                    continue;
                }
                let step = section_steps.iter().find(|s| s.start <= n && n <= s.end);
                let (kind, number, parent) = match step {
                    Some(step) => ("step", &step.number, Some(section.number.clone())),
                    None => ("section", &section.number, None),
                };
                let citation = spec_citation(
                    &doc.source,
                    &doc.revision,
                    kind,
                    Some(number.clone()),
                    parent,
                );
                matches.push(doc.matched(citation, kind, line));
            }
        }
        Ok(())
    }
}

/// A read transaction on the caller's connection, begun before the first
/// read and ended when dropped, so every read through it sees one
/// snapshot. None is begun when the connection is already in a
/// transaction, which is its own snapshot.
struct ReadSnapshot<'a> {
    conn: Option<&'a Connection>,
}

impl<'a> ReadSnapshot<'a> {
    fn begin(conn: &'a Connection) -> Result<ReadSnapshot<'a>> {
        if !conn.is_autocommit() {
            return Ok(ReadSnapshot { conn: None });
        }
        conn.execute_batch("BEGIN DEFERRED")?;
        Ok(ReadSnapshot { conn: Some(conn) })
    }

    /// Whether this grep began the transaction: otherwise the caller's
    /// own is open, whose uncommitted writes other connections can't see.
    fn ours(&self) -> bool {
        self.conn.is_some()
    }
}

impl Drop for ReadSnapshot<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn {
            // It only read, so there is nothing to lose; an error leaves
            // the transaction for SQLite to end with the connection.
            let _ = conn.execute_batch("ROLLBACK");
        }
    }
}

/// Runs `work` over `0..count` in batches of `batch`, on up to `threads`
/// workers that each claim the next batch in order, with per-worker state
/// from `state`, and hands the results to `take` in order, until `take`
/// says to stop or the batches run out. A worker runs at most
/// [`AHEAD_PER_WORKER`] batches per worker ahead of the batch `take` gets
/// next, which bounds what is held out of order.
///
/// When no worker thread can be spawned the batches run on the caller's
/// thread. A worker that panics stops the others, and the panic passes on
/// to the caller once they have returned.
fn ordered_batches<S, T: Send>(
    count: usize,
    threads: usize,
    batch: usize,
    state: impl Fn() -> S + Sync,
    work: impl Fn(&mut S, Range<usize>) -> T + Sync,
    mut take: impl FnMut(Range<usize>, T) -> Result<bool>,
) -> Result<()> {
    let batch = batch.max(1);
    let batches = count.div_ceil(batch);
    let range = |claimed: usize| claimed * batch..count.min(claimed * batch + batch);
    let next = AtomicUsize::new(0);
    let stop = AtomicBool::new(false);
    // The batch `take` gets next, which workers wait on.
    let taken = Mutex::new(0usize);
    let moved = Condvar::new();
    let halt = || {
        stop.store(true, Ordering::Relaxed);
        // Under the lock, so no worker misses the wake between its check
        // and its wait.
        drop(taken.lock().unwrap_or_else(|e| e.into_inner()));
        moved.notify_all();
    };
    let (sent, received) = mpsc::channel::<(usize, T)>();
    std::thread::scope(|scope| {
        let mut spawned = 0;
        for _ in 0..threads {
            let sent = sent.clone();
            let (next, stop, taken, moved) = (&next, &stop, &taken, &moved);
            let (state, work, halt) = (&state, &work, &halt);
            let worker = move || {
                // Stops every worker when this one panics, so none waits
                // for a batch that will never be taken.
                let _guard = PanicHalt(halt);
                let mut state = state();
                loop {
                    let claimed = next.fetch_add(1, Ordering::Relaxed);
                    if claimed >= batches {
                        return;
                    }
                    let mut at = taken.lock().unwrap_or_else(|e| e.into_inner());
                    let ahead = threads.saturating_mul(AHEAD_PER_WORKER);
                    while !stop.load(Ordering::Relaxed) && claimed >= *at + ahead {
                        at = moved.wait(at).unwrap_or_else(|e| e.into_inner());
                    }
                    drop(at);
                    if stop.load(Ordering::Relaxed) {
                        return;
                    }
                    if sent
                        .send((claimed, work(&mut state, range(claimed))))
                        .is_err()
                    {
                        return;
                    }
                }
            };
            if std::thread::Builder::new()
                .spawn_scoped(scope, worker)
                .is_ok()
            {
                spawned += 1;
            } else {
                break;
            }
        }
        drop(sent);
        if spawned == 0 {
            let mut state = state();
            for claimed in 0..batches {
                if take(range(claimed), work(&mut state, range(claimed)))? {
                    break;
                }
            }
            return Ok(());
        }
        let result = (|| {
            let mut early: BTreeMap<usize, T> = BTreeMap::new();
            let mut want = 0;
            // Ends when every worker has returned: all batches sent, or a
            // worker panicked and the rest stopped.
            for (claimed, found) in &received {
                early.insert(claimed, found);
                while let Some(found) = early.remove(&want) {
                    let claimed = want;
                    want += 1;
                    *taken.lock().unwrap_or_else(|e| e.into_inner()) = want;
                    moved.notify_all();
                    if take(range(claimed), found)? {
                        return Ok(());
                    }
                }
            }
            Ok(())
        })();
        halt();
        result
    })
}

/// Calls its function when dropped during a panic.
struct PanicHalt<F: Fn()>(F);

impl<F: Fn()> Drop for PanicHalt<F> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            (self.0)();
        }
    }
}

/// The query's pattern as regex source, escaped when `fixed`; an empty
/// pattern, or one that names a newline, is [`Error::BadPattern`].
fn pattern_source(query: &GrepQuery<'_>) -> Result<String> {
    let bad = |reason: &str| Error::BadPattern {
        pattern: query.pattern.into(),
        reason: reason.into(),
    };
    if query.pattern.is_empty() {
        return Err(bad("it is empty"));
    }
    // Each line is matched without its line ending, so a pattern that
    // names one could never match; ripgrep refuses it too.
    if names_newline(query.pattern, query.fixed) {
        return Err(bad(
            "it holds a newline, and grep matches one line at a time",
        ));
    }
    Ok(if query.fixed {
        regex::escape(query.pattern)
    } else {
        query.pattern.to_owned()
    })
}

/// `source` as a `grep-regex` matcher whose candidate lines include every
/// line [`Scanner::re`] matches on its own, and whether the pattern asserts
/// a line's end.
///
/// The matcher runs over a whole text, with `^` and `$` at each line's
/// ends and no match across a `\n`. A line it sees differs from the line
/// `re` sees only by its ending, `\n` or `\r\n`: a `\r` there matters only
/// to `$`, which [`Scanner::scan`] handles. A `regex` CRLF mode would
/// handle it too, but its `.` then skips every `\r`, which a line can hold
/// elsewhere. `None` when the pattern holds `\A` or `\z`, which mean a
/// line's ends to `re` but the text's to the matcher, or when
/// `grep-regex` refuses it: such a pattern scans line by line.
fn line_matcher(source: &str, ignore_case: bool) -> (Option<RegexMatcher>, bool) {
    let Ok(hir) = regex_syntax::ParserBuilder::new()
        .multi_line(true)
        .case_insensitive(ignore_case)
        .build()
        .parse(source)
    else {
        return (None, false);
    };
    let looks = hir.properties().look_set();
    if looks.contains(Look::Start) || looks.contains(Look::End) {
        return (None, false);
    }
    let ends_lines = looks.contains(Look::EndLF) || looks.contains(Look::EndCRLF);
    let matcher = RegexMatcherBuilder::new()
        .case_insensitive(ignore_case)
        .multi_line(true)
        .line_terminator(Some(b'\n'))
        .build(source)
        .ok();
    (matcher, ends_lines)
}

/// Whether `pattern` holds a line break, or as a regex the escape `\n` or
/// `\r` (a backslash that is not itself escaped, then `n` or `r`).
fn names_newline(pattern: &str, fixed: bool) -> bool {
    if pattern.contains(['\n', '\r']) {
        return true;
    }
    if fixed {
        return false;
    }
    let mut chars = pattern.chars();
    while let Some(c) = chars.next() {
        if c == '\\' && matches!(chars.next(), Some('n' | 'r')) {
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::freshness::tests::Repo;
    use crate::{ChunkRecord, Citation, DocumentRecord, Keyword, SourceRecord};
    use std::fs::{self, File};
    use std::path::Path;
    use std::time::{Duration, SystemTime};

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
    const SHA256: &str = "1a2b3c4d5e6f00000000000000000000000000000000000000000000000000ff";
    const LIB: &str =
        "pub fn validate(jti: &str) -> bool {\n    // JTI must be unique\n    jti.len() > 8\n}\n";
    const CHECK: &str = "export function check(form) {\r\n  return form.token_type_hint === \"access_token\";\r\n}\r\n";
    const TEST: &str = "#[test]\nfn jti_is_checked() {}\n";

    fn source<'a>(
        name: &'a str,
        kind: &'a str,
        revision: &'a str,
        current: bool,
    ) -> SourceRecord<'a> {
        SourceRecord {
            name,
            kind,
            url: "https://example.com",
            revision,
            is_current: current,
            obsoleted_by: None,
            updated_by: None,
            role_globs: None,
        }
    }

    fn code<'a>(
        path: &'a str,
        language: &'a str,
        dirty: bool,
        text: &'a str,
    ) -> DocumentRecord<'a> {
        DocumentRecord {
            path,
            language: Some(language),
            content_hash: path.as_bytes(),
            size_bytes: text.len() as u64,
            dirty,
            text: Some(text),
            // One chunk over the whole file: grep reads the file's text,
            // not its chunks.
            chunks: vec![chunk("window", (1, 1), text, None, &[])],
        }
    }

    fn chunk<'a>(
        kind: &'a str,
        lines: (u32, u32),
        text: &'a str,
        number: Option<&'a str>,
        strength: &'a [Keyword],
    ) -> ChunkRecord<'a> {
        ChunkRecord {
            kind,
            start_line: lines.0,
            end_line: lines.1,
            text,
            number,
            anchor: None,
            title: None,
            parent: None,
            strength,
            symbol: None,
        }
    }

    struct Fixture {
        store: Store,
        dir: tempfile::TempDir,
    }

    impl Fixture {
        fn grep(&self, query: &GrepQuery<'_>) -> Vec<GrepMatch> {
            self.store.grep(query).unwrap()
        }

        fn citations(&self, query: &GrepQuery<'_>) -> Vec<String> {
            self.grep(query).into_iter().map(|m| m.citation).collect()
        }
    }

    fn query(pattern: &str) -> GrepQuery<'_> {
        GrepQuery {
            pattern,
            fixed: false,
            ignore_case: false,
            language: None,
            path: None,
            only: None,
            limit: 50,
            allow_stale: false,
        }
    }

    /// Writes a version of `rfc9449`: section 4.3 on lines 10-14, whose
    /// step 2 is lines 13-14 and starts with `step`, then section 5 on
    /// lines 15-16.
    fn write_spec(store: &mut Store, revision: &str, current: bool, step: &str) {
        let id = store
            .upsert_source(&source("rfc9449", "document", revision, current))
            .unwrap();
        let step_text = format!("{step}\nThe jti is kept.");
        let section_text = format!("4.3.  Checking DPoP Proofs\n\nTo check a proof:\n{step_text}");
        let mut step_chunk = chunk("step", (13, 14), &step_text, Some("2"), &[Keyword::Must]);
        step_chunk.parent = Some(0);
        let doc = DocumentRecord {
            path: "rfc9449",
            language: None,
            content_hash: revision.as_bytes(),
            size_bytes: 1,
            dirty: false,
            text: None,
            chunks: vec![
                chunk(
                    "section",
                    (10, 14),
                    &section_text,
                    Some("4.3"),
                    &[Keyword::Must],
                ),
                step_chunk,
                chunk(
                    "section",
                    (15, 16),
                    "5.  Security\nA jti MUST NOT repeat.",
                    Some("5"),
                    &[],
                ),
                // An appendix: no canonical citation can name it.
                chunk("section", (17, 17), "A.1.  Example jti", Some("A.1"), &[]),
            ],
        };
        store.write_document(id, &doc).unwrap();
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        for doc in [
            code("src/lib.rs", "rust", true, LIB),
            code("web/check.ts", "typescript", false, CHECK),
            code("tests/jti.rs", "rust", false, TEST),
        ] {
            store.write_document(app, &doc).unwrap();
        }
        write_spec(&mut store, SHA256, true, "2. The jti MUST be unique.");
        write_spec(&mut store, &"a".repeat(64), false, "2. The old jti text.");
        store.set_indexed_at(30).unwrap();
        drop(store);
        let store = Store::open_read_only(&dir.path().join("demo.db")).unwrap();
        Fixture { store, dir }
    }

    fn at(path: &str, line: u32) -> String {
        format!("app@{HEAD}:{path}#L{line}")
    }

    #[test]
    fn a_regex_matches_lines_in_index_order() {
        let f = fixture();
        let matches = f.grep(&query(r"jti\.len|jti_is"));
        let citations: Vec<&str> = matches.iter().map(|m| m.citation.as_str()).collect();
        assert_eq!(citations, [at("src/lib.rs", 3), at("tests/jti.rs", 2)]);
        let first = &matches[0];
        assert_eq!(first.kind, "code");
        assert_eq!(first.role, "source");
        assert_eq!(first.dirty, Some(true));
        assert_eq!(first.text, "    jti.len() > 8");
        assert!(matches!(first.citation.parse(), Ok(Citation::Code(_))));
        assert_eq!(matches[1].role, "test");
        assert_eq!(matches[1].dirty, Some(false));
    }

    #[test]
    fn a_regex_class_and_anchors_apply_to_each_line() {
        let f = fixture();
        // `\w+` and the CRLF line ending, which is not part of the line.
        let matches = f.grep(&query(r#"token_type_hint === "\w+";$"#));
        assert_eq!(matches.len(), 1, "{matches:?}");
        assert_eq!(matches[0].citation, at("web/check.ts", 2));
        assert_eq!(
            matches[0].text,
            "  return form.token_type_hint === \"access_token\";"
        );
        // `^` is each line's start, not the file's.
        let starts = f.citations(&GrepQuery {
            only: Some(Scope::Code),
            ..query("^fn ")
        });
        assert_eq!(starts, [at("tests/jti.rs", 2)]);
    }

    #[test]
    fn fixed_reads_the_pattern_as_text() {
        let f = fixture();
        // As a regex, `.` matches any character and `(` opens a group.
        assert!(matches!(
            f.store.grep(&query("validate(")),
            Err(Error::BadPattern { .. })
        ));
        let fixed = GrepQuery {
            fixed: true,
            ..query("validate(jti")
        };
        assert_eq!(f.citations(&fixed), [at("src/lib.rs", 1)]);
        let dot = GrepQuery {
            fixed: true,
            ..query("jti.")
        };
        assert_eq!(f.citations(&dot), [at("src/lib.rs", 3)]);
        let code = GrepQuery {
            only: Some(Scope::Code),
            ..query("jti.")
        };
        assert_eq!(
            f.citations(&code).len(),
            3,
            "a regex `.` matches `:`, `.` and `_`"
        );
    }

    #[test]
    fn ignore_case_matches_any_case() {
        let f = fixture();
        let code = |pattern, ignore_case| GrepQuery {
            ignore_case,
            only: Some(Scope::Code),
            ..query(pattern)
        };
        assert_eq!(f.citations(&code("JTI", false)), [at("src/lib.rs", 2)]);
        assert_eq!(f.grep(&code("JTI", true)).len(), 4);
        let fixed = GrepQuery {
            fixed: true,
            ..code("Must Be", true)
        };
        assert_eq!(f.citations(&fixed), [at("src/lib.rs", 2)]);
    }

    #[test]
    fn a_spec_line_cites_its_step_or_section() {
        let f = fixture();
        let only = |pattern| GrepQuery {
            only: Some(Scope::Spec),
            ..query(pattern)
        };
        let matches = f.grep(&only("jti"));
        let citations: Vec<&str> = matches.iter().map(|m| m.citation.as_str()).collect();
        // Only the current version, a line in step 2 cited as the step, and
        // section 5's line cited as the section.
        assert_eq!(
            citations,
            [
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2",
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2",
                "rfc9449@sha256:1a2b3c4d5e6f#section-5",
            ]
        );
        assert_eq!(matches[0].text, "2. The jti MUST be unique.");
        assert_eq!(matches[0].kind, "step");
        assert_eq!(matches[0].role, "spec");
        assert_eq!(matches[0].dirty, None);
        assert_eq!(matches[2].kind, "section");
        assert!(matches!(matches[0].citation.parse(), Ok(Citation::Spec(_))));
        // A line of the section outside its step cites the section.
        let heading = f.grep(&only("Checking DPoP"));
        assert_eq!(heading.len(), 1);
        assert_eq!(
            heading[0].citation,
            "rfc9449@sha256:1a2b3c4d5e6f#section-4.3"
        );
        assert_eq!(heading[0].kind, "section");
    }

    #[test]
    fn filters_and_the_limit_narrow_the_matches() {
        let f = fixture();
        let by_language = GrepQuery {
            language: Some("typescript"),
            ..query("token")
        };
        assert_eq!(f.citations(&by_language), [at("web/check.ts", 2)]);
        let by_path = GrepQuery {
            path: Some("tests/*"),
            ..query("jti")
        };
        assert_eq!(f.citations(&by_path), [at("tests/jti.rs", 2)]);
        // A spec has no language, so a language filter leaves specs out.
        let rust = GrepQuery {
            language: Some("rust"),
            ..query("jti")
        };
        assert!(f.grep(&rust).iter().all(|m| m.role != "spec"));
        let code = GrepQuery {
            only: Some(Scope::Code),
            ..query("jti")
        };
        assert!(f.grep(&code).iter().all(|m| m.kind == "code"));
        // Code comes first here because its source was stored first, and
        // its files come by path, not in the order they were written.
        let paths: Vec<String> = f
            .citations(&GrepQuery {
                only: Some(Scope::Code),
                ..query("[a-z]")
            })
            .iter()
            .map(|c| {
                c.split(':')
                    .nth(1)
                    .unwrap()
                    .split('#')
                    .next()
                    .unwrap()
                    .to_owned()
            })
            .collect();
        let mut sorted = paths.clone();
        sorted.sort();
        assert_eq!(paths, sorted);
        assert_eq!(paths.first().map(String::as_str), Some("src/lib.rs"));
        assert_eq!(paths.last().map(String::as_str), Some("web/check.ts"));
        let all = f.citations(&query("jti"));
        assert_eq!(all.len(), 6, "{all:?}");
        let limited = GrepQuery {
            limit: 2,
            ..query("jti")
        };
        assert_eq!(f.citations(&limited), all[..2]);
        let limited = GrepQuery {
            limit: 5,
            ..query("jti")
        };
        assert_eq!(f.citations(&limited), all[..5]);
        assert!(
            f.grep(&GrepQuery {
                limit: 0,
                ..query("jti")
            })
            .is_empty()
        );
        assert!(f.grep(&query("nothing matches this")).is_empty());
    }

    #[test]
    fn a_generic_document_line_cites_its_line() {
        let f = fixture();
        let mut store = Store::open_read_write(&f.dir.path().join("demo.db")).unwrap();
        let notes = store
            .upsert_source(&source("notes", "document", SHA256, true))
            .unwrap();
        let text = "# Notes\n\nEvery jti is logged.\n";
        let page = DocumentRecord {
            path: "notes",
            language: Some("markdown"),
            text: Some(text),
            chunks: vec![chunk("section", (1, 3), text, None, &[])],
            ..code("notes", "markdown", false, text)
        };
        store.write_document(notes, &page).unwrap();
        drop(store);
        let matches = f.grep(&query("Every jti"));
        assert_eq!(matches.len(), 1, "{matches:?}");
        let line = &matches[0];
        assert_eq!(line.citation, "notes@sha256:1a2b3c4d5e6f#L3");
        assert!(matches!(line.citation.parse(), Ok(Citation::Document(_))));
        assert_eq!(line.kind, "document");
        assert_eq!(line.role, "docs");
        assert_eq!(line.dirty, None);
        // Not a spec: `only = spec` leaves it out, `only = code` keeps it.
        let only = |scope| {
            f.citations(&GrepQuery {
                only: Some(scope),
                ..query("Every jti")
            })
        };
        assert!(only(Scope::Spec).is_empty());
        assert_eq!(only(Scope::Code), ["notes@sha256:1a2b3c4d5e6f#L3"]);
        // A spec still greps by section and step.
        let spec = f.citations(&GrepQuery {
            only: Some(Scope::Spec),
            ..query("jti MUST be")
        });
        assert_eq!(spec, ["rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2"]);
    }

    #[test]
    fn a_bad_regex_is_an_error_naming_it() {
        let f = fixture();
        let err = f.store.grep(&query("token_type_hint=(\\w+")).unwrap_err();
        let Error::BadPattern { pattern, reason } = &err else {
            panic!("{err:?}");
        };
        assert_eq!(pattern, "token_type_hint=(\\w+");
        assert!(reason.contains("unclosed group"), "{reason}");
        assert_eq!(err.kind(), "bad_pattern");
        assert!(
            err.to_string()
                .starts_with("invalid pattern \"token_type_hint=(\\\\w+\": ")
        );
        // Checked before the index's age.
        backdate(&f.dir.path().join("demo.db"), 31);
        assert!(matches!(
            f.store.grep(&query("(")),
            Err(Error::BadPattern { .. })
        ));
    }

    #[test]
    fn an_empty_pattern_is_an_error() {
        let f = fixture();
        let err = f.store.grep(&query("")).unwrap_err();
        assert!(matches!(err, Error::BadPattern { .. }), "{err:?}");
        assert_eq!(err.to_string(), "invalid pattern \"\": it is empty");
        // A space is something to find.
        assert!(
            !f.grep(&GrepQuery {
                fixed: true,
                ..query(" ")
            })
            .is_empty()
        );
    }

    #[test]
    fn a_pattern_that_names_a_newline_is_an_error() {
        let f = fixture();
        for (pattern, fixed) in [
            ("jti\nlen", false),
            (r"jti\n", false),
            (r"\r?$", false),
            ("a\nb", true),
        ] {
            let err = f
                .store
                .grep(&GrepQuery {
                    fixed,
                    ..query(pattern)
                })
                .unwrap_err();
            assert!(
                err.to_string()
                    .ends_with("it holds a newline, and grep matches one line at a time"),
                "{pattern:?}: {err}"
            );
        }
        // An escaped backslash before `n`, and `\n` as fixed text, are not
        // newlines.
        assert!(!names_newline(r"a\\n", false));
        assert!(!names_newline(r"a\n", true));
        assert!(names_newline(r"a\\\n", false));
    }

    #[test]
    fn a_section_no_citation_can_name_is_left_out() {
        let f = fixture();
        let spec = GrepQuery {
            only: Some(Scope::Spec),
            ..query("Example jti")
        };
        assert!(f.grep(&spec).is_empty());
        // Every spec match reads back.
        for m in f.grep(&GrepQuery {
            only: Some(Scope::Spec),
            ..query("jti")
        }) {
            assert!(!m.citation.contains("A.1"), "{}", m.citation);
        }
    }

    #[test]
    fn a_stale_index_is_refused_unless_allowed() {
        let f = fixture();
        backdate(&f.dir.path().join("demo.db"), 31);
        let err = f.store.grep(&query("jti")).unwrap_err();
        assert!(matches!(err, Error::StaleIndex { .. }), "{err:?}");
        let stale = GrepQuery {
            allow_stale: true,
            ..query("jti")
        };
        assert!(!f.grep(&stale).is_empty());
    }

    #[test]
    fn a_long_line_is_held_to_the_snippet_budget() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        // A two-byte `é` across the budget, as in a minified file.
        let long = format!("jti{}\nshort jti\n", "é".repeat(MAX_SNIPPET_BYTES));
        store
            .write_document(app, &code("min.js", "javascript", false, &long))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        let matches = store.grep(&query("jti")).unwrap();
        let cut = &matches[0];
        assert!(cut.truncated);
        // An exact prefix of the line, ending on a character boundary, with
        // no marker.
        assert_eq!(cut.text.len(), MAX_SNIPPET_BYTES - 1);
        assert!(long.starts_with(&cut.text));
        assert_eq!(matches[1].text, "short jti");
        assert!(!matches[1].truncated);
    }

    #[test]
    fn json_has_the_documented_shape() {
        let f = fixture();
        let code = serde_json::to_value(&f.grep(&query("jti\\.len"))[0]).unwrap();
        let keys: Vec<&String> = code.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "citation",
                "dirty",
                "indexed_at",
                "kind",
                "role",
                "text",
                "truncated"
            ]
        );
        let spec = GrepQuery {
            only: Some(Scope::Spec),
            ..query("jti")
        };
        let spec = serde_json::to_value(&f.grep(&spec)[0]).unwrap();
        assert!(spec.get("dirty").is_none(), "{spec}");
        let results = serde_json::to_value(GrepResults { matches: vec![] }).unwrap();
        assert_eq!(results, serde_json::json!({"matches": []}));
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

    /// The lines the scan before ripgrep's crates matched: `regex` on each
    /// line of `text`, without its line ending.
    fn line_by_line(re: &Regex, text: &str) -> Vec<(u64, String)> {
        (1..)
            .zip(file_lines(text))
            .filter(|(_, line)| re.is_match(line))
            .map(|(n, line)| (n, line.to_owned()))
            .collect()
    }

    #[test]
    fn the_searcher_matches_the_lines_regex_matches_line_by_line() {
        let texts = [
            "",
            "\n",
            "a\n\n",
            "x\r\ny\r\n",
            "x\r\r\nx\r",
            "a\rb\nab\n",
            "\u{feff}fn main() {}\nfn other() {}",
            "Jti JTI jti\nΣίσυφος σίσυφος\n\nend",
            "tab\there\n  lead\ntrail  \n-\n",
            "foo bar\nbarfoo\nfoo\r\n",
        ];
        let patterns = [
            ("x", false, false),
            ("x$", false, false),
            ("^x$", false, false),
            ("x.", false, false),
            (r"x\s", false, false),
            (r"\s$", false, false),
            ("^$", false, false),
            ("^", false, false),
            ("$", false, false),
            (r"\Ax", false, false),
            (r"x\b", false, false),
            (r"(?R)x.$", false, false),
            (r"(?R)^x", false, false),
            ("é$", false, true),
            (" x", true, false),
            (r"x\z", false, false),
            (r"(?-m)^x$", false, false),
            (r"(?m)^foo", false, false),
            (r"[^a]$", false, false),
            (r"\bfoo\b", false, false),
            (r"-\B", false, false),
            ("a.b", false, false),
            (r"\x0A", false, false),
            (r"[\x00-\x1f]", false, false),
            ("jti", false, true),
            ("σίσυφος", false, true),
            (r"\w+\(\)", false, false),
            ("fn main()", true, false),
            ("foo bar", true, true),
            ("\u{feff}fn", false, false),
        ];
        // And every text of up to five characters from an alphabet of line
        // breaks, spaces, a word character and a two-byte one.
        let mut short = vec![String::new()];
        let mut last = vec![String::new()];
        for _ in 0..5 {
            last = last
                .iter()
                .flat_map(|text| ['x', '\r', '\n', ' ', 'é'].map(|c| format!("{text}{c}")))
                .collect();
            short.extend(last.iter().cloned());
        }
        let texts = texts.into_iter().chain(short.iter().map(String::as_str));
        let texts: Vec<&str> = texts.collect();
        for (pattern, fixed, ignore_case) in patterns {
            let query = GrepQuery {
                fixed,
                ignore_case,
                ..query(pattern)
            };
            let scanner = Scanner::new(&query, usize::MAX).unwrap();
            let mut searcher = Scanner::searcher();
            for &text in &texts {
                let found: Vec<(u64, String)> = scanner
                    .scan(&mut searcher, text.as_bytes())
                    .unwrap()
                    .into_iter()
                    .map(|line| (line.n, line.text))
                    .collect();
                assert_eq!(
                    found,
                    line_by_line(&scanner.re, text),
                    "{pattern:?} on {text:?}"
                );
            }
        }
        // `\A` and `\z` mean each line's ends, so they scan line by line.
        let anchored = Scanner::new(&query(r"\Ax"), 5).unwrap();
        assert!(anchored.matcher.is_none());
        assert!(Scanner::new(&query("x$"), 5).unwrap().matcher.is_some());
    }

    #[test]
    fn a_line_that_is_not_utf8_gives_no_lines() {
        let scanner = Scanner::new(&query("jti"), 5).unwrap();
        let mut searcher = Scanner::searcher();
        assert!(scanner.scan(&mut searcher, b"jti \xff\n").is_none());
        // Only a matching line is checked.
        let lines = scanner.scan(&mut searcher, b"\xff\njti\n").unwrap();
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].n, 2);
    }

    #[test]
    fn many_threads_give_the_matches_one_thread_gives() {
        let f = fixture();
        let queries = [
            query("jti"),
            query("[a-z]"),
            query("nothing matches this"),
            GrepQuery {
                ignore_case: true,
                ..query("JTI")
            },
            GrepQuery {
                fixed: true,
                ..query("jti.")
            },
            GrepQuery {
                only: Some(Scope::Spec),
                ..query("jti")
            },
            GrepQuery {
                only: Some(Scope::Code),
                ..query("^fn ")
            },
            GrepQuery {
                path: Some("tests/*"),
                ..query("jti")
            },
            GrepQuery {
                language: Some("typescript"),
                ..query("token")
            },
        ];
        for base in queries {
            for limit in [1, 2, 3, 5, 50] {
                let q = GrepQuery {
                    limit,
                    ..base.clone()
                };
                let one = f.store.grep_on(&q, 1, BATCH).unwrap();
                for (threads, batch) in [(2, 1), (4, 1), (3, 2), (8, 64)] {
                    assert_eq!(
                        f.store.grep_on(&q, threads, batch).unwrap(),
                        one,
                        "{q:?} on {threads} threads, {batch} to a batch"
                    );
                }
            }
        }
    }

    #[test]
    fn a_missing_text_is_an_error_on_any_number_of_threads() {
        let f = fixture();
        rusqlite::Connection::open(f.dir.path().join("demo.db"))
            .unwrap()
            .execute(
                "DELETE FROM document_text WHERE document_id =
                   (SELECT id FROM document WHERE path = 'tests/jti.rs')",
                [],
            )
            .unwrap();
        for threads in [1, 4] {
            let err = f.store.grep_on(&query("jti"), threads, 1).unwrap_err();
            assert!(
                err.to_string()
                    .contains("it holds no text for tests/jti.rs"),
                "{err}"
            );
            // Matches before it in index order come back without reaching it.
            let first = GrepQuery {
                limit: 1,
                ..query("jti")
            };
            assert_eq!(
                f.store.grep_on(&first, threads, 1).unwrap()[0].citation,
                at("src/lib.rs", 1)
            );
        }
    }

    #[test]
    fn grep_threads_is_recorded_or_the_machines() {
        let f = fixture();
        let machine = std::thread::available_parallelism().map_or(1, usize::from);
        assert_eq!(f.store.grep_threads().unwrap(), machine);
        let store = Store::open_read_write(&f.dir.path().join("demo.db")).unwrap();
        store.set_grep_threads(Some(3)).unwrap();
        assert_eq!(f.store.grep_threads().unwrap(), 3);
        store.set_grep_threads(None).unwrap();
        assert_eq!(f.store.grep_threads().unwrap(), machine.min(256));
        // A huge setting is held to the cap.
        store.set_grep_threads(Some(u32::MAX)).unwrap();
        assert_eq!(f.store.grep_threads().unwrap(), MAX_GREP_THREADS as usize);
    }

    #[test]
    fn an_index_run_committing_mid_grep_changes_nothing_it_sees() {
        let queries = [
            query("jti"),
            GrepQuery {
                limit: 2,
                ..query("jti")
            },
        ];
        for q in queries {
            // Each fixture is indexed at its own second, so compare what
            // tells a match apart.
            let seen = |matches: Vec<GrepMatch>| -> Vec<(String, String)> {
                matches.into_iter().map(|m| (m.citation, m.text)).collect()
            };
            let before = seen(fixture().grep(&q));
            for (threads, batch) in [(1, BATCH), (4, 1), (2, 2)] {
                let f = fixture();
                let path = f.dir.path().join("demo.db");
                // Once the list is read: one file rewritten, another's text
                // gone, as a run that changed and deleted them would leave
                // them.
                let commit = || {
                    rusqlite::Connection::open(&path)
                        .unwrap()
                        .execute_batch(
                            "UPDATE document SET content_hash = x'00' WHERE path = 'src/lib.rs';
                             UPDATE document_text SET text = 'pub fn rewritten_jti() {}\n'
                               WHERE document_id = (SELECT id FROM document WHERE path = 'src/lib.rs');
                             DELETE FROM document_text WHERE document_id =
                               (SELECT id FROM document WHERE path = 'tests/jti.rs');",
                        )
                        .unwrap();
                };
                let during = seen(f.store.grep_listed(&q, threads, batch, &commit).unwrap());
                assert_eq!(during, before, "{threads} threads, {batch} to a batch");
                // The next grep sees the commit.
                let after = f.store.grep_on(&q, threads, batch);
                assert!(
                    after.is_err() || after.unwrap().iter().any(|m| m.text.contains("rewritten")),
                    "{threads} threads"
                );
            }
        }
    }

    #[test]
    fn ordered_batches_hand_over_every_batch_in_order_and_stop_early() {
        for (threads, batch) in [(1, 1), (3, 1), (8, 3), (64, 2)] {
            let mut seen = Vec::new();
            ordered_batches(
                50,
                threads,
                batch,
                || (),
                |(), range: Range<usize>| range.collect::<Vec<_>>(),
                |range, items| {
                    assert_eq!(items, range.collect::<Vec<_>>());
                    seen.extend(items);
                    Ok(false)
                },
            )
            .unwrap();
            assert_eq!(seen, (0..50).collect::<Vec<_>>(), "{threads}, {batch}");
            let mut first = Vec::new();
            ordered_batches(
                50,
                threads,
                batch,
                || (),
                |(), range: Range<usize>| range.collect::<Vec<_>>(),
                |_, items| {
                    first.extend(items);
                    Ok(first.len() >= 7)
                },
            )
            .unwrap();
            assert_eq!(first[..7], [0, 1, 2, 3, 4, 5, 6]);
        }
    }

    #[test]
    fn a_worker_that_panics_fails_the_grep_instead_of_hanging_it() {
        let (done, wait) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let outcome = std::panic::catch_unwind(|| {
                ordered_batches(
                    1000,
                    4,
                    1,
                    || (),
                    |(), range: Range<usize>| {
                        assert!(range.start != 3, "batch 3 fails");
                        range.start
                    },
                    |_, _| Ok(false),
                )
            });
            done.send(outcome.is_err()).unwrap();
        });
        let panicked = wait
            .recv_timeout(Duration::from_secs(30))
            .expect("the grep hung");
        assert!(panicked);
    }

    /// A checkout indexed as the local source `app`, with each file's
    /// stored text as given, and a git source `lib` holding `src/lib.rs`.
    /// Every file's mtime is an hour old, so none is racy, unless named in
    /// `fresh`.
    struct Checkout {
        repo: Repo,
        dir: tempfile::TempDir,
        store: Store,
    }

    impl Checkout {
        fn new(files: &[(&str, &str, &str)], fresh: &[&str]) -> Checkout {
            let repo = Repo::new();
            for (path, on_disk, _) in files {
                repo.write(path, on_disk);
            }
            repo.commit();
            let hour_ago = SystemTime::now() - Duration::from_secs(3600);
            for (path, _, _) in files {
                if !fresh.contains(path) {
                    File::open(repo.root().join(path))
                        .unwrap()
                        .set_modified(hour_ago)
                        .unwrap();
                }
            }
            let dir = tempfile::tempdir().unwrap();
            let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
            let root = repo.root().to_str().unwrap();
            let app = store
                .upsert_source(&SourceRecord {
                    url: root,
                    ..source("app", "local", HEAD, true)
                })
                .unwrap();
            let snapshot = Snapshot::take(repo.root()).unwrap();
            store.set_freshness(app, Some(&snapshot)).unwrap();
            for (path, _, stored) in files {
                store
                    .write_document(app, &code(path, "rust", false, stored))
                    .unwrap();
            }
            // A git source whose files sit at the same paths in the same
            // root: never read from there.
            let lib = store
                .upsert_source(&SourceRecord {
                    url: root,
                    ..source("lib", "git", HEAD, true)
                })
                .unwrap();
            let (path, _, stored) = files[0];
            store
                .write_document(lib, &code(path, "rust", false, stored))
                .unwrap();
            store.set_indexed_at(30).unwrap();
            drop(store);
            let store = Store::open_read_only(&dir.path().join("demo.db")).unwrap();
            Checkout { repo, dir, store }
        }

        /// Each match's citation path and text.
        fn grep(&self, pattern: &str) -> Vec<(String, String)> {
            let mut out = Vec::new();
            for threads in [1, 3] {
                let found: Vec<(String, String)> = self
                    .store
                    .grep_on(&query(pattern), threads, 1)
                    .unwrap()
                    .into_iter()
                    .map(|m| (m.citation.split('#').next().unwrap().to_owned(), m.text))
                    .collect();
                if threads > 1 {
                    assert_eq!(found, out, "threads disagree on {pattern:?}");
                }
                out = found;
            }
            out
        }
    }

    fn app(path: &str) -> String {
        format!("app@{HEAD}:{path}")
    }

    fn lib(path: &str) -> String {
        format!("lib@{HEAD}:{path}")
    }

    /// The checkout's text and the stored text differ in one letter, with
    /// the same size, so a match says which was read.
    const ON_DISK: &str = "fn tree() {}\n";
    const STORED: &str = "fn tred() {}\n";

    #[test]
    fn an_unchanged_file_is_read_from_the_checkout() {
        let c = Checkout::new(&[("src/a.rs", ON_DISK, STORED)], &[]);
        // Only the git source's copy is read from stored text.
        assert_eq!(
            c.grep("fn tre"),
            [
                (app("src/a.rs"), "fn tree() {}".to_owned()),
                (lib("src/a.rs"), "fn tred() {}".to_owned()),
            ]
        );
        let _ = (&c.repo, &c.dir);
    }

    #[test]
    fn a_file_changed_since_indexing_is_read_from_stored_text() {
        let c = Checkout::new(
            &[
                ("src/a.rs", ON_DISK, STORED),
                ("src/b.rs", ON_DISK, STORED),
                ("src/c.rs", ON_DISK, STORED),
                ("src/d.rs", ON_DISK, STORED),
            ],
            &[],
        );
        // An edit: new content, and a later mtime.
        c.repo.write("src/a.rs", "fn tree() { edited }\n");
        // Only the mtime moves.
        c.repo.touch("src/b.rs");
        // Gone, or a symlink to the same text.
        fs::remove_file(c.repo.root().join("src/c.rs")).unwrap();
        fs::remove_file(c.repo.root().join("src/d.rs")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            c.repo.root().join("src/x.rs"),
            c.repo.root().join("src/d.rs"),
        )
        .unwrap();
        c.repo.write("src/x.rs", ON_DISK);
        let found = c.grep("fn tre");
        let stored = |path: &str| (app(path), "fn tred() {}".to_owned());
        assert_eq!(
            found,
            [
                stored("src/a.rs"),
                stored("src/b.rs"),
                stored("src/c.rs"),
                stored("src/d.rs"),
                (lib("src/a.rs"), "fn tred() {}".to_owned()),
            ]
        );
    }

    #[test]
    fn a_racy_or_resized_file_is_read_from_stored_text() {
        // `src/a.rs` was written too close to the record to trust its
        // mtime; `src/b.rs`'s stored text has another size than the file.
        let c = Checkout::new(
            &[
                ("src/a.rs", ON_DISK, STORED),
                ("src/b.rs", "fn tree() { longer }\n", STORED),
            ],
            &["src/a.rs"],
        );
        assert_eq!(
            c.grep("fn tre"),
            [
                (app("src/a.rs"), "fn tred() {}".to_owned()),
                (app("src/b.rs"), "fn tred() {}".to_owned()),
                (lib("src/a.rs"), "fn tred() {}".to_owned()),
            ]
        );
    }

    #[test]
    fn a_checkout_line_that_is_not_utf8_reads_the_stored_text() {
        let c = Checkout::new(&[("src/a.rs", ON_DISK, STORED)], &[]);
        // Same size and mtime, other bytes: as an edit that kept both.
        let path = c.repo.root().join("src/a.rs");
        let mtime = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, b"fn tre\xff() {}\n").unwrap();
        File::open(&path).unwrap().set_modified(mtime).unwrap();
        assert_eq!(
            c.grep("fn tre")[0],
            (app("src/a.rs"), "fn tred() {}".to_owned())
        );
    }

    #[test]
    fn an_edit_that_keeps_size_and_mtime_is_not_seen() {
        // The check is size and mtime, as git's is for files it isn't
        // racy about: an edit that keeps both (`touch -r`, `cp -p`,
        // `rsync -t`) and stays UTF-8 is read from the checkout, where
        // `read` returns the stored text. The docs say so.
        let c = Checkout::new(&[("src/a.rs", ON_DISK, ON_DISK)], &[]);
        let path = c.repo.root().join("src/a.rs");
        let mtime = fs::metadata(&path).unwrap().modified().unwrap();
        fs::write(&path, "fn tref() {}\n").unwrap();
        File::open(&path).unwrap().set_modified(mtime).unwrap();
        assert_eq!(
            c.grep("fn tre")[0],
            (app("src/a.rs"), "fn tref() {}".to_owned())
        );
    }
}
