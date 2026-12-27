//! Grepping a corpus: the lines of its stored text that match an exact
//! string or a regular expression, each cited, in index order.

use std::collections::HashMap;

use regex::{Regex, RegexBuilder};
use rusqlite::{OptionalExtension, ToSql};
use schemars::JsonSchema;
use serde::Serialize;

use super::read::{byte_prefix, file_lines};
use super::search::{
    MAX_SNIPPET_BYTES, ResultLimit, Scope, check_excludes, check_paths, code_citation,
    document_citation, glob_clauses, glob_values, single_path, spec_citation,
};
use super::{Store, stored_role};
use crate::{Error, Result, Role, SectionNumber};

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
    /// Only documents whose path matches any of these globs (SQLite
    /// `GLOB`: `*` matches any run of characters, `/` included, and case
    /// matters); none keeps every path. A glob has no `{a,b}`
    /// alternatives: one is [`Error::BadPath`], and so are a glob longer
    /// than [`MAX_PATH_GLOB_BYTES`](super::MAX_PATH_GLOB_BYTES) and more
    /// than [`MAX_PATH_GLOBS`](super::MAX_PATH_GLOBS) globs.
    pub path: &'a [String],
    /// Leave out the documents whose path matches any of these globs, read
    /// as `path`'s are. With `path`, a document must match one of its
    /// globs and none of these. One with `{a,b}` alternatives is
    /// [`Error::BadPath`], and so are more than [`MAX_PATH_GLOBS`](super::MAX_PATH_GLOBS) of them.
    pub exclude: &'a [String],
    /// Leave out test code: the documents whose role is `test`, and in any
    /// other file the lines of the chunks the index marks as tests, such
    /// as a Rust `#[test]` function. A corpus indexed before chunks had a
    /// role of their own marks none, so there only the test files are left
    /// out.
    pub no_tests: bool,
    /// Only specs or only code. Without it, a grep covers both.
    pub only: Option<Scope>,
    /// The most matches to return.
    pub limit: u32,
    /// Grep an index older than its maximum age instead of refusing it.
    pub allow_stale: bool,
}

/// The most text, in bytes, a grep reads past its last returned match to
/// count the matches it left out. A full scan of a large corpus takes
/// seconds where a grep that stops at its limit takes tens of milliseconds,
/// so the count is bounded: past this much text it stops, and
/// [`GrepResults::total_is_lower_bound`] says so.
///
/// The MCP `grep` tool's description and that field's doc comment state
/// this size, and a test in `codecite-mcp` holds them to it. So do
/// `docs/design.md`, `docs/reference/queries.md` and
/// `docs/reference/agents.md`, which no test reads: change them with it.
pub const GREP_COUNT_BYTES: usize = 32 * 1024 * 1024;

/// The matching lines, in index order: what `codecite grep --json` prints
/// and the MCP `grep` tool returns, as the same JSON.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct GrepResults {
    /// The matching lines, at most the query's `limit`; none when nothing
    /// matched. When `total` is larger than this list is long, or
    /// `total_is_lower_bound` is set, lines were left out.
    pub matches: Vec<GrepMatch>,
    /// How many lines matched, those in `matches` included: every one in
    /// the corpus, unless `total_is_lower_bound` is set.
    pub total: usize,
    /// Whether counting stopped before the end of the corpus, 32 MiB of
    /// text past the last line in `matches`, so that the corpus holds
    /// `total` matching lines or more.
    pub total_is_lower_bound: bool,
    /// The limit the grep ran with, when the one asked for was over the
    /// corpus's `max_results` and so was lowered to it. Left out when the
    /// limit was served as asked.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub limit_lowered_to: Option<u32>,
    /// True when the query's `path` and `exclude` together keep no
    /// indexed file, so nothing was searched: the globs are wrong for
    /// this corpus, which is not the same as no match in files that
    /// exist. Left out otherwise.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub path_keeps_no_file: bool,
}

/// A grep as it runs: the matches kept, the count, and what counting past
/// the limit has read.
struct Scan<'a> {
    re: &'a Regex,
    /// The most matches to keep.
    limit: usize,
    /// The most bytes to read once `limit` matches are kept.
    budget: usize,
    matches: Vec<GrepMatch>,
    total: usize,
    /// The bytes read since `limit` matches were kept.
    counted: usize,
    /// Whether the budget ran out with a line still unread.
    stopped: bool,
    /// The lookup of a file's test chunks, whose lines are skipped. `None`
    /// when the query keeps them, or the corpus marks none.
    test_spans: Option<rusqlite::CachedStatement<'a>>,
}

impl Scan<'_> {
    /// Whether `line` is to be read: always while matches are still kept,
    /// and after that until the budget is spent, which ends the scan.
    fn reads(&mut self, line: &str) -> bool {
        if self.matches.len() < self.limit {
            return true;
        }
        if self.counted >= self.budget {
            self.stopped = true;
            return false;
        }
        // The line and its line ending.
        self.counted = self.counted.saturating_add(line.len() + 1);
        true
    }

    /// Counts a matching line, and keeps what `cite` makes of it while
    /// there is room.
    fn found(&mut self, cite: impl FnOnce() -> GrepMatch) {
        self.total += 1;
        if self.matches.len() < self.limit {
            self.matches.push(cite());
        }
    }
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
    path: String,
    dirty: bool,
    source: String,
    source_kind: String,
    revision: String,
    indexed_at: String,
    /// Whether the document is stored with its text: every file, and a
    /// fetched document that is not a spec.
    has_text: bool,
    /// What the document is for, as the write path stored it.
    role: Role,
}

impl DocRow {
    /// A fetched document: a spec, or a generic page with its text.
    fn is_fetched(&self) -> bool {
        self.source_kind == "document"
    }

    /// A match on this document's line, cited as `citation`.
    fn matched(&self, citation: String, kind: &str, line: &str) -> GrepMatch {
        let (text, truncated) = byte_prefix(line, MAX_SNIPPET_BYTES);
        GrepMatch {
            citation,
            kind: kind.into(),
            role: self.role.as_str(),
            indexed_at: self.indexed_at.clone(),
            dirty: (!self.is_fetched()).then_some(self.dirty),
            text: text.to_owned(),
            truncated,
        }
    }
}

/// A spec section's or step's place, as `grep` cites it.
struct SpecSpan {
    start: u32,
    end: u32,
    number: String,
}

impl Store {
    /// Returns at most `query.limit` lines that match `query.pattern`, in
    /// index order: sources in the order they were stored, then their
    /// documents by path, then lines. Nothing is scored.
    ///
    /// A code file's stored text, which `read` cites, is matched line by
    /// line, and each match cites its one line; so is a fetched document
    /// that is not a spec, cited by its lines. A spec has no stored text, so
    /// its sections are matched instead; a line inside one of a section's
    /// steps cites the step, any other line the section. A section whose
    /// number no canonical citation can hold is skipped.
    /// Only the current version of each document is grepped.
    ///
    /// Once the limit is reached the scan goes on, only counting, so
    /// [`GrepResults::total`] says how many lines matched. It reads at most
    /// [`GREP_COUNT_BYTES`] more text; if the corpus has more than that
    /// left, the total is a lower bound and
    /// [`GrepResults::total_is_lower_bound`] is set.
    ///
    /// A pattern that is empty, holds a newline (or `\n`, `\r`) or is not a
    /// valid regular expression is [`Error::BadPattern`], and a `query.path`
    /// or a `query.exclude` glob with `{a,b}` alternatives is
    /// [`Error::BadPath`], as are more than [`MAX_PATH_GLOBS`](super::MAX_PATH_GLOBS) of either.
    /// An index older than
    /// its maximum age is [`Error::StaleIndex`] unless `query.allow_stale`
    /// is set. A `query.limit` above the corpus's [`Store::max_results`]
    /// is lowered to it, and [`GrepResults::limit_lowered_to`] says so.
    /// When nothing matched, [`GrepResults::path_keeps_no_file`] says
    /// whether `query.path` and `query.exclude` kept any file to scan.
    pub fn grep(&self, query: &GrepQuery<'_>) -> Result<GrepResults> {
        self.grep_at(query, self.result_limit(Some(query.limit))?)
    }

    /// [`Store::grep`] at a `limit` already resolved
    /// ([`Store::result_limit`]), which replaces `query.limit`: for a
    /// caller whose own caller may have left the limit out.
    pub fn grep_at(&self, query: &GrepQuery<'_>, limit: ResultLimit) -> Result<GrepResults> {
        self.grep_within(query, limit, GREP_COUNT_BYTES)
    }

    /// [`Store::grep_at`], counting through at most `budget` bytes of text
    /// past the last match it returns.
    fn grep_within(
        &self,
        query: &GrepQuery<'_>,
        limit: ResultLimit,
        budget: usize,
    ) -> Result<GrepResults> {
        let re = pattern(query)?;
        check_paths(query.path)?;
        check_excludes(query.exclude)?;
        self.check_fresh(query.allow_stale)?;
        let only_spec = query.only.map(|scope| scope == Scope::Spec);
        let mut scan = Scan {
            re: &re,
            limit: usize::try_from(limit.limit).unwrap_or(usize::MAX),
            budget,
            matches: Vec::new(),
            total: 0,
            counted: 0,
            stopped: false,
            test_spans: self.test_lookup(query)?,
        };
        // Without the text, which a sort would otherwise copy for every
        // file before the first one is scanned.
        let mut docs = self.conn.prepare_cached(&documents_sql(query))?;
        let path = single_path(query.path);
        let mut values: Vec<&dyn ToSql> = vec![&query.language, &path, &only_spec];
        values.extend(glob_values(query.path, query.exclude));
        let mut rows = docs.query(&values[..])?;
        while let Some(row) = rows.next()? {
            let doc = DocRow {
                id: row.get(0)?,
                path: row.get(1)?,
                dirty: row.get(2)?,
                source: row.get(3)?,
                source_kind: row.get(4)?,
                revision: row.get(5)?,
                indexed_at: row.get(6)?,
                has_text: row.get(7)?,
                role: stored_role(row, 8)?,
            };
            // Past the limit the scan only counts, and the count is best
            // effort: a file with no stored text there ends it as a lower
            // bound. It fails the call only while matches are still kept.
            // Any other error, such as one from SQLite, still fails it.
            let counting = scan.matches.len() >= scan.limit;
            let scanned = if doc.is_fetched() && !doc.has_text {
                self.grep_spec(&doc, &mut scan)
            } else {
                self.grep_code(&doc, &mut scan)
            };
            match scanned {
                Err(Error::InvalidCorpus { .. }) if counting => scan.stopped = true,
                scanned => scanned?,
            }
            if scan.stopped {
                break;
            }
        }
        drop(rows);
        // Looked up only when nothing matched, so a grep that finds a line
        // pays nothing for it.
        let path_keeps_no_file =
            scan.total == 0 && self.path_keeps_no_file(query.path, query.exclude)?;
        Ok(GrepResults {
            matches: scan.matches,
            total: scan.total,
            total_is_lower_bound: scan.stopped,
            limit_lowered_to: limit.lowered_to,
            path_keeps_no_file,
        })
    }

    /// The lookup of a scanned file's test chunks ([`TEST_SPANS`]), run
    /// once per file: prepared only when `query` leaves tests out of a
    /// corpus that marks them, so any other grep makes no such lookup.
    fn test_lookup(&self, query: &GrepQuery<'_>) -> Result<Option<rusqlite::CachedStatement<'_>>> {
        if !(query.no_tests && self.chunk_roles) {
            return Ok(None);
        }
        Ok(Some(self.conn.prepare_cached(TEST_SPANS)?))
    }

    /// Scans a code file's lines, or a generic fetched document's.
    fn grep_code(&self, doc: &DocRow, scan: &mut Scan<'_>) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT text FROM document_text WHERE document_id = ?1")?;
        let text: Option<String> = stmt.query_row([doc.id], |row| row.get(0)).optional()?;
        let text = text.ok_or_else(|| Error::InvalidCorpus {
            path: self.path.clone(),
            reason: format!("it holds no text for {}; re-run codecite index", doc.path),
        })?;
        let tests = match &mut scan.test_spans {
            Some(spans) if !doc.is_fetched() => test_spans(spans, doc.id)?,
            _ => Vec::new(),
        };
        // The first span that ends at or after the line: the spans are
        // apart and in line order, as the lines are.
        let mut span = 0;
        for (n, line) in (1..).zip(file_lines(&text)) {
            while tests.get(span).is_some_and(|&(_, end)| end < n) {
                span += 1;
            }
            // A skipped line is read like any other: past the limit it
            // counts toward the budget, so test code can't carry the scan
            // beyond it.
            if !scan.reads(line) {
                break;
            }
            if tests.get(span).is_some_and(|&(start, _)| start <= n) {
                continue;
            }
            if scan.re.is_match(line) {
                scan.found(|| {
                    let (citation, kind) = if doc.is_fetched() {
                        (
                            document_citation(&doc.source, &doc.revision, n, n),
                            "document",
                        )
                    } else {
                        (
                            code_citation(&doc.source, &doc.revision, &doc.path, n, n),
                            "code",
                        )
                    };
                    doc.matched(citation, kind, line)
                });
            }
        }
        Ok(())
    }

    /// Scans the lines of a spec's sections, each match cited as the step
    /// that holds it or else its section.
    fn grep_spec(&self, doc: &DocRow, scan: &mut Scan<'_>) -> Result<()> {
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
        // A section whose number no canonical citation can hold, neither a
        // section's `4.3` nor an appendix's `A.1`, is left out: its match
        // would carry a citation `read` refuses.
        let citable = sections
            .iter()
            .filter(|(_, section, _)| section.number.parse::<SectionNumber>().is_ok());
        for (id, section, text) in citable {
            let section_steps = steps.get(id).map_or(&[][..], Vec::as_slice);
            for (n, line) in (section.start..).zip(file_lines(text)) {
                if !scan.reads(line) {
                    return Ok(());
                }
                if !scan.re.is_match(line) {
                    continue;
                }
                scan.found(|| {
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
                    doc.matched(citation, kind, line)
                });
            }
        }
        Ok(())
    }
}

/// The lines of the chunks of document `?1` that are test code inside a
/// file that is not a test file (#528), in line order.
const TEST_SPANS: &str = "SELECT start_line, end_line FROM chunk
     WHERE document_id = ?1 AND role = 'test'
     ORDER BY start_line, end_line";

/// The line spans of the test chunks of the document `id`, merged where
/// they overlap or touch (a test module's chunk holds its functions'), so
/// they are apart and in line order.
fn test_spans(stmt: &mut rusqlite::CachedStatement<'_>, id: i64) -> Result<Vec<(u32, u32)>> {
    let mut spans: Vec<(u32, u32)> = Vec::new();
    let mut rows = stmt.query([id])?;
    while let Some(row) = rows.next()? {
        let (start, end): (u32, u32) = (row.get(0)?, row.get(1)?);
        match spans.last_mut() {
            Some(last) if start <= last.1.saturating_add(1) => last.1 = last.1.max(end),
            _ => spans.push((start, end)),
        }
    }
    Ok(spans)
}

/// The statement that lists the documents a grep scans, in index order.
/// Several paths and the excludes are clauses bound from `?4` on
/// ([`glob_clauses`]), and leaving out tests is one more on the document's
/// role. A grep with none of them, or with one path, gets the same text
/// every time, so it runs the statement it always did.
fn documents_sql(query: &GrepQuery<'_>) -> String {
    let mut narrowed = glob_clauses(query.path, query.exclude.len(), 4);
    if query.no_tests {
        narrowed.push_str(" AND d.role IS NOT 'test'");
    }
    format!(
        "SELECT d.id, d.path, d.dirty, s.name, s.kind, s.revision,
           s.indexed_at, t.document_id IS NOT NULL, d.role
         FROM document d JOIN source s ON s.id = d.source_id
         LEFT JOIN document_text t ON t.document_id = d.id
         WHERE s.is_current
           AND (?1 IS NULL OR d.language = ?1)
           AND (?2 IS NULL OR d.path GLOB ?2)
           AND (?3 IS NULL OR (s.kind = 'document' AND t.document_id IS NULL) = ?3)
           {narrowed}
         ORDER BY s.id, d.path"
    )
}

/// The query's pattern as a regex: escaped when `fixed`, and matching any
/// case when `ignore_case`.
fn pattern(query: &GrepQuery<'_>) -> Result<Regex> {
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
    let source = if query.fixed {
        regex::escape(query.pattern)
    } else {
        query.pattern.to_owned()
    };
    RegexBuilder::new(&source)
        .case_insensitive(query.ignore_case)
        .build()
        .map_err(|err| Error::BadPattern {
            pattern: query.pattern.into(),
            reason: err.to_string(),
        })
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
    use crate::{ChunkRecord, Citation, DocumentRecord, Keyword, MAX_PATH_GLOBS, SourceRecord};
    use std::path::Path;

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
            test: false,
        }
    }

    struct Fixture {
        store: Store,
        dir: tempfile::TempDir,
    }

    impl Fixture {
        fn grep(&self, query: &GrepQuery<'_>) -> Vec<GrepMatch> {
            self.results(query).matches
        }

        fn results(&self, query: &GrepQuery<'_>) -> GrepResults {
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
            path: &[],
            exclude: &[],
            no_tests: false,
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
                // No canonical citation can name this number.
                chunk(
                    "section",
                    (17, 17),
                    "Annex-1.  Example jti",
                    Some("Annex-1"),
                    &[],
                ),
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
            path: &["tests/*".to_owned()],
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
    fn a_cut_list_says_how_many_lines_matched() {
        let f = fixture();
        let whole = f.results(&query("jti"));
        assert_eq!(whole.matches.len(), 6);
        assert_eq!(whole.total, 6);
        assert!(!whole.total_is_lower_bound);
        for limit in [0, 1, 2, 5] {
            let cut = f.results(&GrepQuery {
                limit,
                ..query("jti")
            });
            assert_eq!(cut.matches.len(), limit as usize);
            assert_eq!(cut.total, 6, "limit {limit}");
            assert!(!cut.total_is_lower_bound, "limit {limit}");
        }
        // The count keeps the filters.
        let filtered = f.results(&GrepQuery {
            only: Some(Scope::Spec),
            limit: 1,
            ..query("jti")
        });
        assert_eq!(filtered.total, 3);
        let none = f.results(&query("nothing matches this"));
        assert_eq!((none.total, none.total_is_lower_bound), (0, false));
    }

    #[test]
    fn counting_stops_at_its_budget_and_says_the_total_is_a_lower_bound() {
        let f = fixture();
        let one = GrepQuery {
            limit: 1,
            ..query("jti")
        };
        // No budget: the scan stops at the line after the last match kept.
        let bounded = within(&f.store, &one, 0);
        assert_eq!(bounded.matches, f.grep(&one));
        assert_eq!(bounded.total, 1);
        assert!(bounded.total_is_lower_bound);
        // A budget that ends inside the next files: some of the count.
        let bounded = within(&f.store, &one, LIB.len());
        assert!((2..6).contains(&bounded.total), "{}", bounded.total);
        assert!(bounded.total_is_lower_bound);
        // A budget the corpus fits in: the exact total.
        let exact = within(&f.store, &one, 1 << 20);
        assert_eq!((exact.total, exact.total_is_lower_bound), (6, false));
        // The budget is spent only on counting, never on the matches kept.
        let kept = within(&f.store, &query("jti"), 0);
        assert_eq!(kept.matches.len(), 6);
        assert_eq!((kept.total, kept.total_is_lower_bound), (6, false));
    }

    /// A corpus from an interrupted index run can hold a file with no text.
    /// Before the count existed a cut grep never opened the files past its
    /// last match, so one there must not fail the call now.
    #[test]
    fn a_file_with_no_text_past_the_cut_ends_the_count_not_the_call() {
        let f = fixture();
        let conn = rusqlite::Connection::open(f.dir.path().join("demo.db")).unwrap();
        let gone = conn
            .execute(
                "DELETE FROM document_text WHERE document_id =
                   (SELECT id FROM document WHERE path = 'tests/jti.rs')",
                [],
            )
            .unwrap();
        assert_eq!(gone, 1);
        let cut = f
            .store
            .grep(&GrepQuery {
                limit: 1,
                ..query("jti")
            })
            .unwrap();
        assert_eq!(cut.matches.len(), 1);
        assert_eq!(cut.matches[0].citation, at("src/lib.rs", 1));
        assert!(cut.total_is_lower_bound);
        // A call that still wants matches from that file fails as before.
        let err = f.store.grep(&query("jti")).unwrap_err();
        assert!(err.to_string().contains("holds no text"), "{err}");
    }

    #[test]
    fn a_brace_glob_is_an_error_not_an_empty_list() {
        let f = fixture();
        let plain = GrepQuery {
            path: &["src/lib.rs".to_owned()],
            ..query("jti")
        };
        assert_eq!(f.grep(&plain).len(), 2);
        let err = f
            .store
            .grep(&GrepQuery {
                path: &["{src/lib,tests/jti}.rs".to_owned()],
                ..query("jti")
            })
            .unwrap_err();
        assert_eq!(err.kind(), "bad_path");
        assert_eq!(
            err.to_string(),
            "invalid path glob \"{src/lib,tests/jti}.rs\": `{a,b}` alternatives are not supported; \
             give the path once per alternative, or write `[{]` for a literal brace"
        );
    }

    #[test]
    fn an_exclude_leaves_out_the_paths_it_matches() {
        let f = fixture();
        let globs =
            |globs: &[&str]| -> Vec<String> { globs.iter().map(|&glob| glob.to_owned()).collect() };
        let code = |exclude: &[&str]| {
            f.citations(&GrepQuery {
                exclude: &globs(exclude),
                only: Some(Scope::Code),
                ..query("jti")
            })
        };
        let lib = [at("src/lib.rs", 1), at("src/lib.rs", 3)];
        assert_eq!(code(&[]), [&lib[..], &[at("tests/jti.rs", 2)]].concat());
        assert_eq!(code(&["tests/*"]), lib);
        // `*` matches `/` too and the whole path must match, as for `path`.
        assert_eq!(code(&["*jti.rs"]), lib);
        assert_eq!(code(&["tests"]).len(), 3);
        assert_eq!(code(&["Tests/*"]).len(), 3, "case matters");
        // Several excludes add up, and one that matches no path does nothing.
        assert_eq!(code(&["src/*", "nowhere/*"]), [at("tests/jti.rs", 2)]);
        assert!(code(&["tests/*", "src/*"]).is_empty());
        // A brace inside a class is a literal one, as for `path`.
        assert_eq!(code(&["[{]tests/*"]).len(), 3);
        // With `path`: under the one glob and under none of the others.
        let both = f.citations(&GrepQuery {
            path: &["*.rs".to_owned()],
            exclude: &globs(&["tests/*"]),
            ..query("jti")
        });
        assert_eq!(both, lib);
        // A spec is left out by its document's path, its source's name.
        let no_spec = f.results(&GrepQuery {
            exclude: &globs(&["rfc*"]),
            ..query("jti")
        });
        assert_eq!(no_spec.total, 3);
        assert!(no_spec.matches.iter().all(|m| m.kind == "code"));
    }

    #[test]
    fn the_total_counts_only_what_passes_both_filters() {
        let f = fixture();
        let exclude = ["tests/*".to_owned()];
        let cut = f.results(&GrepQuery {
            exclude: &exclude,
            limit: 1,
            ..query("jti")
        });
        assert_eq!(cut.matches.len(), 1);
        assert_eq!(cut.matches[0].citation, at("src/lib.rs", 1));
        assert_eq!((cut.total, cut.total_is_lower_bound), (5, false));
        let both = f.results(&GrepQuery {
            path: &["*.rs".to_owned()],
            exclude: &exclude,
            limit: 1,
            ..query("jti")
        });
        assert_eq!((both.matches.len(), both.total), (1, 2));
        // Leaving everything out is nothing matching, not an error.
        let none = f.results(&GrepQuery {
            exclude: &["*".to_owned()],
            ..query("jti")
        });
        assert!(none.matches.is_empty());
        assert_eq!((none.total, none.total_is_lower_bound), (0, false));
    }

    #[test]
    fn a_brace_glob_in_an_exclude_is_an_error_not_a_filter_that_does_nothing() {
        let f = fixture();
        let err = f
            .store
            .grep(&GrepQuery {
                exclude: &["tests/*".to_owned(), "{tests,web}/*".to_owned()],
                ..query("jti")
            })
            .unwrap_err();
        assert_eq!(err.kind(), "bad_path");
        assert_eq!(
            err.to_string(),
            "invalid path glob \"{tests,web}/*\": `{a,b}` alternatives are not supported; \
             give the exclude once per path, or write `[{]` for a literal brace"
        );
        // Checked before the index's age, as `path` is.
        backdate(&f.dir.path().join("demo.db"), 31);
        let err = f
            .store
            .grep(&GrepQuery {
                exclude: &["{a,b}".to_owned()],
                ..query("jti")
            })
            .unwrap_err();
        assert_eq!(err.kind(), "bad_path");
    }

    #[test]
    fn a_glob_longer_than_the_limit_is_an_error_naming_it() {
        let f = fixture();
        let long = format!("src/{}", "a".repeat(crate::MAX_PATH_GLOB_BYTES));
        let said = "it is 1028 bytes long, and a path glob holds at most 1024";
        let as_path = f
            .store
            .grep(&GrepQuery {
                path: std::slice::from_ref(&long),
                ..query("jti")
            })
            .unwrap_err();
        let as_exclude = f
            .store
            .grep(&GrepQuery {
                exclude: &["tests/*".to_owned(), long.clone()],
                ..query("jti")
            })
            .unwrap_err();
        for err in [as_path, as_exclude] {
            assert_eq!(err.kind(), "bad_path");
            // The reason is the length's, not the one for alternatives.
            assert!(err.to_string().ends_with(said), "{err}");
            assert!(err.to_string().len() < 200, "{err}");
        }
        // At the limit, a glob is read as any other.
        let most = "a".repeat(crate::MAX_PATH_GLOB_BYTES);
        let kept = f.results(&GrepQuery {
            exclude: &[most],
            ..query("jti")
        });
        assert_eq!(kept.total, 6);
    }

    #[test]
    fn more_excludes_than_the_cap_are_an_error_naming_it() {
        let f = fixture();
        let globs = |n: usize| -> Vec<String> { (0..n).map(|i| format!("gen{i}/*")).collect() };
        // The cap itself is fine, and its globs still filter.
        let mut most = globs(MAX_PATH_GLOBS - 1);
        most.push("tests/*".into());
        let kept = f.results(&GrepQuery {
            exclude: &most,
            ..query("jti")
        });
        assert_eq!(kept.total, 5);
        let over = globs(MAX_PATH_GLOBS + 1);
        let err = f
            .store
            .grep(&GrepQuery {
                exclude: &over,
                ..query("jti")
            })
            .unwrap_err();
        assert_eq!(err.kind(), "bad_path");
        assert_eq!(
            err.to_string(),
            "invalid path glob \"gen32/*\": it is one of 33 excludes, and a call takes at most \
             32; cover several paths with one glob, such as `*tests/*`"
        );
        // Far past what SQLite could bind, still the same error.
        let err = f
            .store
            .grep(&GrepQuery {
                exclude: &globs(40_000),
                ..query("jti")
            })
            .unwrap_err();
        assert_eq!(err.kind(), "bad_path");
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
            assert!(!m.citation.contains("Annex"), "{}", m.citation);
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
        // Staleness is reported whatever the limit.
        let over = GrepQuery {
            limit: 51,
            ..query("jti")
        };
        assert_eq!(f.store.grep(&over).unwrap_err().kind(), "stale_index");
        let over_stale = GrepQuery {
            allow_stale: true,
            ..over
        };
        assert_eq!(
            f.store.grep(&over_stale).unwrap().limit_lowered_to,
            Some(50)
        );
    }

    /// [`Store::grep`] with the count's budget given.
    fn within(store: &Store, query: &GrepQuery<'_>, budget: usize) -> GrepResults {
        let limit = store.result_limit(Some(query.limit)).unwrap();
        store.grep_within(query, limit, budget).unwrap()
    }

    /// Sets the corpus's `max_results` record through a raw connection, as
    /// an index run would.
    fn set_cap(path: &Path, cap: u32) {
        rusqlite::Connection::open(path)
            .unwrap()
            .execute(
                "INSERT OR REPLACE INTO meta (key, value) VALUES ('max_results', ?1)",
                [cap.to_string()],
            )
            .unwrap();
    }

    #[test]
    fn a_limit_over_the_corpus_cap_is_lowered_to_it() {
        let f = fixture();
        let path = f.dir.path().join("demo.db");
        let capped = |limit| GrepQuery {
            limit,
            ..query("jti")
        };
        let at_cap = f.results(&capped(50));
        assert_eq!(at_cap.limit_lowered_to, None);
        let over = f.results(&capped(51));
        assert_eq!(over.limit_lowered_to, Some(50));
        assert_eq!(over.matches, at_cap.matches);
        let set_cap = |cap| set_cap(&path, cap);
        // Lowered, the cap serves its own worth of a larger limit: the
        // matches and the total a limit of exactly the cap returns.
        set_cap(2);
        let two = f.results(&capped(2));
        assert_eq!((two.matches.len(), two.limit_lowered_to), (2, None));
        assert!(two.total > 2, "{two:?}");
        for limit in [3, 500, u32::MAX] {
            let cut = f.results(&capped(limit));
            assert_eq!(cut.limit_lowered_to, Some(2), "{limit}");
            assert_eq!(cut.matches, two.matches, "{limit}");
            assert_eq!(cut.total, two.total, "{limit}");
        }
        set_cap(120);
        assert_eq!(f.results(&capped(120)).limit_lowered_to, None);
        assert_eq!(f.results(&capped(121)).limit_lowered_to, Some(120));
    }

    #[test]
    fn a_cap_lowered_after_the_limit_is_resolved_changes_nothing() {
        let f = fixture();
        let left_out = f.store.result_limit(None).unwrap();
        // An index run lowers the cap before the grep runs.
        set_cap(&f.dir.path().join("demo.db"), 1);
        let found = f.store.grep_at(&query("jti"), left_out).unwrap();
        assert_eq!(found.limit_lowered_to, None);
        assert!(found.matches.len() > 1, "{found:?}");
    }

    #[test]
    fn several_paths_keep_a_file_any_of_them_matches() {
        let f = fixture();
        let globs = |globs: &[&str]| globs.iter().map(|g| (*g).to_owned()).collect::<Vec<_>>();
        let found = |path: &[&str], exclude: &[&str]| {
            f.results(&GrepQuery {
                path: &globs(path),
                exclude: &globs(exclude),
                only: Some(Scope::Code),
                ..query("jti")
            })
        };
        let cited = |found: GrepResults| -> Vec<String> {
            assert_eq!(found.total, found.matches.len());
            found.matches.into_iter().map(|m| m.citation).collect()
        };
        let lib = [at("src/lib.rs", 1), at("src/lib.rs", 3)];
        let both = [&lib[..], &[at("tests/jti.rs", 2)]].concat();
        // In index order, whatever order the globs come in, and the total
        // counts only the files they keep.
        assert_eq!(cited(found(&["src/*", "tests/*"], &[])), both);
        assert_eq!(cited(found(&["tests/*", "src/*"], &[])), both);
        assert_eq!(cited(found(&["src/*", "nowhere/*"], &[])), lib);
        assert_eq!(
            cited(found(&["src/*", "web/*", "tests/*"], &["tests/*"])),
            lib
        );
        assert_eq!(
            cited(found(&["src/*", "tests/*"], &["*lib*", "web/*"])),
            [at("tests/jti.rs", 2)]
        );
        // None of several, or all of them excluded: nothing was searched.
        assert!(found(&["python/*", "go/*"], &[]).path_keeps_no_file);
        assert!(found(&["src/*", "tests/*"], &["*.rs"]).path_keeps_no_file);
        assert!(!found(&["python/*", "web/*"], &[]).path_keeps_no_file);
    }

    #[test]
    fn too_many_paths_or_a_brace_in_one_is_an_error() {
        let f = fixture();
        let globs = |n: usize| (0..n).map(|i| format!("gen{i}/*")).collect::<Vec<_>>();
        let mut most = globs(MAX_PATH_GLOBS - 1);
        most.push("tests/*".into());
        let at_cap = GrepQuery {
            path: &most,
            ..query("jti")
        };
        assert_eq!(f.citations(&at_cap), [at("tests/jti.rs", 2)]);
        let over = globs(MAX_PATH_GLOBS + 1);
        let err = f
            .store
            .grep(&GrepQuery {
                path: &over,
                ..query("jti")
            })
            .unwrap_err();
        assert_eq!(err.kind(), "bad_path");
        assert_eq!(
            err.to_string(),
            "invalid path glob \"gen32/*\": it is one of 33 paths, and a call takes at most 32; \
             cover several paths with one glob, such as `src/*`"
        );
        let err = f
            .store
            .grep(&GrepQuery {
                path: &["src/*".to_owned(), "{tests,web}/*".to_owned()],
                ..query("jti")
            })
            .unwrap_err();
        assert!(
            matches!(&err, Error::BadPath { glob, .. } if glob == "{tests,web}/*"),
            "{err:?}"
        );
    }

    /// `src/lib.rs`, whose lines 5 to 9 are a test module holding a test
    /// function on lines 7 and 8, and `tests/jti.rs`. Every line but the
    /// blank one and the closing braces says `jti`.
    fn with_tests() -> (tempfile::TempDir, Store) {
        const MIXED: &str = "fn jti_a() {}\nfn jti_b() {}\n\n// jti tests\nmod jti_tests {\n    \
                             use jti;\n    fn jti_c() {\n        jti();\n    }\n}\nfn jti_d() {}\n";
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        let test = |kind, lines| ChunkRecord {
            test: true,
            ..chunk(kind, lines, "", None, &[])
        };
        let mixed = DocumentRecord {
            chunks: vec![
                chunk("window", (1, 4), "", None, &[]),
                test("module", (5, 10)),
                test("function", (7, 9)),
                chunk("function", (11, 11), "", None, &[]),
            ],
            ..code("src/lib.rs", "rust", false, MIXED)
        };
        store.write_document(app, &mixed).unwrap();
        store
            .write_document(app, &code("tests/jti.rs", "rust", false, TEST))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        (dir, store)
    }

    #[test]
    fn no_tests_skips_test_files_and_the_lines_of_tests_inside_other_files() {
        let (dir, store) = with_tests();
        let grep = |store: &Store, no_tests, limit| {
            store
                .grep(&GrepQuery {
                    no_tests,
                    limit,
                    ..query("jti")
                })
                .unwrap()
        };
        let lines = |found: &GrepResults| -> Vec<String> {
            found.matches.iter().map(|m| m.citation.clone()).collect()
        };
        let lib = |n| at("src/lib.rs", n);
        let all = grep(&store, false, 50);
        assert_eq!(all.total, 9);
        assert_eq!(lines(&all).last().unwrap(), &at("tests/jti.rs", 2));
        // The test file is gone, and so are lines 5 to 10 of the other.
        let kept = grep(&store, true, 50);
        assert_eq!(lines(&kept), [lib(1), lib(2), lib(4), lib(11)]);
        assert_eq!(kept.total, 4);
        assert!(!kept.total_is_lower_bound && !kept.path_keeps_no_file);
        // The total counts only what passes, past the limit too.
        let cut = grep(&store, true, 3);
        assert_eq!(lines(&cut), [lib(1), lib(2), lib(4)]);
        assert_eq!((cut.total, cut.total_is_lower_bound), (4, false));
        // With paths and excludes. Only test files under the path is a
        // true absence: files are there.
        let narrowed = |path: &[&str], exclude: &[&str]| {
            let owned = |globs: &[&str]| globs.iter().map(|g| (*g).to_owned()).collect::<Vec<_>>();
            store
                .grep(&GrepQuery {
                    path: &owned(path),
                    exclude: &owned(exclude),
                    no_tests: true,
                    ..query("jti")
                })
                .unwrap()
        };
        assert_eq!(narrowed(&["src/*", "tests/*"], &["nowhere/*"]).total, 4);
        let only_tests = narrowed(&["tests/*"], &[]);
        assert_eq!(only_tests.total, 0);
        assert!(!only_tests.path_keeps_no_file);
        drop(store);

        // A file from before chunks had a role marks no test inside a
        // source file: the test file is still left out, by its role, and
        // nothing else is.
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
        let kept = grep(&store, true, 50);
        assert_eq!(kept.total, 8);
        assert!(lines(&kept).iter().all(|c| c.contains("src/lib.rs")));
    }

    #[test]
    fn skipped_test_lines_count_toward_the_budget_past_the_limit() {
        let (_dir, store) = with_tests();
        let one = GrepQuery {
            no_tests: true,
            limit: 1,
            ..query("jti")
        };
        // Past line 1, lines 2 to 4 are 28 bytes with their endings, and
        // the test module follows. A budget that ends inside the module
        // stops the count there: line 11 is never reached.
        let bounded = within(&store, &one, 40);
        assert_eq!((bounded.matches.len(), bounded.total), (1, 3));
        assert!(bounded.total_is_lower_bound);
        // With room for the whole file the count is exact.
        let exact = within(&store, &one, 1 << 20);
        assert_eq!((exact.total, exact.total_is_lower_bound), (4, false));
        // Before the limit is reached nothing is charged, as for any line.
        let all = GrepQuery { limit: 50, ..one };
        let kept = within(&store, &all, 0);
        assert_eq!((kept.total, kept.total_is_lower_bound), (4, false));
    }

    #[test]
    fn test_lines_are_looked_up_once_per_file_and_only_when_asked() {
        let (_dir, store) = with_tests();
        assert_eq!(
            documents_sql(&query("jti")),
            documents_sql(&GrepQuery {
                path: &["src/*".to_owned()],
                ..query("jti")
            }),
            "one path is bound, not written"
        );
        let no_tests = GrepQuery {
            no_tests: true,
            ..query("jti")
        };
        assert!(documents_sql(&no_tests).contains("AND d.role IS NOT 'test'"));
        assert!(!documents_sql(&query("jti")).contains("'test'"));
        // No lookup is prepared for a grep that keeps tests.
        assert!(store.test_lookup(&query("jti")).unwrap().is_none());
        assert!(store.test_lookup(&no_tests).unwrap().is_some());
        // The spans of one file, merged and in line order.
        let mut stmt = store.conn.prepare_cached(TEST_SPANS).unwrap();
        let id: i64 = store
            .conn
            .query_row(
                "SELECT id FROM document WHERE path = 'src/lib.rs'",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(test_spans(&mut stmt, id).unwrap(), [(5, 10)]);
        // The lookup reads the chunks of its document by their index.
        let plan: Vec<String> = store
            .conn
            .prepare(&format!("EXPLAIN QUERY PLAN {TEST_SPANS}"))
            .unwrap()
            .query_map([id], |row| row.get(3))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert!(
            plan.iter().any(|step| step.contains("chunk_document")),
            "{plan:?}"
        );
    }

    #[test]
    fn a_path_that_keeps_no_file_is_told_from_no_match() {
        let f = fixture();
        let globs = |globs: &[&str]| globs.iter().map(|g| (*g).to_owned()).collect::<Vec<_>>();
        let at = |pattern, path: &[&str], exclude: &[&str]| {
            f.results(&GrepQuery {
                path: &globs(path),
                exclude: &globs(exclude),
                ..query(pattern)
            })
        };
        // No indexed file is under the glob: nothing was searched.
        let wrong = at("jti", &["python/src/*"], &[]);
        assert_eq!((wrong.matches.len(), wrong.total), (0, 0));
        assert!(wrong.path_keeps_no_file);
        // A path and an exclude that together keep no file, and an
        // exclude that leaves out every file on its own.
        assert!(at("jti", &["src/*"], &["*.rs"]).path_keeps_no_file);
        assert!(at("jti", &[], &["*"]).path_keeps_no_file);
        // Files passed the globs and none holds the pattern: a true
        // absence, whatever the other filters left out.
        assert!(!at("zzzz", &["src/*"], &[]).path_keeps_no_file);
        assert!(!at("zzzz", &["src/*"], &["tests/*"]).path_keeps_no_file);
        assert!(!at("zzzz", &[], &["tests/*"]).path_keeps_no_file);
        assert!(!at("zzzz", &[], &[]).path_keeps_no_file);
        let other_language = f.results(&GrepQuery {
            path: &["src/*".to_owned()],
            language: Some("typescript"),
            ..query("jti")
        });
        assert_eq!(other_language.total, 0);
        assert!(!other_language.path_keeps_no_file);
        // A match never sets it.
        let hit = at("jti", &["src/*"], &[]);
        assert!(hit.total > 0);
        assert!(!hit.path_keeps_no_file);
        // The JSON leaves both notes out unless they say something.
        let json = serde_json::to_value(at("zzzz", &["src/*"], &[])).unwrap();
        assert_eq!(
            json,
            serde_json::json!({"matches": [], "total": 0, "total_is_lower_bound": false})
        );
        assert_eq!(
            serde_json::to_value(&wrong).unwrap()["path_keeps_no_file"],
            true
        );
    }

    #[test]
    fn a_path_only_a_superseded_source_holds_keeps_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let old = store
            .upsert_source(&source("old", "local", HEAD, false))
            .unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        let lib = store
            .upsert_source(&source("lib", "local", HEAD, true))
            .unwrap();
        store
            .write_document(old, &code("legacy/a.rs", "rust", false, LIB))
            .unwrap();
        store
            .write_document(app, &code("src/lib.rs", "rust", false, LIB))
            .unwrap();
        store
            .write_document(lib, &code("pkg/check.ts", "typescript", false, CHECK))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        let at = |pattern, path| {
            store
                .grep(&GrepQuery {
                    path: &[String::from(path)],
                    ..query(pattern)
                })
                .unwrap()
        };
        // Only a source that is no longer current holds the path.
        assert!(at("jti", "legacy/*").path_keeps_no_file);
        // One current source holds the path and another doesn't: a file
        // was searched, so no match there is a true absence.
        assert!(!at("zzzz", "pkg/*").path_keeps_no_file);
        assert!(!at("zzzz", "src/*").path_keeps_no_file);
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
        let matches = store.grep(&query("jti")).unwrap().matches;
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
        let cut = GrepQuery {
            limit: 1,
            ..query("jti")
        };
        assert_eq!(
            serde_json::to_value(f.results(&cut)).unwrap(),
            serde_json::json!({
                "matches": [serde_json::to_value(&f.grep(&cut)[0]).unwrap()],
                "total": 6,
                "total_is_lower_bound": false,
            })
        );
        assert_eq!(
            serde_json::to_value(f.results(&query("nothing matches this"))).unwrap(),
            serde_json::json!({"matches": [], "total": 0, "total_is_lower_bound": false})
        );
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
}
