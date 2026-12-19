//! Grepping a corpus: the lines of its stored text that match an exact
//! string or a regular expression, each cited, in index order.

use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use regex::{Regex, RegexBuilder};
use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::Serialize;

use super::prefilter::{self, Prefilter, RgQuery};
use super::read::{byte_prefix, file_lines};
use super::search::{MAX_SNIPPET_BYTES, Scope, code_citation, document_citation, spec_citation};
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

/// How long grep scans stored text before it starts rg (#462). A grep its
/// early documents answer finishes well inside this, and rg, which takes
/// every core, would only slow it down; a grep still scanning after it is
/// likely a miss or a rare term, which rg answers many times faster.
const PREFILTER_AFTER: Duration = Duration::from_millis(10);

/// The fewest documents a local source needs before rg prefilters it. Below
/// this the whole stored scan takes a few milliseconds, and rg, which must
/// read the checkout (from disk, when it is cold), would cost more than it
/// saves.
const PREFILTER_MIN_DOCUMENTS: i64 = 5_000;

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
    /// number has no canonical citation, like an appendix's, is skipped.
    /// Only the current version of each document is grepped.
    ///
    /// A pattern that is empty, holds a newline (or `\n`, `\r`) or is not a
    /// valid regular expression is [`Error::BadPattern`]. An index older than
    /// its maximum age is [`Error::StaleIndex`] unless `query.allow_stale`
    /// is set.
    pub fn grep(&self, query: &GrepQuery<'_>) -> Result<Vec<GrepMatch>> {
        Ok(self.grep_with(query, prefilter::rg_on_path(), false)?.0)
    }

    /// [`Store::grep`], with `rg` as the prefilter on unchanged local
    /// checkouts when given (#462): see [`prefilter`]. rg starts only once
    /// the scan has run [`PREFILTER_AFTER`] without filling its limit, so a
    /// grep its early documents answer never pays for it. With `wait`, rg
    /// starts at once and the scan waits for it before its first document,
    /// as a test needs to see the filter applied; [`Store::grep`] never
    /// waits. Also says whether rg's list was applied to any source, and
    /// whether rg was started at all.
    fn grep_with(
        &self,
        query: &GrepQuery<'_>,
        rg: Option<&Path>,
        wait: bool,
    ) -> Result<(Vec<GrepMatch>, bool, bool)> {
        let started_at = Instant::now();
        let re = pattern(query)?;
        self.check_fresh(query.allow_stale)?;
        let only_spec = query.only.map(|scope| scope == Scope::Spec);
        let limit = usize::try_from(query.limit).unwrap_or(usize::MAX);
        let mut matches = Vec::new();
        if limit == 0 {
            return Ok((matches, false, false));
        }
        // rg is left to start until the scan has run long enough to need it.
        let mut rg_to_start = rg.filter(|_| only_spec != Some(true));
        let mut started = false;
        let mut pending = None;
        let mut filter: Option<Prefilter> = None;
        if wait && let Some(rg) = rg_to_start.take() {
            // Waiting is for tests, on checkouts of a handful of files.
            pending = self.start_prefilter(rg, query, 0)?;
            started = pending.is_some();
            #[cfg(test)]
            {
                filter = pending.as_ref().and_then(prefilter::Pending::wait);
            }
        }
        // Without the text, which a sort would otherwise copy for every
        // file before the first one is scanned.
        let mut docs = self.conn.prepare_cached(
            "SELECT d.id, d.path, d.dirty, s.name, s.kind, s.revision,
               s.indexed_at, t.document_id IS NOT NULL, d.role, s.id
             FROM document d JOIN source s ON s.id = d.source_id
             LEFT JOIN document_text t ON t.document_id = d.id
             WHERE s.is_current
               AND (?1 IS NULL OR d.language = ?1)
               AND (?2 IS NULL OR d.path GLOB ?2)
               AND (?3 IS NULL OR (s.kind = 'document' AND t.document_id IS NULL) = ?3)
             ORDER BY s.id, d.path",
        )?;
        let mut rows = docs.query(params![query.language, query.path, only_spec])?;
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
                source_id: row.get(9)?,
            };
            if let Some(rg) = rg_to_start
                && started_at.elapsed() >= PREFILTER_AFTER
            {
                rg_to_start = None;
                pending = self.start_prefilter(rg, query, PREFILTER_MIN_DOCUMENTS)?;
                started = pending.is_some();
            }
            if filter.is_none() {
                filter = pending.as_ref().and_then(prefilter::Pending::try_take);
            }
            if filter
                .as_ref()
                .is_some_and(|f| f.skips(doc.source_id, &doc.path))
            {
                continue;
            }
            if doc.is_fetched() && !doc.has_text {
                self.grep_spec(&doc, &re, limit, &mut matches)?;
            } else {
                self.grep_code(&doc, &re, limit, &mut matches)?;
            }
            if matches.len() >= limit {
                break;
            }
        }
        // Dropping `pending` here kills an rg still running.
        drop(pending);
        Ok((matches, filter.is_some_and(|f| f.covers_any()), started))
    }

    /// rg on every unchanged local source of at least `min_documents`, as
    /// [`prefilter::start`] runs it.
    fn start_prefilter(
        &self,
        rg: &Path,
        query: &GrepQuery<'_>,
        min_documents: i64,
    ) -> Result<Option<prefilter::Pending>> {
        let sources = self.prefilter_sources(min_documents)?;
        Ok(prefilter::start(
            rg,
            &RgQuery {
                pattern: query.pattern,
                fixed: query.fixed,
                ignore_case: query.ignore_case,
            },
            &self.path,
            sources,
        ))
    }

    /// Every current local source with a freshness record and at least
    /// `min_documents` documents, as the prefilter checks it. A file from
    /// before the records has none.
    fn prefilter_sources(&self, min_documents: i64) -> Result<Vec<prefilter::LocalSource>> {
        let has_records: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master
                            WHERE type = 'table' AND name = 'source_freshness')",
            [],
            |row| row.get(0),
        )?;
        if !has_records {
            return Ok(Vec::new());
        }
        // The ids first, from the (source_id, path) index alone, stopping
        // at the `min_documents`th document: most corpora hold no source
        // that large, and then no freshness record is read at all.
        let ids: Vec<i64> = self
            .conn
            .prepare_cached(
                "SELECT s.id FROM source s
                 WHERE s.kind = 'local' AND s.is_current
                   AND EXISTS (SELECT 1 FROM source_freshness f WHERE f.source_id = s.id)
                   AND EXISTS (SELECT 1 FROM document d WHERE d.source_id = s.id
                               LIMIT 1 OFFSET ?1)",
            )?
            .query_map([(min_documents - 1).max(0)], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.id, s.url, f.head, f.files, f.dirs, f.untracked, f.git_state
             FROM source s JOIN source_freshness f ON f.source_id = s.id
             WHERE s.id = ?1",
        )?;
        let mut sources = Vec::with_capacity(ids.len());
        for id in ids {
            sources.push(stmt.query_row([id], |row| {
                Ok(prefilter::LocalSource {
                    id: row.get(0)?,
                    root: row.get::<_, String>(1)?.into(),
                    head: row.get(2)?,
                    files: row.get(3)?,
                    dirs: row.get(4)?,
                    untracked: row.get(5)?,
                    git_state: row.get(6)?,
                })
            })?);
        }
        Ok(sources)
    }

    /// Adds the matching lines of a code file, or of a generic fetched
    /// document, to `matches`, up to `limit`.
    fn grep_code(
        &self,
        doc: &DocRow,
        re: &Regex,
        limit: usize,
        matches: &mut Vec<GrepMatch>,
    ) -> Result<()> {
        let mut stmt = self
            .conn
            .prepare_cached("SELECT text FROM document_text WHERE document_id = ?1")?;
        let text: Option<String> = stmt.query_row([doc.id], |row| row.get(0)).optional()?;
        let text = text.ok_or_else(|| Error::InvalidCorpus {
            path: self.path.clone(),
            reason: format!("it holds no text for {}; re-run codecite index", doc.path),
        })?;
        for (n, line) in (1..).zip(file_lines(&text)) {
            if matches.len() >= limit {
                break;
            }
            if re.is_match(line) {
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
                matches.push(doc.matched(citation, kind, line));
            }
        }
        Ok(())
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
    use crate::{ChunkRecord, Citation, DocumentRecord, Keyword, SourceRecord};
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

    /// A corpus whose one local source is `repo`'s checkout, with each
    /// file's stored text the file's own and the freshness record an index
    /// run would take.
    fn checkout_corpus(repo: &crate::freshness::tests::Repo) -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("app.db");
        let mut store = Store::open_read_write(&path).unwrap();
        let root = repo.root().to_str().unwrap().to_owned();
        let app = store
            .upsert_source(&SourceRecord {
                url: &root,
                ..source("app", "local", HEAD, true)
            })
            .unwrap();
        let snapshot = crate::freshness::Snapshot::take(repo.root()).unwrap();
        for file in &snapshot.files {
            let text = std::fs::read_to_string(repo.root().join(&file.path)).unwrap();
            store
                .write_document(app, &code(&file.path, "rust", false, &text))
                .unwrap();
        }
        store.set_freshness(app, Some(&snapshot)).unwrap();
        store.set_indexed_at(30).unwrap();
        drop(store);
        (dir, Store::open_read_only(&path).unwrap())
    }

    fn checkout() -> crate::freshness::tests::Repo {
        let repo = crate::freshness::tests::Repo::new();
        repo.write("src/token.rs", "fn issue_token() {}\nfn revoke() {}\n");
        repo.write("src/session.rs", "// sessions\nfn refresh_session() {}\n");
        repo.write(
            "web/check.ts",
            "export function check() {\r\n  return x;\r\n}\r\n",
        );
        repo.write("docs/notes.md", "Tokens are issued once.\n");
        repo.commit();
        repo
    }

    #[test]
    fn rg_prefilters_an_unchanged_checkout_with_the_same_matches() {
        let Some(rg) = prefilter::tests::rg() else {
            return;
        };
        let repo = checkout();
        let (_dir, store) = checkout_corpus(&repo);
        let shapes = [
            query("fn "),
            query("no_such_thing_anywhere"),
            query("x;$"),
            query(r"^fn \w+_session"),
            GrepQuery {
                fixed: true,
                ..query("issue_token()")
            },
            GrepQuery {
                ignore_case: true,
                ..query("TOKENS")
            },
            GrepQuery {
                path: Some("src/*"),
                ..query("fn")
            },
            GrepQuery {
                limit: 1,
                ..query("fn")
            },
        ];
        for q in &shapes {
            let (plain, used, _) = store.grep_with(q, None, false).unwrap();
            assert!(!used);
            let (filtered, used, _) = store.grep_with(q, Some(rg), true).unwrap();
            assert!(used, "rg was not applied to {:?}", q.pattern);
            assert_eq!(filtered, plain, "{:?}", q.pattern);
        }
        // The CRLF file holds a \r, so rg lists it and `$` still matches.
        let (found, _, _) = store.grep_with(&query("x;$"), Some(rg), true).unwrap();
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn a_changed_checkout_is_scanned_whole() {
        let Some(rg) = prefilter::tests::rg() else {
            return;
        };
        let repo = checkout();
        let (_dir, store) = checkout_corpus(&repo);
        // The checkout no longer holds the line; the stored text, which grep
        // answers from, still does.
        repo.write("src/token.rs", "fn renamed() {}\n");
        repo.touch("src/token.rs");
        let (found, used, _) = store
            .grep_with(&query("issue_token"), Some(rg), true)
            .unwrap();
        assert!(!used);
        assert_eq!(found.len(), 1);
        assert!(found[0].citation.ends_with("src/token.rs#L1"));
    }

    #[test]
    fn a_missing_rg_falls_back_to_the_stored_scan() {
        let repo = checkout();
        let (_dir, store) = checkout_corpus(&repo);
        let missing = Path::new("/nonexistent/rg");
        let (found, used, _) = store
            .grep_with(&query("refresh_session"), Some(missing), true)
            .unwrap();
        assert!(!used);
        assert_eq!(found.len(), 1);
    }

    #[test]
    fn a_whole_file_pattern_is_scanned_without_rg() {
        let Some(rg) = prefilter::tests::rg() else {
            return;
        };
        let repo = checkout();
        let (_dir, store) = checkout_corpus(&repo);
        // `\A` is the line's start to grep and the file's to rg.
        let (found, used, _) = store
            .grep_with(&query(r"\Afn issue"), Some(rg), true)
            .unwrap();
        assert!(!used);
        assert_eq!(found.len(), 1);
    }

    #[test]
    #[cfg(unix)]
    fn a_grep_that_fills_its_limit_early_never_starts_rg() {
        use std::os::unix::fs::PermissionsExt;
        let repo = checkout();
        let (dir, store) = checkout_corpus(&repo);
        // A stand-in rg that leaves a mark when it runs.
        let mark = dir.path().join("rg-ran");
        let fake = dir.path().join("rg");
        std::fs::write(&fake, format!("#!/bin/sh\ntouch '{}'\n", mark.display())).unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let (found, used, started) = store
            .grep_with(
                &GrepQuery {
                    limit: 1,
                    ..query("fn")
                },
                Some(&fake),
                false,
            )
            .unwrap();
        assert_eq!(found.len(), 1);
        assert!(!used);
        assert!(
            !started,
            "rg started for a grep its first document answered"
        );
        assert!(!mark.exists());
    }

    #[test]
    fn only_sources_of_some_size_are_prefiltered() {
        let repo = checkout();
        let (_dir, store) = checkout_corpus(&repo);
        // The checkout holds 7 files.
        assert_eq!(store.prefilter_sources(7).unwrap().len(), 1);
        assert!(store.prefilter_sources(8).unwrap().is_empty());
    }
}
