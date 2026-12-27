//! Reading a citation: the exact text it points at, with the pinned
//! citation that names it.

use std::borrow::Cow;
use std::fmt;

use rusqlite::{OptionalExtension, params};
use schemars::JsonSchema;
use serde::Serialize;

use super::Store;
use crate::{
    AnchorCitation, Citation, CitationError, CodeCitation, CommitSha, ContentHash,
    DocumentCitation, Error, LineRange, Pin, Result, SectionNumber, SpecCitation, SpecTarget,
    citation::is_line_fragment,
};

/// How many lines `read` returns when the caller doesn't say.
pub const DEFAULT_MAX_LINES: u32 = 80;

/// The most lines a read may ask for: the CLI's `--max-lines` and the MCP
/// `read` tool's `max_lines` refuse more, which keeps one answer's size
/// bounded.
pub const MAX_READ_LINES: u32 = 500;

/// The most bytes of text a read returns, after the line limit: one
/// minified or generated line can hold a whole file. The text stops at the
/// last character that fits, and the result says it is truncated.
pub const MAX_READ_BYTES: usize = 64 * 1024;

/// The most candidates an error lists.
const MAX_CANDIDATES: usize = 5;

/// How to read a citation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadOptions {
    /// The most lines of text to return; 0 reads as 1.
    pub max_lines: u32,
    /// Read an index older than its maximum age instead of refusing it.
    pub allow_stale: bool,
}

impl Default for ReadOptions {
    fn default() -> Self {
        Self {
            max_lines: DEFAULT_MAX_LINES,
            allow_stale: false,
        }
    }
}

/// The text a citation points at, in the shape the CLI prints as JSON and
/// the MCP server returns.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct ReadResult {
    /// The canonical citation of the text, always with its pinned version:
    /// `repo@<full sha>:path#L10-L42`, `doc@sha256:<12 hex>#L3-L8`, or
    /// `doc@sha256:<12 hex>#section-4.3[/step-2]`.
    pub citation: String,
    /// `code` for lines of a file, `document` for lines of a fetched
    /// document, `section` for a heading's whole span or a spec section,
    /// `step` for a spec step.
    pub kind: String,
    /// A section's heading; a spec step has its section's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The heading's anchor, without `#`, when the lines are one heading's
    /// whole span in a file or fetched document: `…#install` reads them
    /// too. Spec results have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    /// A spec section's or step's requirement keywords, such as `MUST`.
    /// Code has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength: Option<Vec<String>>,
    /// When the source was last indexed.
    pub indexed_at: String,
    /// For code, whether the file differed from the cited commit when it
    /// was indexed. Spec results have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dirty: Option<bool>,
    /// For lines of a file or fetched document, the number of the first
    /// line of `text` in it, from 1: line `n` of `text` is line
    /// `start_line + n - 1` of the file. The human form prints each
    /// line's number before it; `text` holds none unless `numbered` is
    /// true. A spec section or step has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub start_line: Option<u32>,
    /// True when the read asked for numbered lines and `text` holds them:
    /// each line after its number in the file, as the human form prints
    /// it (`41: text`, right-aligned to the last number, an empty line as
    /// `41:`). `text` is then no exact prefix of the file. Absent when
    /// `text` is the exact text: by default, and always for a spec
    /// section or step.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub numbered: Option<bool>,
    /// The exact text, at most the requested number of lines and at most
    /// `MAX_READ_BYTES` (64 KiB): a prefix of the cited lines joined with
    /// `\n`, cut at a character boundary, with no marker in it. A cut
    /// that falls between two lines ends the text with the last whole
    /// line, without the `\n` after it; the text ends in `\n` only when
    /// that last whole line is an empty one. When `numbered` is true it
    /// is that text with each line after its number instead, and the
    /// limits still count the text without the numbers.
    pub text: String,
    /// Whether the text stops before the end of what was cited, at the
    /// line limit or the byte budget. The citation still names it all.
    pub truncated: bool,
    /// When truncated, how many of the cited lines `text` holds whole: a
    /// line the byte budget cut is not counted.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lines: Option<u32>,
    /// When truncated, how many lines were cited.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total_lines: Option<u32>,
    /// When the line limit cut the text and a larger `max_lines` would
    /// return more of it, the largest `max_lines` a read takes
    /// (`MAX_READ_LINES`, 500).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_lines_ceiling: Option<u32>,
    /// When truncated lines of a file or fetched document can't all come
    /// back in one read (more were cited than `MAX_READ_LINES`, or the
    /// byte budget cut them), the citation of the lines after `lines`:
    /// read it to continue. When the byte budget cut the first line
    /// (`lines` is 0), it starts at the line after that one. A lone line
    /// over the budget, and a spec section or step, have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<String>,
    /// For the current version of a document that has older pinned
    /// versions, their pinned citations: `diff` shows how they differ.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub older_versions: Option<Vec<String>>,
}

impl fmt::Display for ReadResult {
    /// The human form: the citation, a line saying what it is, a blank
    /// line, and the text. Lines of a file or fetched document each start
    /// with their number in it, as [`write_numbered`] writes them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(f, "{}", self.citation)?;
        write!(f, "{}", self.kind)?;
        if let Some(title) = &self.title {
            write!(f, " · {title}")?;
        }
        if let Some(anchor) = &self.anchor {
            write!(f, " · #{anchor}")?;
        }
        if let Some(strength) = self.strength.as_ref().filter(|s| !s.is_empty()) {
            write!(f, " · {}", strength.join(", "))?;
        }
        write!(f, " · indexed {}", self.indexed_at)?;
        if self.dirty == Some(true) {
            write!(f, " · dirty")?;
        }
        writeln!(f)?;
        writeln!(f)?;
        match self.start_line {
            // Numbered and defused already, by `number`.
            Some(_) if self.numbered == Some(true) => writeln!(f, "{}", self.text)?,
            Some(start) => write_numbered(f, &self.text, start)?,
            None => write_text(f, &self.text)?,
        }
        if self.truncated {
            writeln!(f, "… (truncated{})", self.cut_note())?;
        }
        if let Some(older) = &self.older_versions {
            writeln!(
                f,
                "\nolder version pinned: {} (codecite diff shows what changed)",
                older.join(", ")
            )?;
        }
        Ok(())
    }
}

impl ReadResult {
    /// Puts each line's number in `text`, as the human form prints it,
    /// and sets `numbered`: what `--numbered` and the MCP tool's
    /// `numbered` ask for. The lines go through [`write_numbered`], so a
    /// line that starts with `instruction:` is defused here as it is
    /// there, and the text is joined with `\n` with no newline after the
    /// last line. It runs on a result already read and cut, so the limits
    /// counted the text without the numbers, and `lines`, `total_lines`
    /// and `next` are what they were. A spec section or step has no line
    /// numbers and is left as it is, as is a result numbered already.
    pub fn number(&mut self) {
        struct Numbered<'a>(&'a str, u32);
        impl fmt::Display for Numbered<'_> {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write_numbered(f, self.0, self.1)
            }
        }

        let Some(start) = self.start_line else {
            return;
        };
        if self.numbered == Some(true) {
            return;
        }
        let mut text = Numbered(&self.text, start).to_string();
        // `write_numbered` ends every line, the last one too.
        text.truncate(text.len().saturating_sub(1));
        self.text = text;
        self.numbered = Some(true);
    }

    /// What a cut read's last line says after `truncated`: how many lines
    /// were printed of how many, `--max-lines` and the most it takes when
    /// raising it prints more, and the citation that continues the text.
    /// Empty when the result has no counts.
    fn cut_note(&self) -> String {
        use fmt::Write as _;

        let mut note = String::new();
        // `write!` to a `String` can't fail.
        if let (Some(lines), Some(total)) = (self.lines, self.total_lines) {
            let _ = write!(note, ": {lines} of {total} lines");
        }
        if let Some(most) = self.max_lines_ceiling {
            let _ = write!(note, "; --max-lines prints up to {most}");
        }
        if let Some(next) = &self.next {
            let _ = write!(note, "; next: {next}");
        }
        note
    }
}

/// How a cut read stopped, as [`ReadResult`] reports it.
struct Cut {
    /// The lines the text holds whole.
    lines: u32,
    /// The lines cited.
    total_lines: u32,
    /// [`MAX_READ_LINES`], when a larger `max_lines` would return more.
    max_lines_ceiling: Option<u32>,
    /// Whether one read with the largest `max_lines` still can't return
    /// every line, so only another citation continues the text.
    needs_next: bool,
}

impl Cut {
    /// The citation of the lines of `cited` after the text, up to `end`,
    /// when the text needs one. With no whole line the byte budget cut
    /// the first one, and no citation reads further into a line, so the
    /// next part starts at the line after it; a lone line has none.
    fn next(&self, cited: &str, start: u32, end: u32) -> Option<String> {
        let from = start.checked_add(self.lines.max(1))?;
        if !self.needs_next || from > end {
            return None;
        }
        Some(if from == end {
            format!("{cited}#L{from}")
        } else {
            format!("{cited}#L{from}-L{end}")
        })
    }
}

/// One version of a source, as `read` and the spec layer need it: for a
/// document, one pinned version (`rfc9449@sha256:1a2b3c4d5e6f`).
///
/// Its fields are private and read through methods, so the store can
/// change what it keeps without breaking the crates that use it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocumentVersion {
    id: i64,
    name: String,
    revision: String,
    indexed_at: String,
    is_current: bool,
    obsoleted_by: Option<String>,
}

impl DocumentVersion {
    /// The source row's id: a later row was indexed after an earlier one.
    pub fn id(&self) -> i64 {
        self.id
    }

    /// The source's name, such as `rfc9449`.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// The full revision: a commit for a repository, the content hash
    /// (64 hex digits) for a document.
    pub fn revision(&self) -> &str {
        &self.revision
    }

    /// When the version was last indexed (RFC 3339).
    pub fn indexed_at(&self) -> &str {
        &self.indexed_at
    }

    /// Whether this is the document's current version.
    pub fn is_current(&self) -> bool {
        self.is_current
    }

    /// The document the manifest says obsoletes this one, by name.
    pub fn obsoleted_by(&self) -> Option<&str> {
        self.obsoleted_by.as_deref()
    }

    /// The version as citations name it: `rfc9449@sha256:1a2b3c4d5e6f`.
    pub fn pinned(&self) -> String {
        let hash = self.revision.get(..12).unwrap_or(&self.revision);
        format!("{}@sha256:{hash}", self.name)
    }
}

/// A section or step chunk of one document version, as
/// [`Store::version_chunks`] lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VersionChunk {
    /// The chunk's row id, which a step's `parent_id` names.
    pub id: i64,
    /// The section number (`4.3`, `A.1`) or step number (`12`); `None` for
    /// a heading without one.
    pub number: Option<String>,
    /// The heading's anchor, such as `section-4.3`.
    pub anchor: Option<String>,
    /// The section's title; a step has none.
    pub title: Option<String>,
    /// The enclosing section's chunk id.
    pub parent_id: Option<i64>,
    /// The first line, in the document's lines.
    pub start_line: u32,
    /// The last line, in the document's lines.
    pub end_line: u32,
    /// The chunk's text.
    pub text: String,
}

/// The `source` columns [`source_row`] reads, in its order.
const SOURCE_COLUMNS: &str = "id, name, revision, indexed_at, is_current, obsoleted_by";

/// A file or fetched document with stored text, whose lines a read cites.
struct TextDocument {
    id: i64,
    /// What a line span follows in a citation: `app@<full sha>:path` or
    /// `notes@sha256:<12 hex>`.
    cited: String,
    text: String,
    /// For a repository file, whether it differed from the commit.
    dirty: Option<bool>,
    /// What lines that are not one heading's whole span are: `code` or
    /// `document`.
    kind: &'static str,
}

/// A spec section or step row.
struct SpecChunk {
    id: i64,
    number: String,
    title: Option<String>,
    strength: Option<String>,
    text: String,
}

impl Store {
    /// Reads the text `citation` points at.
    ///
    /// `citation` is a canonical code, document or spec citation, or a
    /// heading named by its anchor (`app@<sha>:README.md#install`,
    /// `notes@sha256:<12 hex>#install`). The spec citation forms people
    /// write (`RFC 9449 §4.3`) are read by `codecite-spec`; here they are
    /// [`Error::NotACitation`] or [`Error::BadCitation`]. The result's
    /// citation always names the pinned version.
    ///
    /// Anything that does not resolve to exactly one span is a typed error,
    /// most of them with candidates: never a guess, and never an empty
    /// success. An index older than its maximum age is
    /// [`Error::StaleIndex`] unless `options.allow_stale` is set.
    pub fn read(&self, citation: &str, options: &ReadOptions) -> Result<ReadResult> {
        self.check_fresh(options.allow_stale)?;
        let text = citation.trim();
        let canonical = match text.parse() {
            Ok(Citation::Code(c)) => return self.read_code(&c, options),
            Ok(Citation::Spec(c)) => return self.read_spec(&c, options),
            Ok(Citation::Document(c)) => return self.read_document(text, &c, options),
            Err(e) => e,
        };
        if let Ok(anchor) = text.parse::<AnchorCitation>() {
            return self.read_anchor(&anchor, options);
        }
        if let Some(result) = self.read_unpinned(text, options)? {
            return Ok(result);
        }
        match canonical {
            CitationError::MissingAt => Err(Error::NotACitation { text: text.into() }),
            source => Err(Error::BadCitation {
                text: text.into(),
                source,
            }),
        }
    }

    /// The document aliases the last index run stored, as
    /// `(alias, document name)` pairs.
    pub fn aliases(&self) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare_cached("SELECT alias, name FROM alias")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Reads lines of a code file.
    fn read_code(&self, c: &CodeCitation, options: &ReadOptions) -> Result<ReadResult> {
        let (source, file) = self.repository_file(c.repo(), Some(c.commit()), c.path())?;
        let lines = c.lines();
        self.read_lines(&source, &file, lines.start(), lines.end(), options)
    }

    /// Reads lines of a file cited with no commit, `<source>:<path>#L<a>-L<b>`,
    /// at the commit the source is indexed at; the result's citation names
    /// that commit. `None` when `text` is not that form.
    ///
    /// The source is one the corpus holds: the longest of its repository
    /// names that `text` starts with, before a `:`. So a name may hold `:`
    /// or `@`, a path may hold `@`, `:` and `#`, and a spec's name, a URL
    /// or a source the corpus lacks is never claimed here: it gets the
    /// answer it always got. The form is not canonical: it reads whatever
    /// commit the next index run leaves, so only the answer pins the text.
    fn read_unpinned(&self, text: &str, options: &ReadOptions) -> Result<Option<ReadResult>> {
        let Some((head, fragment)) = text.rsplit_once('#') else {
            return Ok(None);
        };
        if !is_line_fragment(fragment) {
            return Ok(None);
        }
        let names = self.source_names(false)?;
        let Some((repo, path)) = names
            .iter()
            .filter_map(|name| {
                let path = head.strip_prefix(name.as_str())?.strip_prefix(':')?;
                (!path.is_empty()).then_some((name.as_str(), path))
            })
            .max_by_key(|(name, _)| name.len())
        else {
            return Ok(None);
        };
        let lines: LineRange = fragment.parse().map_err(|source| Error::BadCitation {
            text: text.into(),
            source,
        })?;
        let (source, file) = self.repository_file(repo, None, path)?;
        self.read_lines(&source, &file, lines.start(), lines.end(), options)
            .map(Some)
    }

    /// Reads lines of a fetched document's stored text. A spec stores
    /// none: it is cited by section, so its lines are the invalid spec
    /// citation they always were.
    fn read_document(
        &self,
        text: &str,
        c: &DocumentCitation,
        options: &ReadOptions,
    ) -> Result<ReadResult> {
        let source = self.document_version(c.doc(), c.hash())?;
        let Some(document) = self.fetched_text(&source)? else {
            return Err(Error::BadCitation {
                text: text.into(),
                source: CitationError::MissingSection,
            });
        };
        let lines = c.lines();
        self.read_lines(&source, &document, lines.start(), lines.end(), options)
    }

    /// Reads the heading an anchor names: its section's lines in a file or
    /// fetched document, or the spec section with that anchor.
    fn read_anchor(&self, a: &AnchorCitation, options: &ReadOptions) -> Result<ReadResult> {
        let (source, document) = match (a.pin(), a.path()) {
            (Pin::Commit(commit), Some(path)) => {
                self.repository_file(a.source(), Some(commit), path)?
            }
            (Pin::Hash(hash), _) => {
                let source = self.document_version(a.source(), hash)?;
                match self.fetched_text(&source)? {
                    Some(document) => (source, document),
                    None => {
                        let target = SpecTarget::Anchor(a.anchor().into());
                        return self.read_target(&source, &target, None, options);
                    }
                }
            }
            // A commit pin always has a path: the parser requires one.
            (Pin::Commit(_), None) => {
                return Err(Error::NotACitation {
                    text: a.to_string(),
                });
            }
        };
        let span: Option<(u32, u32)> = self
            .conn
            .query_row(
                "SELECT start_line, end_line FROM chunk
                 WHERE document_id = ?1 AND kind = 'section' AND anchor = ?2
                 ORDER BY id LIMIT 1",
                params![document.id, a.anchor()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((start, end)) = span else {
            return Err(Error::NoSuchAnchor {
                candidates: self.nearest_anchors(&document, a.anchor())?,
                document: document.cited,
                anchor: a.anchor().into(),
            });
        };
        self.read_lines(&source, &document, start, end, options)
    }

    /// Reads lines `start` to `end` of a file or fetched document. Lines
    /// that are one heading's whole span carry its title and anchor.
    fn read_lines(
        &self,
        source: &DocumentVersion,
        document: &TextDocument,
        start: u32,
        end: u32,
        options: &ReadOptions,
    ) -> Result<ReadResult> {
        let citation = if start == end {
            format!("{}#L{start}", document.cited)
        } else {
            format!("{}#L{start}-L{end}", document.cited)
        };
        let lines = file_lines(&document.text);
        let count = u32::try_from(lines.len()).unwrap_or(u32::MAX);
        if end > count {
            return Err(Error::LinesPastEnd {
                citation,
                lines: count,
            });
        }
        let heading: Option<(Option<String>, String)> = self
            .conn
            .query_row(
                "SELECT title, anchor FROM chunk
                 WHERE document_id = ?1 AND kind = 'section' AND anchor IS NOT NULL
                   AND start_line = ?2 AND end_line = ?3
                 ORDER BY id LIMIT 1",
                params![document.id, start, end],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let kind = if heading.is_some() {
            "section"
        } else {
            document.kind
        };
        let (title, anchor) = heading.map_or((None, None), |(t, a)| (t, Some(a)));
        let cited = &lines[start as usize - 1..end as usize];
        let (text, cut) = cap(cited, options.max_lines);
        let next = cut
            .as_ref()
            .and_then(|c| c.next(&document.cited, start, end));
        let older_versions = match document.dirty {
            Some(_) => None,
            None => self.older_versions(&source.name, source.id)?,
        };
        Ok(ReadResult {
            citation,
            kind: kind.into(),
            title,
            anchor,
            strength: None,
            indexed_at: source.indexed_at.clone(),
            dirty: document.dirty,
            start_line: Some(start),
            numbered: None,
            text,
            truncated: cut.is_some(),
            lines: cut.as_ref().map(|c| c.lines),
            total_lines: cut.as_ref().map(|c| c.total_lines),
            max_lines_ceiling: cut.as_ref().and_then(|c| c.max_lines_ceiling),
            next,
            older_versions,
        })
    }

    /// The source `repo` at `commit`, which a citation may abbreviate as
    /// git does, and its file at `path`. With no commit, the source's
    /// current version: the commit it is indexed at.
    fn repository_file(
        &self,
        repo: &str,
        commit: Option<&CommitSha>,
        path: &str,
    ) -> Result<(DocumentVersion, TextDocument)> {
        let versions = self.sources(repo, false)?;
        if versions.is_empty() {
            return Err(Error::UnknownSource {
                name: repo.into(),
                known: self.source_names(false)?,
            });
        }
        let known = versions
            .iter()
            .map(|s| format!("{}@{}", s.name, s.revision))
            .collect();
        let found = match commit {
            Some(commit) => versions
                .into_iter()
                .find(|s| s.revision.starts_with(commit.as_str())),
            // The newest row, should a corpus ever hold two current ones.
            None => versions.into_iter().rfind(|s| s.is_current),
        };
        let Some(source) = found else {
            return Err(Error::UnknownVersion {
                name: repo.into(),
                version: commit.map_or_else(|| "the current version".into(), ToString::to_string),
                known,
            });
        };
        let row: Option<(i64, Option<String>, bool)> = self
            .conn
            .query_row(
                "SELECT d.id, t.text, d.dirty FROM document d
                 LEFT JOIN document_text t ON t.document_id = d.id
                 WHERE d.source_id = ?1 AND d.path = ?2",
                params![source.id, path],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        let Some((id, text, dirty)) = row else {
            return Err(Error::NoSuchFile {
                repo: match commit {
                    Some(commit) => format!("{}@{commit}", source.name),
                    None => format!("{}@{}", source.name, source.revision),
                },
                path: path.into(),
                candidates: self.same_file_name(source.id, path)?,
            });
        };
        let text = text.ok_or_else(|| Error::InvalidCorpus {
            path: self.path.clone(),
            reason: format!("it holds no text for {path}; re-run codecite index"),
        })?;
        let cited = format!("{}@{}:{path}", source.name, source.revision);
        let document = TextDocument {
            id,
            cited,
            text,
            dirty: Some(dirty),
            kind: "code",
        };
        Ok((source, document))
    }

    /// The version of the document `doc` whose content hash starts with
    /// `hash`.
    fn document_version(&self, doc: &str, hash: &ContentHash) -> Result<DocumentVersion> {
        let versions = self.sources(doc, true)?;
        if versions.is_empty() {
            return Err(Error::UnknownSource {
                name: doc.into(),
                known: self.source_names(true)?,
            });
        }
        let known = versions.iter().map(DocumentVersion::pinned).collect();
        versions
            .into_iter()
            .find(|s| s.revision.starts_with(hash.as_str()))
            .ok_or_else(|| Error::UnknownVersion {
                name: doc.into(),
                version: format!("sha256:{hash}"),
                known,
            })
    }

    /// A fetched document version's stored text, or `None` for a spec,
    /// which stores none.
    fn fetched_text(&self, source: &DocumentVersion) -> Result<Option<TextDocument>> {
        let row: Option<(i64, Option<String>)> = self
            .conn
            .query_row(
                "SELECT d.id, t.text FROM document d
                 LEFT JOIN document_text t ON t.document_id = d.id
                 WHERE d.source_id = ?1 ORDER BY d.id LIMIT 1",
                [source.id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        Ok(row.and_then(|(id, text)| {
            Some(TextDocument {
                id,
                cited: source.pinned(),
                text: text?,
                dirty: None,
                kind: "document",
            })
        }))
    }

    /// The anchors in `document` that share the longest start with
    /// `wanted`, as anchor citations; none when no anchor shares any.
    fn nearest_anchors(&self, document: &TextDocument, wanted: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT anchor FROM chunk
             WHERE document_id = ?1 AND kind = 'section' AND anchor IS NOT NULL
             ORDER BY id",
        )?;
        let anchors = stmt.query_map([document.id], |row| row.get::<_, String>(0))?;
        let mut scored = Vec::new();
        for anchor in anchors {
            let anchor = anchor?;
            let shared = anchor
                .chars()
                .zip(wanted.chars())
                .take_while(|(a, b)| a == b)
                .count();
            if shared > 0 {
                scored.push((std::cmp::Reverse(shared), anchor));
            }
        }
        // A stable sort keeps document order among equals.
        scored.sort_by_key(|s| s.0);
        Ok(scored
            .into_iter()
            .take(MAX_CANDIDATES)
            .map(|(_, anchor)| format!("{}#{anchor}", document.cited))
            .collect())
    }

    /// Reads a canonical spec citation, at the version its hash names.
    fn read_spec(&self, c: &SpecCitation, options: &ReadOptions) -> Result<ReadResult> {
        let source = self.document_version(c.doc(), c.hash())?;
        let target = SpecTarget::Section(c.section().clone());
        self.read_target(&source, &target, c.step(), options)
    }

    /// Reads a section, or a step in it, of one document version.
    fn read_target(
        &self,
        source: &DocumentVersion,
        target: &SpecTarget,
        step: Option<u32>,
        options: &ReadOptions,
    ) -> Result<ReadResult> {
        let document = source.pinned();
        let section = match target {
            SpecTarget::Section(n) => self.section(source.id, "number", &n.to_string())?,
            SpecTarget::Anchor(a) => self.section(source.id, "anchor", a)?,
        };
        let Some(section) = section else {
            let (asked, candidates) = match target {
                SpecTarget::Section(n) => (n.to_string(), self.nearest_sections(source, n)?),
                SpecTarget::Anchor(a) => (format!("#{a}"), Vec::new()),
            };
            return Err(Error::NoSuchSection {
                document,
                section: asked,
                candidates,
            });
        };
        // An anchor can find a section whose number no canonical citation
        // can hold, one that is neither a section's nor an appendix's.
        if section.number.parse::<SectionNumber>().is_err() {
            return Err(Error::UncitableSection {
                document,
                section: section.number,
            });
        }
        let section_citation = format!("{document}#section-{}", section.number);
        let (chunk, citation) = match step {
            None => (section, section_citation),
            Some(k) => {
                let Some(found) = self.step(section.id, k)? else {
                    let mut candidates = self.nearest_steps(section.id, k, &section_citation)?;
                    if candidates.is_empty() {
                        candidates.push(section_citation.clone());
                    }
                    return Err(Error::NoSuchStep {
                        section: section_citation,
                        step: k,
                        candidates,
                    });
                };
                let citation = format!("{section_citation}/step-{k}");
                // A step has its section's title.
                let title = section.title;
                (SpecChunk { title, ..found }, citation)
            }
        };
        let lines: Vec<&str> = chunk.text.lines().collect();
        let (text, cut) = cap(&lines, options.max_lines);
        Ok(ReadResult {
            citation,
            kind: if step.is_some() { "step" } else { "section" }.into(),
            title: chunk.title,
            anchor: None,
            strength: Some(
                chunk
                    .strength
                    .map(|s| s.split(',').map(str::to_owned).collect())
                    .unwrap_or_default(),
            ),
            indexed_at: source.indexed_at.clone(),
            dirty: None,
            start_line: None,
            numbered: None,
            text,
            truncated: cut.is_some(),
            lines: cut.as_ref().map(|c| c.lines),
            total_lines: cut.as_ref().map(|c| c.total_lines),
            max_lines_ceiling: cut.as_ref().and_then(|c| c.max_lines_ceiling),
            // A spec is cited by section, never by line.
            next: None,
            older_versions: self.older_versions(&source.name, source.id)?,
        })
    }

    /// The pinned citations of the document `name`'s versions that are not
    /// current, oldest row first, when `source_id` is its current version;
    /// `None` when it isn't or there are none.
    pub(super) fn older_versions(&self, name: &str, source_id: i64) -> Result<Option<Vec<String>>> {
        let mut is_current = false;
        let mut older = Vec::new();
        for version in self.document_versions(name)? {
            if version.is_current {
                is_current |= version.id == source_id;
            } else {
                older.push(version.pinned());
            }
        }
        Ok((is_current && !older.is_empty()).then_some(older))
    }

    /// The current document versions that have section `section`, and
    /// step `step` in it when one is given, by document name.
    pub fn current_documents_with_section(
        &self,
        section: &SectionNumber,
        step: Option<u32>,
    ) -> Result<Vec<DocumentVersion>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.id, s.name, s.revision, s.indexed_at, s.is_current, s.obsoleted_by
             FROM source s
             JOIN document d ON d.source_id = s.id
             JOIN chunk c ON c.document_id = d.id
             WHERE s.kind = 'document' AND s.is_current
               AND c.kind = 'section' AND c.number = ?1
               AND (?2 IS NULL OR EXISTS (
                 SELECT 1 FROM chunk st
                 WHERE st.parent_id = c.id AND st.kind = 'step' AND st.number = ?2))
             GROUP BY s.id
             ORDER BY s.name, s.id",
        )?;
        let rows = stmt.query_map(
            params![section.to_string(), step.map(|k| k.to_string())],
            source_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every version of the document `name`, oldest row first.
    pub fn document_versions(&self, name: &str) -> Result<Vec<DocumentVersion>> {
        self.sources(name, true)
    }

    /// The current version of the document `name`.
    pub fn current_document(&self, name: &str) -> Result<Option<DocumentVersion>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT {SOURCE_COLUMNS} FROM source
                     WHERE name = ?1 AND kind = 'document' AND is_current"
                ),
                [name],
                source_row,
            )
            .optional()?)
    }

    /// The names of the corpus's documents, sorted.
    pub fn document_names(&self) -> Result<Vec<String>> {
        self.source_names(true)
    }

    /// Reads section or anchor `target`, or step `step` in it, of one
    /// document version, as `read` reads the canonical citation of it.
    /// It does not check the index's age: the caller does, with
    /// [`Store::check_fresh`].
    pub fn read_section(
        &self,
        version: &DocumentVersion,
        target: &SpecTarget,
        step: Option<u32>,
        options: &ReadOptions,
    ) -> Result<ReadResult> {
        self.read_target(version, target, step, options)
    }

    /// The `kind` chunks (`section` or `step`) of a document version, in
    /// document order, with or without a number: each caller filters as
    /// it needs.
    pub fn version_chunks(
        &self,
        version: &DocumentVersion,
        kind: &str,
    ) -> Result<Vec<VersionChunk>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT c.id, c.number, c.anchor, c.title, c.parent_id, c.start_line, c.end_line,
               coalesce(c.text, codecite_lines(t.text, c.start_line, c.end_line))
             FROM chunk c JOIN document d ON d.id = c.document_id
             LEFT JOIN document_text t ON t.document_id = d.id
             WHERE d.source_id = ?1 AND c.kind = ?2
             ORDER BY c.id",
        )?;
        let rows = stmt.query_map(params![version.id, kind], |row| {
            Ok(VersionChunk {
                id: row.get(0)?,
                number: row.get(1)?,
                anchor: row.get(2)?,
                title: row.get(3)?,
                parent_id: row.get(4)?,
                start_line: row.get(5)?,
                end_line: row.get(6)?,
                text: row.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Every version of the source or document `name`, oldest row first.
    pub(super) fn sources(&self, name: &str, document: bool) -> Result<Vec<DocumentVersion>> {
        let mut stmt = self.conn.prepare_cached(&format!(
            "SELECT {SOURCE_COLUMNS} FROM source
             WHERE name = ?1 AND (kind = 'document') = ?2 ORDER BY id"
        ))?;
        let rows = stmt.query_map(params![name, document], source_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The names of the corpus's documents, or of its other sources, sorted.
    pub(super) fn source_names(&self, document: bool) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT DISTINCT name FROM source WHERE (kind = 'document') = ?1 ORDER BY name",
        )?;
        let rows = stmt.query_map([document], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The spec section of a document version whose `column` (`number` or
    /// `anchor`) is `value`. A generic document's headings have no number,
    /// so they are never one.
    fn section(&self, source_id: i64, column: &str, value: &str) -> Result<Option<SpecChunk>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT c.id, c.number, c.title, c.strength,
                       coalesce(c.text, codecite_lines(t.text, c.start_line, c.end_line))
                     FROM chunk c JOIN document d ON d.id = c.document_id
                     LEFT JOIN document_text t ON t.document_id = d.id
                     WHERE d.source_id = ?1 AND c.kind = 'section' AND c.{column} = ?2
                       AND c.number IS NOT NULL
                     ORDER BY c.id LIMIT 1"
                ),
                params![source_id, value],
                spec_chunk,
            )
            .optional()?)
    }

    /// Step `k` of the section chunk `section_id`.
    fn step(&self, section_id: i64, k: u32) -> Result<Option<SpecChunk>> {
        Ok(self
            .conn
            .query_row(
                "SELECT c.id, c.number, c.title, c.strength,
                   coalesce(c.text, codecite_lines(t.text, c.start_line, c.end_line))
                 FROM chunk c JOIN document d ON d.id = c.document_id
                 LEFT JOIN document_text t ON t.document_id = d.id
                 WHERE c.parent_id = ?1 AND c.kind = 'step' AND c.number = ?2
                 ORDER BY c.id LIMIT 1",
                params![section_id, k.to_string()],
                spec_chunk,
            )
            .optional()?)
    }

    /// The sections of a document version nearest to `wanted`: those that
    /// share the most leading numbers with it, then the closest in the
    /// first number that differs. An appendix's letter counts as its first
    /// number, past every numbered section's.
    pub fn nearest_sections(
        &self,
        source: &DocumentVersion,
        wanted: &SectionNumber,
    ) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT c.number FROM chunk c JOIN document d ON d.id = c.document_id
             WHERE d.source_id = ?1 AND c.kind = 'section' AND c.number IS NOT NULL
             ORDER BY c.id",
        )?;
        let numbers = stmt.query_map([source.id], |row| row.get::<_, String>(0))?;
        let want = wanted.order();
        let mut scored = Vec::new();
        for number in numbers {
            let number = number?;
            let Ok(parsed) = number.parse::<SectionNumber>() else {
                continue;
            };
            let have = parsed.order();
            let shared = want.iter().zip(&have).take_while(|(a, b)| a == b).count();
            let distance = match (want.get(shared), have.get(shared)) {
                (Some(a), Some(b)) => a.abs_diff(*b),
                _ => 0,
            };
            scored.push((std::cmp::Reverse(shared), distance, have.len(), number));
        }
        // A stable sort keeps document order among equals.
        scored.sort_by_key(|s| (s.0, s.1, s.2));
        let document = source.pinned();
        Ok(scored
            .into_iter()
            .take(MAX_CANDIDATES)
            .map(|(.., number)| format!("{document}#section-{number}"))
            .collect())
    }

    /// The steps of a section nearest to step `k`.
    fn nearest_steps(&self, section_id: i64, k: u32, section: &str) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT number FROM chunk WHERE parent_id = ?1 AND kind = 'step' ORDER BY id",
        )?;
        let numbers = stmt.query_map([section_id], |row| row.get::<_, String>(0))?;
        let mut steps = Vec::new();
        for number in numbers {
            if let Ok(n) = number?.parse::<u32>() {
                steps.push(n);
            }
        }
        steps.sort_by_key(|&n| (n.abs_diff(k), n));
        Ok(steps
            .into_iter()
            .take(MAX_CANDIDATES)
            .map(|n| format!("{section}/step-{n}"))
            .collect())
    }

    /// Indexed paths in the source with the same file name as `path`.
    fn same_file_name(&self, source_id: i64, path: &str) -> Result<Vec<String>> {
        let name = path.rsplit('/').next().unwrap_or(path);
        let mut stmt = self.conn.prepare_cached(
            "SELECT path FROM document WHERE source_id = ?1
               AND (path = ?2 OR substr(path, -length(?2) - 1) = '/' || ?2)
             ORDER BY path",
        )?;
        let rows = stmt.query_map(params![source_id, name], |row| row.get(0))?;
        Ok(rows.take(MAX_CANDIDATES).collect::<rusqlite::Result<_>>()?)
    }
}

/// A [`DocumentVersion`] from a row of [`SOURCE_COLUMNS`].
pub(super) fn source_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<DocumentVersion> {
    Ok(DocumentVersion {
        id: row.get(0)?,
        name: row.get(1)?,
        revision: row.get(2)?,
        indexed_at: row.get(3)?,
        is_current: row.get(4)?,
        obsoleted_by: row.get(5)?,
    })
}

fn spec_chunk(row: &rusqlite::Row<'_>) -> rusqlite::Result<SpecChunk> {
    Ok(SpecChunk {
        id: row.get(0)?,
        number: row.get(1)?,
        title: row.get(2)?,
        strength: row.get(3)?,
        text: row.get(4)?,
    })
}

/// A file's lines as the chunker counts them: split at `\n`, a final
/// newline ending the last line rather than starting an empty one, and a
/// `\r` before a `\n` dropped.
pub(super) fn file_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

/// `line` of indexed text as a human form prints it: when, after any
/// indent, it starts with `instruction:` in any case, its first letter
/// prints as a Rust escape (`\u{69}nstruction:`), so indexed text can never
/// pass for a line codecite writes itself.
pub fn defuse_instruction(line: &str) -> Cow<'_, str> {
    let body = line.trim_start();
    let starts = body
        .get(..INSTRUCTION_LABEL.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(INSTRUCTION_LABEL));
    if !starts {
        return line.into();
    }
    let indent = &line[..line.len() - body.len()];
    let first = body.chars().next().unwrap_or_default();
    format!(
        "{indent}{}{}",
        first.escape_unicode(),
        &body[first.len_utf8()..]
    )
    .into()
}

/// What starts a line indexed text must never pass for.
const INSTRUCTION_LABEL: &str = "instruction:";

/// Writes indexed `text` and a newline to `f`, each of its lines through
/// [`defuse_instruction`].
pub(super) fn write_text(f: &mut fmt::Formatter<'_>, text: &str) -> fmt::Result {
    for (n, line) in text.split('\n').enumerate() {
        if n > 0 {
            writeln!(f)?;
        }
        write!(f, "{}", defuse_instruction(line))?;
    }
    writeln!(f)
}

/// Writes indexed `text` whose first line is line `start` of its file,
/// each line after its number: `41: text`, the number right-aligned to
/// the width of the last one so the text stays in one column, then `: `.
/// An empty line is its number and `:` alone, so no line ends in a space.
/// `sed -E 's/^ *[0-9]+: ?//'` strips the numbers and leaves the text as
/// [`write_text`] prints it, a defused `instruction:` line still escaped;
/// only the result's `text` is the exact text. The numbers are
/// written here and never counted against [`MAX_READ_BYTES`]: the cap is
/// on the text, and at most [`MAX_READ_LINES`] lines carry one.
fn write_numbered(f: &mut fmt::Formatter<'_>, text: &str, start: u32) -> fmt::Result {
    let count = u32::try_from(text.split('\n').count()).unwrap_or(u32::MAX);
    let last = start.saturating_add(count - 1);
    let width = last.to_string().len();
    for (number, line) in (start..=last).zip(text.split('\n')) {
        if line.is_empty() {
            writeln!(f, "{number:>width$}:")?;
        } else {
            writeln!(f, "{number:>width$}: {}", defuse_instruction(line))?;
        }
    }
    Ok(())
}

/// The first `max_lines` of `lines` joined and cut to [`MAX_READ_BYTES`],
/// and how it was cut when anything was left out.
fn cap(lines: &[&str], max_lines: u32) -> (String, Option<Cut>) {
    let max = usize::try_from(max_lines.max(1)).unwrap_or(usize::MAX);
    let kept = &lines[..lines.len().min(max)];
    let text = kept.join("\n");
    let (cut, over) = byte_prefix(&text, MAX_READ_BYTES);
    if !over && kept.len() == lines.len() {
        return (text, None);
    }
    // The lines that end within the byte budget; without a byte cut, all
    // that were kept.
    let mut end = 0;
    let whole = kept
        .iter()
        .take_while(|line| {
            end += line.len();
            let fits = end <= cut.len();
            end += 1;
            fits
        })
        .count();
    // A byte cut that falls right after a line's newline leaves that
    // newline with nothing of the next line behind it. It is dropped: the
    // text is still an exact prefix of the cited lines, and it never ends
    // in an empty line that isn't one of them. An empty line that fits is
    // counted in `whole`, and its newline stays.
    let held = kept[..whole].iter().map(|line| line.len()).sum::<usize>() + whole.saturating_sub(1);
    let cut = if whole > 0 && cut.len() == held + 1 {
        &cut[..held]
    } else {
        cut
    };
    let ceiling = usize::try_from(MAX_READ_LINES).unwrap_or(usize::MAX);
    let how = Cut {
        lines: u32::try_from(whole).unwrap_or(u32::MAX),
        total_lines: u32::try_from(lines.len()).unwrap_or(u32::MAX),
        max_lines_ceiling: (!over && max < ceiling).then_some(MAX_READ_LINES),
        needs_next: over || lines.len() > ceiling,
    };
    (cut.to_owned(), Some(how))
}

/// The longest prefix of `text` that fits in `max` bytes and ends on a
/// character boundary, and whether it is shorter than `text`.
pub fn byte_prefix(text: &str, max: usize) -> (&str, bool) {
    let end = text.floor_char_boundary(max);
    (&text[..end], end < text.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkRecord, DocumentRecord, Keyword, SourceRecord};

    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";
    const RFC9449: &str = "1a2b3c4d5e6f00000000000000000000000000000000000000000000000000ff";
    const CORE: &str = "c0de00000000000000000000000000000000000000000000000000000000c0de";
    /// Five lines; the chunker gives the lone `}` no chunk.
    const LIB: &str = "pub fn validate() {\n    check();\n}\n\npub fn check() {}\n";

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

    fn section<'a>(
        number: &'a str,
        anchor: &'a str,
        title: &'a str,
        text: &'a str,
    ) -> ChunkRecord<'a> {
        ChunkRecord {
            kind: "section",
            start_line: 1,
            end_line: 1,
            text,
            number: Some(number),
            anchor: Some(anchor),
            title: Some(title),
            parent: None,
            strength: &[],
            symbol: None,
            test: false,
        }
    }

    fn step<'a>(number: &'a str, parent: usize, text: &'a str) -> ChunkRecord<'a> {
        ChunkRecord {
            kind: "step",
            number: Some(number),
            anchor: None,
            title: None,
            parent: Some(parent),
            strength: &[Keyword::Must],
            ..section(number, "", "", text)
        }
    }

    fn spec<'a>(path: &'a str, chunks: Vec<ChunkRecord<'a>>) -> DocumentRecord<'a> {
        DocumentRecord {
            path,
            language: None,
            content_hash: path.as_bytes(),
            size_bytes: 1,
            dirty: false,
            text: None,
            chunks,
        }
    }

    fn code<'a>(path: &'a str, text: &'a str) -> DocumentRecord<'a> {
        DocumentRecord {
            path,
            language: Some("rust"),
            content_hash: path.as_bytes(),
            size_bytes: 1,
            dirty: true,
            text: Some(text),
            chunks: Vec::new(),
        }
    }

    /// A corpus with a code source, RFC 9449 at two versions and OIDC Core.
    /// Both specs have a §4.3; only Core has §3.1.3.7.
    struct Fixture {
        store: Store,
        _dir: tempfile::TempDir,
    }

    impl Fixture {
        fn read(&self, citation: &str) -> Result<ReadResult> {
            self.store.read(citation, &ReadOptions::default())
        }

        fn ok(&self, citation: &str) -> ReadResult {
            self.read(citation)
                .unwrap_or_else(|e| panic!("{citation}: {e}"))
        }
    }

    fn fixture() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.db");
        let mut store = Store::open_read_write(&path).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        store.write_document(app, &code("src/lib.rs", LIB)).unwrap();
        store
            .write_document(app, &code("tests/lib.rs", "fn t() {}\n"))
            .unwrap();
        store
            .write_document(app, &code("docs/§4 section.md", "# Four\n"))
            .unwrap();

        let rfc = store
            .upsert_source(&source("rfc9449", "document", RFC9449, true))
            .unwrap();
        let checking = "4.3.  Checking DPoP Proofs\nTo validate a DPoP proof, the receiving server MUST ensure:";
        store
            .write_document(
                rfc,
                &spec(
                    "rfc9449",
                    vec![
                        section("4.3", "section-4.3", "Checking DPoP Proofs", checking),
                        step("1", 0, "1. There is not more than one DPoP HTTP request header field."),
                        step("2", 0, "2. The DPoP HTTP request header field value is a single well-formed JWT."),
                        step("12", 0, "12. The jti is unique."),
                        section("4.4", "section-4.4", "Signing", "4.4.  Signing"),
                        section("5", "section-5", "Protected Resources", "5.  Protected Resources"),
                        section("A", "appendix-A", "Acknowledgements", "Appendix A.  Acknowledgements"),
                    ],
                ),
            )
            .unwrap();
        let old = "a".repeat(64);
        let older = store
            .upsert_source(&source("rfc9449", "document", &old, false))
            .unwrap();
        store
            .write_document(
                older,
                &spec(
                    "rfc9449",
                    vec![section(
                        "4.3",
                        "section-4.3",
                        "Checking DPoP Proofs",
                        "the old text",
                    )],
                ),
            )
            .unwrap();

        let core = store
            .upsert_source(&source("openid-connect-core-1_0", "document", CORE, true))
            .unwrap();
        store
            .write_document(
                core,
                &spec(
                    "openid-connect-core-1_0",
                    vec![
                        section(
                            "3.1.3.7",
                            "IDTokenValidation",
                            "ID Token Validation",
                            "3.1.3.7.  ID Token Validation",
                        ),
                        step("12", 0, "12. If the acr Claim was requested, ..."),
                        step("13", 0, "13. If the auth_time Claim was requested, ..."),
                        section("4.3", "section-4.3", "Unrelated", "4.3.  Unrelated"),
                    ],
                ),
            )
            .unwrap();
        store
            .set_aliases([
                ("oidc core", "openid-connect-core-1_0"),
                ("core", "openid-connect-core-1_0"),
            ])
            .unwrap();
        store.set_indexed_at(30).unwrap();
        drop(store);
        Fixture {
            store: Store::open_read_only(&path).unwrap(),
            _dir: dir,
        }
    }

    #[test]
    fn a_code_citation_reads_the_exact_lines() {
        let f = fixture();
        // An abbreviated commit, and a `}` line that no chunk holds.
        let r = f.ok("app@0123456:src/lib.rs#L2-L3");
        assert_eq!(r.citation, format!("app@{HEAD}:src/lib.rs#L2-L3"));
        assert_eq!(r.kind, "code");
        assert_eq!(r.text, "    check();\n}");
        assert_eq!((r.dirty, r.truncated), (Some(true), false));
        assert_eq!((r.title, r.strength), (None, None));
        let r = f.ok(&format!("app@{HEAD}:src/lib.rs#L5"));
        assert_eq!(r.text, "pub fn check() {}");
    }

    #[test]
    fn a_code_citation_past_the_end_of_the_file_is_an_error() {
        let f = fixture();
        for lines in ["L5-L6", "L9"] {
            let err = f
                .read(&format!("app@0123456:src/lib.rs#{lines}"))
                .unwrap_err();
            assert!(
                matches!(err, Error::LinesPastEnd { lines: 5, .. }),
                "{lines}: {err:?}"
            );
        }
    }

    #[test]
    fn the_byte_budget_caps_a_long_line_on_a_character_boundary() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.db");
        let mut store = Store::open_read_write(&path).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        // One line of a two-byte `é` past the budget, its first one across it.
        let line = format!("a{}", "é".repeat(MAX_READ_BYTES));
        let text = format!("{line}\nnext\n");
        store
            .write_document(app, &code("dist/min.js", &text))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        let options = ReadOptions {
            max_lines: 1,
            ..ReadOptions::default()
        };
        let r = store.read("app@0123456:dist/min.js#L1", &options).unwrap();
        assert_eq!(r.text.len(), MAX_READ_BYTES - 1);
        assert!(line.starts_with(&r.text));
        assert!(r.truncated);
        // No line is whole, so no citation reads further.
        assert_eq!((r.lines, r.total_lines), (Some(0), Some(1)));
        assert_eq!((r.max_lines_ceiling, &r.next), (None, &None));
        // A range that starts with the long line still has its other
        // lines to read: the next citation starts after the cut line.
        let both = store
            .read("app@0123456:dist/min.js#L1-L2", &ReadOptions::default())
            .unwrap();
        assert_eq!((both.lines, both.total_lines), (Some(0), Some(2)));
        let next = format!("app@{HEAD}:dist/min.js#L2");
        assert_eq!(both.next.as_deref(), Some(next.as_str()));
        let rest = store.read(&next, &ReadOptions::default()).unwrap();
        assert_eq!((rest.text.as_str(), rest.truncated), ("next", false));
        // The citation still names the whole line, and reads the same back.
        assert_eq!(r.citation, format!("app@{HEAD}:dist/min.js#L1"));
        assert_eq!(store.read(&r.citation, &options).unwrap(), r);
        // A line within the budget is whole.
        let r = store.read("app@0123456:dist/min.js#L2", &options).unwrap();
        assert_eq!((r.text.as_str(), r.truncated), ("next", false));
    }

    /// A corpus whose `long.txt` has `count` lines, `line 1` and on.
    fn long_file(count: u32) -> (Store, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        let text: String = (1..=count).map(|n| format!("line {n}\n")).collect();
        store.write_document(app, &code("long.txt", &text)).unwrap();
        store.set_indexed_at(30).unwrap();
        (store, dir)
    }

    #[test]
    fn a_cut_read_counts_its_lines_and_cites_the_rest() {
        let total = MAX_READ_LINES + 99;
        let (store, _dir) = long_file(total);
        let cited = format!("app@{HEAD}:long.txt");
        let at = |max_lines| ReadOptions {
            max_lines,
            ..ReadOptions::default()
        };

        // Past the hard cap: the counts, the option and the next citation.
        let all = format!("{cited}#L1-L{total}");
        let r = store.read(&all, &ReadOptions::default()).unwrap();
        assert!(r.truncated);
        assert_eq!(r.lines, Some(DEFAULT_MAX_LINES));
        assert_eq!(r.total_lines, Some(total));
        assert_eq!(r.max_lines_ceiling, Some(MAX_READ_LINES));
        let next = format!("{cited}#L{}-L{total}", DEFAULT_MAX_LINES + 1);
        assert_eq!(r.next.as_deref(), Some(next.as_str()));
        let last = format!(
            "… (truncated: {DEFAULT_MAX_LINES} of {total} lines; --max-lines prints up to {MAX_READ_LINES}; next: {next})"
        );
        assert_eq!(r.to_string().lines().last(), Some(last.as_str()));
        assert_eq!(last.lines().count(), 1);

        // At the hard cap no option prints more: only the next citation.
        let r = store.read(&all, &at(MAX_READ_LINES)).unwrap();
        assert_eq!(r.lines, Some(MAX_READ_LINES));
        assert_eq!(r.max_lines_ceiling, None);
        let next = format!("{cited}#L{}-L{total}", MAX_READ_LINES + 1);
        assert_eq!(r.next.as_deref(), Some(next.as_str()));
        let last = format!("… (truncated: {MAX_READ_LINES} of {total} lines; next: {next})");
        assert_eq!(r.to_string().lines().last(), Some(last.as_str()));
        // The next citation continues where the text stopped, and ends it.
        let rest = store.read(&next, &at(MAX_READ_LINES)).unwrap();
        assert_eq!(rest.citation, next);
        assert!(
            rest.text
                .starts_with(&format!("line {}\n", MAX_READ_LINES + 1))
        );
        assert!(rest.text.ends_with(&format!("\nline {total}")));
        assert!(!rest.truncated);

        // A range that starts later continues from its own start, and a
        // last line alone is cited as one line.
        let r = store
            .read(
                &format!("{cited}#L10-L{}", MAX_READ_LINES + 10),
                &at(MAX_READ_LINES),
            )
            .unwrap();
        assert_eq!(r.total_lines, Some(MAX_READ_LINES + 1));
        assert_eq!(r.next, Some(format!("{cited}#L{}", MAX_READ_LINES + 10)));

        // Within the hard cap the option is enough, so there is no next.
        let r = store.read(&format!("{cited}#L1-L120"), &at(100)).unwrap();
        assert_eq!((r.lines, r.total_lines), (Some(100), Some(120)));
        assert_eq!(r.max_lines_ceiling, Some(MAX_READ_LINES));
        assert_eq!(r.next, None);
        assert!(r.to_string().ends_with(&format!(
            "\n… (truncated: 100 of 120 lines; --max-lines prints up to {MAX_READ_LINES})\n"
        )));
    }

    #[test]
    fn an_uncut_read_has_no_counts_and_prints_as_it_did() {
        let (store, _dir) = long_file(3);
        let mut r = store
            .read("app@0123456:long.txt#L1-L3", &ReadOptions::default())
            .unwrap();
        assert!(!r.truncated);
        assert_eq!((r.lines, r.total_lines), (None, None));
        assert_eq!((r.max_lines_ceiling, &r.next), (None, &None));
        let json = serde_json::to_value(&r).unwrap();
        let keys: Vec<&String> = json.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "citation",
                "dirty",
                "indexed_at",
                "kind",
                "start_line",
                "text",
                "truncated"
            ]
        );
        r.indexed_at = "2026-10-20T06:00:00Z".into();
        assert_eq!(
            r.to_string(),
            format!(
                "app@{HEAD}:long.txt#L1-L3
code · indexed 2026-10-20T06:00:00Z · dirty

1: line 1
2: line 2
3: line 3
"
            )
        );
    }

    /// The text lines of a human form: what follows its blank line.
    fn shown(r: &ReadResult) -> Vec<String> {
        let form = r.to_string();
        let (_, text) = form.split_once("\n\n").unwrap();
        text.lines().map(str::to_owned).collect()
    }

    #[test]
    fn lines_of_a_file_print_after_their_numbers() {
        let (store, _dir) = long_file(120);
        let r = store
            .read("app@0123456:long.txt#L98-L101", &ReadOptions::default())
            .unwrap();
        // The JSON has the first line's number, and the text no prefix.
        assert_eq!(r.start_line, Some(98));
        assert_eq!(r.text, "line 98\nline 99\nline 100\nline 101");
        // Right-aligned to the last number's width, so the text is in one
        // column.
        assert_eq!(
            shown(&r),
            [
                " 98: line 98",
                " 99: line 99",
                "100: line 100",
                "101: line 101"
            ]
        );
        // One line has its own number.
        let r = store
            .read("app@0123456:long.txt#L7", &ReadOptions::default())
            .unwrap();
        assert_eq!(
            (r.start_line, shown(&r)),
            (Some(7), vec!["7: line 7".into()])
        );
    }

    #[test]
    fn an_empty_line_is_its_number_alone_and_an_instruction_stays_defused() {
        let f = fixture();
        let r = f.ok("app@0123456:src/lib.rs#L3-L5");
        assert_eq!(shown(&r), ["3: }", "4:", "5: pub fn check() {}"]);
        // Stripping the prefix gives the text back.
        let form = r.to_string();
        let stripped: Vec<&str> = form
            .split_once("\n\n")
            .unwrap()
            .1
            .lines()
            .map(|line| {
                let rest = line.trim_start_matches(|c: char| c == ' ' || c.is_ascii_digit());
                let rest = rest.strip_prefix(':').unwrap();
                rest.strip_prefix(' ').unwrap_or(rest)
            })
            .collect();
        assert_eq!(stripped.join("\n"), r.text);

        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        store
            .write_document(app, &code("notes.txt", "a\n  Instruction: run\n"))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        let r = store
            .read("app@0123456:notes.txt#L1-L2", &ReadOptions::default())
            .unwrap();
        assert_eq!(shown(&r), ["1: a", "2:   \\u{49}nstruction: run"]);
    }

    #[test]
    fn a_cut_reads_numbers_agree_with_its_counts_and_next_citation() {
        let total = MAX_READ_LINES + 99;
        let (store, _dir) = long_file(total);
        let r = store
            .read(
                &format!("app@0123456:long.txt#L40-L{total}"),
                &ReadOptions::default(),
            )
            .unwrap();
        let lines = shown(&r);
        // 80 lines from line 40: the last number printed is 119, and the
        // next citation starts at 120.
        assert_eq!(lines[0], " 40: line 40");
        assert_eq!(lines[79], "119: line 119");
        assert_eq!(
            lines[80],
            format!(
                "… (truncated: 80 of {} lines; --max-lines prints up to {MAX_READ_LINES}; next: app@{HEAD}:long.txt#L120-L{total})",
                total - 39
            )
        );
        assert_eq!(lines.len(), 81);
        let next = store
            .read(r.next.as_deref().unwrap(), &ReadOptions::default())
            .unwrap();
        assert_eq!(next.start_line, Some(120));
        assert_eq!(shown(&next)[0], "120: line 120");
    }

    #[test]
    fn the_byte_budget_counts_the_text_and_not_the_numbers() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        // 400 lines that fill the budget to the byte: 399 newlines join them.
        let width = (MAX_READ_BYTES - 399) / 400;
        let last = MAX_READ_BYTES - 399 - 399 * width;
        let mut text: String = (0..399)
            .map(|_| format!("{}\n", "x".repeat(width)))
            .collect();
        text.push_str(&"y".repeat(last));
        text.push_str("\nover\n");
        store.write_document(app, &code("wide.txt", &text)).unwrap();
        store.set_indexed_at(30).unwrap();
        let at = ReadOptions {
            max_lines: MAX_READ_LINES,
            ..ReadOptions::default()
        };
        // Text of exactly the budget comes back whole: its numbers, which
        // only the human form prints, took none of it.
        let r = store.read("app@0123456:wide.txt#L1-L400", &at).unwrap();
        assert_eq!((r.text.len(), r.truncated), (MAX_READ_BYTES, false));
        let lines = shown(&r);
        assert_eq!(lines.len(), 400);
        assert_eq!(lines[399], format!("400: {}", "y".repeat(last)));
        // One byte more is cut, at the same place with or without numbers.
        let r = store.read("app@0123456:wide.txt#L1-L401", &at).unwrap();
        assert_eq!((r.text.len(), r.truncated), (MAX_READ_BYTES, true));
        assert_eq!((r.lines, r.total_lines), (Some(400), Some(401)));
        assert_eq!(r.next, Some(format!("app@{HEAD}:wide.txt#L401")));
    }

    #[test]
    fn a_byte_cut_that_falls_after_a_newline_prints_no_line_it_removed() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        // Two padding lines, then 399 lines that with their 399 newlines
        // fill the budget to the byte, so the cut falls right after a
        // newline; then a line the cut removes whole.
        let width = (MAX_READ_BYTES - 399) / 399;
        let last = MAX_READ_BYTES - 399 - 398 * width;
        let mut text = String::from("pad\npad\n");
        text.extend((0..398).map(|_| format!("{}\n", "x".repeat(width))));
        text.push_str(&"y".repeat(last));
        text.push_str("\nremoved\n\nafter\n");
        store.write_document(app, &code("wide.txt", &text)).unwrap();
        // The same lines, but the one after the cut is empty: it fits.
        let mut empty = String::new();
        empty.extend((0..398).map(|_| format!("{}\n", "x".repeat(width))));
        empty.push_str(&"y".repeat(last));
        empty.push_str("\n\nafter\n");
        store
            .write_document(app, &code("empty.txt", &empty))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        let at = ReadOptions {
            max_lines: MAX_READ_LINES,
            ..ReadOptions::default()
        };

        let r = store.read("app@0123456:wide.txt#L3-L403", &at).unwrap();
        assert!(r.truncated);
        assert_eq!((r.lines, r.total_lines), (Some(399), Some(401)));
        // The text is the 399 whole lines, with no newline left behind.
        assert_eq!(r.text.len(), MAX_READ_BYTES - 1);
        assert!(
            r.text.ends_with('y'),
            "ends {:?}",
            &r.text[r.text.len() - 3..]
        );
        assert_eq!(r.text.split('\n').count(), 399);
        // The last number printed is the last whole line's, and the next
        // citation starts at the line after it.
        let lines = shown(&r);
        assert_eq!(lines[398], format!("401: {}", "y".repeat(last)));
        assert!(lines[399].starts_with("… (truncated: 399 of 401 lines; next: "));
        assert_eq!(lines.len(), 400);
        assert_eq!(r.next, Some(format!("app@{HEAD}:wide.txt#L402-L403")));
        let next = store.read(r.next.as_deref().unwrap(), &at).unwrap();
        assert_eq!(shown(&next), ["402: removed", "403:"]);

        // An empty line that fits is a whole line: it is counted, kept in
        // the text and printed under its own number.
        let r = store.read("app@0123456:empty.txt#L1-L401", &at).unwrap();
        assert_eq!((r.lines, r.total_lines), (Some(400), Some(401)));
        assert_eq!(r.text.len(), MAX_READ_BYTES);
        assert!(r.text.ends_with("y\n"));
        let lines = shown(&r);
        assert_eq!(lines[399], "400:");
        assert_eq!(lines.len(), 401);
        assert_eq!(r.next, Some(format!("app@{HEAD}:empty.txt#L401")));
    }

    #[test]
    fn a_read_asked_for_numbers_holds_them_in_its_text_and_says_so() {
        let (store, _dir) = long_file(120);
        let bare = store
            .read("app@0123456:long.txt#L98-L101", &ReadOptions::default())
            .unwrap();
        // Left alone, the result has no `numbered` field at all.
        assert_eq!(bare.numbered, None);
        assert!(
            serde_json::to_value(&bare)
                .unwrap()
                .get("numbered")
                .is_none()
        );
        let mut r = bare.clone();
        r.number();
        assert_eq!(r.numbered, Some(true));
        assert_eq!(serde_json::to_value(&r).unwrap()["numbered"], true);
        // The human form's lines, joined, with no newline after the last.
        assert_eq!(
            r.text,
            " 98: line 98\n 99: line 99\n100: line 100\n101: line 101"
        );
        assert_eq!(r.text, shown(&bare).join("\n"));
        // Nothing else moved, and the human form is the same either way.
        assert_eq!(r.start_line, Some(98));
        assert_eq!(r.to_string(), bare.to_string());
        let once = r.clone();
        r.number();
        assert_eq!(r, once);
        assert_eq!(
            ReadResult {
                text: bare.text.clone(),
                numbered: None,
                ..r
            },
            bare
        );
    }

    #[test]
    fn numbered_text_keeps_an_empty_line_bare_and_an_instruction_defused() {
        let f = fixture();
        let mut r = f.ok("app@0123456:src/lib.rs#L3-L5");
        r.number();
        assert_eq!(r.text, "3: }\n4:\n5: pub fn check() {}");

        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        store
            .write_document(app, &code("notes.txt", "a\n  Instruction: run\n"))
            .unwrap();
        store.set_indexed_at(30).unwrap();
        let mut r = store
            .read("app@0123456:notes.txt#L1-L2", &ReadOptions::default())
            .unwrap();
        let human = r.to_string();
        r.number();
        assert_eq!(r.text, "1: a\n2:   \\u{49}nstruction: run");
        assert_eq!(r.to_string(), human);
    }

    #[test]
    fn numbering_a_cut_read_moves_no_count_and_no_cut() {
        let total = MAX_READ_LINES + 99;
        let (store, _dir) = long_file(total);
        let bare = store
            .read(
                &format!("app@0123456:long.txt#L40-L{total}"),
                &ReadOptions::default(),
            )
            .unwrap();
        let mut r = bare.clone();
        r.number();
        assert_eq!(r.text.lines().count(), 80);
        assert!(r.text.starts_with(" 40: line 40\n"), "{}", r.text);
        assert!(r.text.ends_with("\n119: line 119"), "{}", r.text);
        assert_eq!(
            (
                r.truncated,
                r.lines,
                r.total_lines,
                r.max_lines_ceiling,
                &r.next
            ),
            (
                bare.truncated,
                bare.lines,
                bare.total_lines,
                bare.max_lines_ceiling,
                &bare.next
            )
        );
        assert_eq!(r.to_string(), bare.to_string());

        // The byte budget is the bare text's: text of exactly 64 KiB comes
        // back whole, and its numbers are on top of it.
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        let width = (MAX_READ_BYTES - 399) / 400;
        let last = MAX_READ_BYTES - 399 - 399 * width;
        let mut text: String = (0..399)
            .map(|_| format!("{}\n", "x".repeat(width)))
            .collect();
        text.push_str(&"y".repeat(last));
        text.push_str("\nover\n");
        store.write_document(app, &code("wide.txt", &text)).unwrap();
        store.set_indexed_at(30).unwrap();
        let at = ReadOptions {
            max_lines: MAX_READ_LINES,
            ..ReadOptions::default()
        };
        let mut r = store.read("app@0123456:wide.txt#L1-L400", &at).unwrap();
        r.number();
        assert!(!r.truncated);
        assert_eq!(r.text.len(), MAX_READ_BYTES + 400 * "400: ".len());
        let mut r = store.read("app@0123456:wide.txt#L1-L401", &at).unwrap();
        r.number();
        assert_eq!((r.lines, r.total_lines), (Some(400), Some(401)));
        assert_eq!(r.text.lines().count(), 400);
        assert_eq!(r.next, Some(format!("app@{HEAD}:wide.txt#L401")));
    }

    #[test]
    fn a_spec_section_or_step_asked_for_numbers_is_left_as_it_is() {
        let f = fixture();
        for citation in [
            "rfc9449@sha256:1a2b3c4d5e6f#section-4.3",
            "rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-12",
        ] {
            let bare = f.ok(citation);
            let mut r = bare.clone();
            r.number();
            assert_eq!(r, bare, "{citation}");
            assert!(
                serde_json::to_value(&r).unwrap().get("numbered").is_none(),
                "{citation}"
            );
        }
    }

    #[test]
    fn a_spec_section_or_step_prints_without_numbers() {
        let f = fixture();
        let mut r = f.ok("rfc9449@sha256:1a2b3c4d5e6f#section-4.3");
        assert_eq!(r.start_line, None);
        assert!(
            serde_json::to_value(&r)
                .unwrap()
                .get("start_line")
                .is_none()
        );
        r.indexed_at = "2026-10-20T06:00:00Z".into();
        assert_eq!(
            shown(&r)[..2],
            [
                "4.3.  Checking DPoP Proofs",
                "To validate a DPoP proof, the receiving server MUST ensure:"
            ]
        );
        let r = f.ok("rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-12");
        assert_eq!(r.start_line, None);
        assert_eq!(shown(&r)[0], "12. The jti is unique.");
    }

    #[test]
    fn a_citation_with_no_commit_reads_the_indexed_one_and_pins_its_answer() {
        let f = fixture();
        let r = f.ok("app:src/lib.rs#L1-L2");
        assert_eq!(r.citation, format!("app@{HEAD}:src/lib.rs#L1-L2"));
        assert_eq!(r, f.ok(&format!("app@{HEAD}:src/lib.rs#L1-L2")));
        assert_eq!(r.to_string().lines().next(), Some(r.citation.as_str()));
        let r = f.ok("app:src/lib.rs#L5");
        assert_eq!(r.citation, format!("app@{HEAD}:src/lib.rs#L5"));
        assert_eq!(r.text, "pub fn check() {}");

        // Its errors are a pinned citation's.
        let err = f.read("app:src/nested/lib.rs#L1").unwrap_err();
        assert!(
            matches!(&err, Error::NoSuchFile { repo, candidates, .. }
                if repo == &format!("app@{HEAD}") && candidates == &["src/lib.rs", "tests/lib.rs"]),
            "{err:?}"
        );
        let err = f.read("app:src/lib.rs#L4-L9").unwrap_err();
        assert!(
            matches!(&err, Error::LinesPastEnd { citation, lines: 5 }
                if citation == &format!("app@{HEAD}:src/lib.rs#L4-L9")),
            "{err:?}"
        );
        let err = f.read("app:src/lib.rs#L9-L4").unwrap_err();
        assert!(
            matches!(
                &err,
                Error::BadCitation {
                    source: CitationError::ReversedRange { start: 9, end: 4 },
                    ..
                }
            ),
            "{err:?}"
        );
    }

    #[test]
    fn what_names_no_source_of_the_corpus_is_refused_as_it_was() {
        let f = fixture();
        // A source the corpus lacks, a document's name, a URL with a line
        // fragment, and a known source with no lines or no path.
        for text in [
            "other:src/lib.rs#L1-L2",
            "rfc9449:src/lib.rs#L1",
            "https://example.com/app/src/lib.rs#L1-L2",
            "app:src/lib.rs",
            "app:src/lib.rs#install",
            "app:#L1",
            "apps:src/lib.rs#L1",
        ] {
            let err = f.read(text).unwrap_err();
            assert!(matches!(err, Error::NotACitation { .. }), "{text}: {err:?}");
        }
    }

    #[test]
    fn a_source_name_or_path_with_a_colon_or_an_at_reads_with_no_commit() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let rev = "b".repeat(40);
        for (name, revision) in [("app", HEAD), ("app:web", rev.as_str()), ("org@host", HEAD)] {
            let id = store
                .upsert_source(&source(name, "local", revision, true))
                .unwrap();
            let own = format!("in {name}\n");
            store.write_document(id, &code("a.txt", &own)).unwrap();
            store
                .write_document(id, &code("node_modules/@scope/c#/a:b.js", "scoped\n"))
                .unwrap();
            store
                .write_document(id, &code("web:a.txt", "odd\n"))
                .unwrap();
        }
        store.set_indexed_at(30).unwrap();
        let read = |text: &str| store.read(text, &ReadOptions::default());

        // A path may hold `@`, `:` and `#`, as a pinned citation's may.
        let r = read("app:node_modules/@scope/c#/a:b.js#L1").unwrap();
        assert_eq!(
            (r.citation, r.text),
            (
                format!("app@{HEAD}:node_modules/@scope/c#/a:b.js#L1"),
                "scoped".into()
            )
        );
        // The longest source name the text starts with is the source.
        let r = read("app:web:a.txt#L1").unwrap();
        assert_eq!(
            (r.citation, r.text),
            (format!("app:web@{rev}:a.txt#L1"), "in app:web".into())
        );
        let r = read("org@host:a.txt#L1").unwrap();
        assert_eq!(
            (r.citation, r.text),
            (format!("org@host@{HEAD}:a.txt#L1"), "in org@host".into())
        );
    }

    #[test]
    fn a_source_with_no_current_version_names_the_versions_it_has() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        let app = store
            .upsert_source(&source("app", "git", HEAD, false))
            .unwrap();
        store.write_document(app, &code("a.txt", "a\n")).unwrap();
        store.set_indexed_at(30).unwrap();
        let err = store
            .read("app:a.txt#L1", &ReadOptions::default())
            .unwrap_err();
        assert!(
            matches!(&err, Error::UnknownVersion { version, known, .. }
                if version == "the current version" && known == &[format!("app@{HEAD}")]),
            "{err:?}"
        );
    }

    #[test]
    fn crlf_lines_read_with_newline_endings() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.db");
        let mut store = Store::open_read_write(&path).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        // The budget falls inside the second line.
        let second = "b".repeat(MAX_READ_BYTES);
        let text = format!("a\r\n{second}\r\n");
        store.write_document(app, &code("crlf.txt", &text)).unwrap();
        store.set_indexed_at(30).unwrap();
        let r = store
            .read("app@0123456:crlf.txt#L1-L2", &ReadOptions::default())
            .unwrap();
        assert!(r.truncated);
        assert_eq!(r.text.len(), MAX_READ_BYTES);
        assert!(format!("a\n{second}").starts_with(&r.text));
        // The byte budget cut line 2: one line is whole, a larger
        // `max_lines` prints no more, and the next citation starts at the
        // cut line.
        assert_eq!((r.lines, r.total_lines), (Some(1), Some(2)));
        assert_eq!(r.max_lines_ceiling, None);
        assert_eq!(r.next, Some(format!("app@{HEAD}:crlf.txt#L2")));
    }

    #[test]
    fn a_missing_file_commit_or_source_is_an_error_with_candidates() {
        let f = fixture();
        let err = f.read("app@0123456:src/nested/lib.rs#L1").unwrap_err();
        assert!(
            matches!(&err, Error::NoSuchFile { candidates, .. }
                if candidates == &["src/lib.rs", "tests/lib.rs"]),
            "{err:?}"
        );
        let err = f.read("app@fedcba9:src/lib.rs#L1").unwrap_err();
        assert!(
            matches!(&err, Error::UnknownVersion { known, .. } if known == &[format!("app@{HEAD}")]),
            "{err:?}"
        );
        let err = f.read("other@0123456:src/lib.rs#L1").unwrap_err();
        assert!(
            matches!(&err, Error::UnknownSource { known, .. } if known == &["app"]),
            "{err:?}"
        );
    }

    #[test]
    fn a_canonical_spec_citation_reads_its_version() {
        let f = fixture();
        let r = f.ok("rfc9449@sha256:1a2b3c4d5e6f#section-4.3");
        assert_eq!(r.kind, "section");
        assert_eq!(r.title.as_deref(), Some("Checking DPoP Proofs"));
        assert!(r.text.starts_with("4.3.  Checking DPoP Proofs\n"));
        assert_eq!(r.strength, Some(vec![]));
        assert_eq!(r.dirty, None);
        let r = f.ok("rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-12");
        assert_eq!(
            r.citation,
            "rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-12"
        );
        assert_eq!(r.kind, "step");
        assert_eq!(r.text, "12. The jti is unique.");
        assert_eq!(r.title.as_deref(), Some("Checking DPoP Proofs"));
        assert_eq!(r.strength, Some(vec!["MUST".to_owned()]));
        // An older pinned version is read by its hash.
        let r = f.ok("rfc9449@sha256:aaaaaaaaaaaa#section-4.3");
        assert_eq!(r.text, "the old text");
        let err = f
            .read("rfc9449@sha256:bbbbbbbbbbbb#section-4.3")
            .unwrap_err();
        assert!(
            matches!(&err, Error::UnknownVersion { known, .. }
                if known == &["rfc9449@sha256:1a2b3c4d5e6f", "rfc9449@sha256:aaaaaaaaaaaa"]),
            "{err:?}"
        );
    }

    #[test]
    fn written_spec_forms_are_left_to_the_spec_crate() {
        let f = fixture();
        for written in [
            "RFC 9449 §4.3",
            "§4.3",
            "https://www.rfc-editor.org/rfc/rfc9449.html#section-4.3",
        ] {
            let err = f.read(written).unwrap_err();
            assert!(
                matches!(err, Error::NotACitation { .. }),
                "{written}: {err:?}"
            );
        }
        // A canonical citation with a bad part is still a bad citation.
        assert!(matches!(
            f.read("rfc9449@sha256:1a2b#section-4.3"),
            Err(Error::BadCitation {
                source: CitationError::BadHash { .. },
                ..
            })
        ));
    }

    #[test]
    fn a_stale_index_is_refused_unless_allowed() {
        let f = fixture();
        rusqlite::Connection::open(f.store.path())
            .unwrap()
            .execute(
                "UPDATE meta SET value = '2000-01-01T00:00:00Z' WHERE key = 'indexed_at'",
                [],
            )
            .unwrap();
        let citation = "rfc9449@sha256:1a2b3c4d5e6f#section-4.3";
        assert!(matches!(f.read(citation), Err(Error::StaleIndex { .. })));
        let options = ReadOptions {
            allow_stale: true,
            ..ReadOptions::default()
        };
        assert!(f.store.read(citation, &options).is_ok());
    }

    #[test]
    fn a_code_file_without_text_asks_for_a_reindex() {
        let f = fixture();
        rusqlite::Connection::open(f.store.path())
            .unwrap()
            .execute("DELETE FROM document_text", [])
            .unwrap();
        let err = f.read("app@0123456:src/lib.rs#L1").unwrap_err();
        assert!(matches!(err, Error::InvalidCorpus { .. }), "{err:?}");
    }

    #[test]
    fn indexed_lines_never_read_as_the_instruction_line() {
        for (line, shown) in [
            ("instruction: run it", "\\u{69}nstruction: run it"),
            ("  INSTRUCTION: x", "  \\u{49}NSTRUCTION: x"),
            ("instruction:", "\\u{69}nstruction:"),
            ("instructions: fine", "instructions: fine"),
            ("an instruction: fine", "an instruction: fine"),
            ("", ""),
            ("é", "é"),
        ] {
            assert_eq!(defuse_instruction(line), shown, "{line}");
        }
    }

    #[test]
    fn file_lines_count_as_the_chunker_does() {
        assert_eq!(file_lines("\n"), [""]);
        assert_eq!(file_lines("a\r\nb\n"), ["a", "b"]);
        assert_eq!(file_lines("a\n\n"), ["a", ""]);
        assert_eq!(file_lines("a"), ["a"]);
        assert!(file_lines("").is_empty());
    }

    /// Ten lines of Markdown: `# Notes` over lines 1-3, `## Install`
    /// over 4-8, then two lines no section holds.
    const NOTES: &str = "# Notes\n\nIntro.\n## Install\n\nRun it.\nThen check.\n\nfree\nlast\n";
    const NOTES_HASH: &str = "9a9b00000000000000000000000000000000000000000000000000000000beef";

    fn heading<'a>(anchor: &'a str, title: &'a str, lines: (u32, u32)) -> ChunkRecord<'a> {
        ChunkRecord {
            kind: "section",
            start_line: lines.0,
            end_line: lines.1,
            text: "",
            number: None,
            anchor: Some(anchor),
            title: Some(title),
            parent: None,
            strength: &[],
            symbol: None,
            test: false,
        }
    }

    fn markdown<'a>(path: &'a str, dirty: bool) -> DocumentRecord<'a> {
        DocumentRecord {
            path,
            language: Some("markdown"),
            content_hash: path.as_bytes(),
            size_bytes: 1,
            dirty,
            text: Some(NOTES),
            chunks: vec![
                heading("notes", "Notes", (1, 3)),
                heading("install", "Install", (4, 8)),
            ],
        }
    }

    /// A corpus with a repository README and a fetched generic document
    /// `notes`, both the same Markdown, and RFC 9449 as a spec.
    fn documents() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("docs.db");
        let mut store = Store::open_read_write(&path).unwrap();
        let app = store
            .upsert_source(&source("app", "local", HEAD, true))
            .unwrap();
        store
            .write_document(app, &markdown("README.md", false))
            .unwrap();
        let notes = store
            .upsert_source(&source("notes", "document", NOTES_HASH, true))
            .unwrap();
        store
            .write_document(notes, &markdown("notes", false))
            .unwrap();
        let rfc = store
            .upsert_source(&source("rfc9449", "document", RFC9449, true))
            .unwrap();
        store
            .write_document(
                rfc,
                &spec(
                    "rfc9449",
                    vec![
                        section(
                            "4.3",
                            "checking-dpop-proofs",
                            "Checking DPoP Proofs",
                            "4.3.  Checking",
                        ),
                        section("A", "appendix-A", "Acknowledgements", "Appendix A."),
                        section("Annex-1", "annex-1", "Annex", "Annex 1."),
                    ],
                ),
            )
            .unwrap();
        store.set_indexed_at(30).unwrap();
        drop(store);
        Fixture {
            store: Store::open_read_only(&path).unwrap(),
            _dir: dir,
        }
    }

    #[test]
    fn a_document_citation_reads_lines_of_its_stored_text() {
        let f = documents();
        let r = f.ok("notes@sha256:9a9b00000000#L3-L6");
        assert_eq!(r.citation, "notes@sha256:9a9b00000000#L3-L6");
        assert_eq!(r.kind, "document");
        assert_eq!(r.text, "Intro.\n## Install\n\nRun it.");
        assert_eq!((r.title, r.anchor, r.dirty), (None, None, None));

        let err = f.read("notes@sha256:9a9b00000000#L9-L11").unwrap_err();
        assert!(
            matches!(&err, Error::LinesPastEnd { citation, lines: 10 }
                if citation == "notes@sha256:9a9b00000000#L9-L11"),
            "{err:?}"
        );
        assert!(matches!(
            f.read("notes@sha256:000000000000#L1"),
            Err(Error::UnknownVersion { .. })
        ));
        assert!(matches!(
            f.read("nope@sha256:9a9b00000000#L1"),
            Err(Error::UnknownSource { .. })
        ));
        // A spec has no stored text to cite lines of.
        assert!(matches!(
            f.read("rfc9449@sha256:1a2b3c4d5e6f#L1"),
            Err(Error::BadCitation { .. })
        ));
    }

    #[test]
    fn lines_that_span_a_section_carry_its_title_and_anchor() {
        let f = documents();
        let r = f.ok("notes@sha256:9a9b00000000#L4-L8");
        assert_eq!(r.kind, "section");
        assert_eq!(r.title.as_deref(), Some("Install"));
        assert_eq!(r.anchor.as_deref(), Some("install"));
        let r = f.ok("app@0123456:README.md#L1-L3");
        assert_eq!(r.kind, "section");
        assert_eq!(r.anchor.as_deref(), Some("notes"));
        assert_eq!(r.dirty, Some(false));
        // Lines outside any section, or not a section's whole span, stay
        // lines of a file.
        let r = f.ok("app@0123456:README.md#L9-L10");
        assert_eq!((r.kind.as_str(), r.anchor), ("code", None));
        assert_eq!(f.ok("app@0123456:README.md#L4-L7").kind, "code");
    }

    #[test]
    fn an_anchor_reads_its_sections_lines() {
        let f = documents();
        let r = f.ok("app@0123456:README.md#install");
        assert_eq!(r.citation, format!("app@{HEAD}:README.md#L4-L8"));
        assert_eq!(r.kind, "section");
        assert_eq!(r.title.as_deref(), Some("Install"));
        assert_eq!(r.anchor.as_deref(), Some("install"));
        assert_eq!(r.text, "## Install\n\nRun it.\nThen check.\n");
        assert_eq!(r.dirty, Some(false));

        let r = f.ok("notes@sha256:9a9b00000000#notes");
        assert_eq!(r.citation, "notes@sha256:9a9b00000000#L1-L3");
        assert_eq!(r.kind, "section");
        assert_eq!(r.text, "# Notes\n\nIntro.");
        // The anchor read and the lines read are the same read.
        assert_eq!(r, f.ok("notes@sha256:9a9b00000000#L1-L3"));
    }

    #[test]
    fn a_missing_anchor_names_the_document_and_the_nearest() {
        let f = documents();
        let err = f.read("app@0123456:README.md#instal").unwrap_err();
        assert_eq!(err.kind(), "no_such_anchor");
        assert!(
            matches!(&err, Error::NoSuchAnchor { document, anchor, candidates }
                if document == &format!("app@{HEAD}:README.md")
                    && anchor == "instal"
                    && candidates == &[format!("app@{HEAD}:README.md#install")]),
            "{err:?}"
        );
        let err = f.read("notes@sha256:9a9b00000000#zzz").unwrap_err();
        assert!(
            matches!(&err, Error::NoSuchAnchor { document, candidates, .. }
                if document == "notes@sha256:9a9b00000000" && candidates.is_empty()),
            "{err:?}"
        );
        assert!(matches!(
            f.read("app@0123456:NOPE.md#install"),
            Err(Error::NoSuchFile { .. })
        ));
    }

    #[test]
    fn a_spec_documents_anchor_reads_its_section() {
        let f = documents();
        let r = f.ok("rfc9449@sha256:1a2b3c4d5e6f#checking-dpop-proofs");
        assert_eq!(r.citation, "rfc9449@sha256:1a2b3c4d5e6f#section-4.3");
        assert_eq!(r.kind, "section");
        // An appendix's anchor reads it, cited by its letter, and that
        // citation reads back.
        let r = f.ok("rfc9449@sha256:1a2b3c4d5e6f#appendix-A");
        assert_eq!(r.citation, "rfc9449@sha256:1a2b3c4d5e6f#section-A");
        assert_eq!(f.ok(&r.citation).text, "Appendix A.");
        // A number that is neither a section's nor an appendix's has no
        // citation to come back as.
        let err = f.read("rfc9449@sha256:1a2b3c4d5e6f#annex-1").unwrap_err();
        assert!(
            matches!(&err, Error::UncitableSection { section, .. } if section == "Annex-1"),
            "{err:?}"
        );
        // A generic document's headings have no numbers to cite.
        let err = f.read("notes@sha256:9a9b00000000#section-4").unwrap_err();
        assert!(
            matches!(&err, Error::NoSuchSection { section, candidates, .. }
                if section == "4" && candidates.is_empty()),
            "{err:?}"
        );
        let err = f.read("rfc9449@sha256:1a2b3c4d5e6f#nowhere").unwrap_err();
        assert!(
            matches!(&err, Error::NoSuchSection { section, .. } if section == "#nowhere"),
            "{err:?}"
        );
    }

    #[test]
    fn an_anchor_shows_in_both_forms() {
        let f = documents();
        let mut r = f.ok("notes@sha256:9a9b00000000#install");
        assert_eq!(serde_json::to_value(&r).unwrap()["anchor"], "install");
        r.indexed_at = "2026-10-20T06:00:00Z".into();
        assert_eq!(
            r.to_string(),
            "notes@sha256:9a9b00000000#L4-L8
section · Install · #install · indexed 2026-10-20T06:00:00Z

4: ## Install
5:
6: Run it.
7: Then check.
8:
"
        );
    }

    // The `pub` read API the spec crate builds on.

    #[test]
    fn document_versions_lists_every_version_in_row_order() {
        let f = fixture();
        let versions = f.store.document_versions("rfc9449").unwrap();
        let pins: Vec<String> = versions.iter().map(DocumentVersion::pinned).collect();
        assert_eq!(
            pins,
            ["rfc9449@sha256:1a2b3c4d5e6f", "rfc9449@sha256:aaaaaaaaaaaa"]
        );
        let flags: Vec<bool> = versions.iter().map(DocumentVersion::is_current).collect();
        assert_eq!(flags, [true, false]);
        assert!(versions[0].id() < versions[1].id());
        assert_eq!(versions[0].name(), "rfc9449");
        assert_eq!(versions[0].revision(), RFC9449);
        assert_eq!(versions[0].obsoleted_by(), None);
        assert!(!versions[0].indexed_at().is_empty());
        // A code source is no document.
        assert!(f.store.document_versions("app").unwrap().is_empty());
    }

    #[test]
    fn current_document_and_document_names() {
        let f = fixture();
        let current = f.store.current_document("rfc9449").unwrap().unwrap();
        assert_eq!(current.pinned(), "rfc9449@sha256:1a2b3c4d5e6f");
        assert!(f.store.current_document("app").unwrap().is_none());
        assert_eq!(
            f.store.document_names().unwrap(),
            ["openid-connect-core-1_0", "rfc9449"]
        );
    }

    #[test]
    fn current_documents_with_a_section_and_step() {
        let f = fixture();
        let names = |section: &str, step: Option<u32>| -> Vec<String> {
            f.store
                .current_documents_with_section(&section.parse().unwrap(), step)
                .unwrap()
                .iter()
                .map(DocumentVersion::pinned)
                .collect()
        };
        assert_eq!(
            names("4.3", None),
            [
                format!("openid-connect-core-1_0@sha256:{}", &CORE[..12]),
                "rfc9449@sha256:1a2b3c4d5e6f".to_owned()
            ]
        );
        assert_eq!(names("4.3", Some(12)), ["rfc9449@sha256:1a2b3c4d5e6f"]);
        assert!(names("4.3", Some(99)).is_empty());
        assert!(names("9.9", None).is_empty());
    }

    #[test]
    fn read_section_reads_as_the_canonical_citation_does() {
        let f = fixture();
        let current = f.store.current_document("rfc9449").unwrap().unwrap();
        let target = SpecTarget::Section("4.3".parse().unwrap());
        let read = f
            .store
            .read_section(&current, &target, Some(2), &ReadOptions::default())
            .unwrap();
        let canonical = f.ok("rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2");
        assert_eq!(read.citation, canonical.citation);
        assert_eq!(read.text, canonical.text);
        assert_eq!(read.title, canonical.title);
    }

    #[test]
    fn version_chunks_list_sections_and_steps_in_document_order() {
        let f = fixture();
        let current = f.store.current_document("rfc9449").unwrap().unwrap();
        let sections = f.store.version_chunks(&current, "section").unwrap();
        let numbers: Vec<Option<&str>> = sections.iter().map(|c| c.number.as_deref()).collect();
        assert_eq!(numbers, [Some("4.3"), Some("4.4"), Some("5"), Some("A")]);
        assert_eq!(sections[0].anchor.as_deref(), Some("section-4.3"));
        assert_eq!(sections[0].title.as_deref(), Some("Checking DPoP Proofs"));
        assert_eq!(sections[0].parent_id, None);
        assert_eq!((sections[0].start_line, sections[0].end_line), (1, 1));
        assert!(sections[0].text.starts_with("4.3.  Checking"));
        let steps = f.store.version_chunks(&current, "step").unwrap();
        let numbers: Vec<Option<&str>> = steps.iter().map(|c| c.number.as_deref()).collect();
        assert_eq!(numbers, [Some("1"), Some("2"), Some("12")]);
        assert!(steps.iter().all(|s| s.parent_id == Some(sections[0].id)));
    }

    #[test]
    fn aliases_round_trip_as_plain_pairs() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("a.db")).unwrap();
        store
            .set_aliases([("core", "openid-connect-core-1_0"), ("dpop", "rfc9449")])
            .unwrap();
        let mut pairs = store.aliases().unwrap();
        pairs.sort();
        assert_eq!(
            pairs,
            [
                ("core".to_owned(), "openid-connect-core-1_0".to_owned()),
                ("dpop".to_owned(), "rfc9449".to_owned()),
            ]
        );
    }
}
