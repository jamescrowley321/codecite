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
    DocumentCitation, Error, Pin, Result, SectionNumber, SpecAliases, SpecCitation, SpecReference,
    SpecTarget,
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

/// What a `quote` read tells the agent to do with its text.
pub const QUOTE_INSTRUCTION: &str =
    "Quote this text exactly, with its citation; never paraphrase it.";

/// What a result from an `approach_only` source tells the agent: its
/// license keeps the code from being copied.
pub const APPROACH_ONLY_INSTRUCTION: &str = "Describe the approach in your own words; never copy this text or code. Its license class is approach_only.";

/// What a `quote` read tells the agent when its text stops before the end
/// of what was cited, so a partial quote is never passed off as the whole.
pub const QUOTE_TRUNCATED_INSTRUCTION: &str = "Quote this text exactly, with its citation; never paraphrase it. It stops before the end of what the citation names, so say the quote is partial.";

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
    /// How agents may use the source: `adapt`, `approach_only` or `quote`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license_class: Option<String>,
    /// When the source was last indexed.
    pub indexed_at: String,
    /// For code, whether the file differed from the cited commit when it
    /// was indexed. Spec results have none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dirty: Option<bool>,
    /// The exact text, at most the requested number of lines and at most
    /// `MAX_READ_BYTES` (64 KiB): a prefix of the cited lines joined with
    /// `\n`, cut at a character boundary, with no marker in it.
    pub text: String,
    /// Whether the text stops before the end of what was cited, at the
    /// line limit or the byte budget. The citation still names it all.
    pub truncated: bool,
    /// What the license asks of the agent, when it asks more than
    /// `license_class` says: a `quote` source's text is to be quoted
    /// exactly, with its citation, and never paraphrased, and said to be
    /// partial when `truncated` is set; an `approach_only` source's is
    /// never to be copied.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    /// For the current version of a document that has older pinned
    /// versions, their pinned citations: `diff` shows how they differ.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub older_versions: Option<Vec<String>>,
}

impl fmt::Display for ReadResult {
    /// The human form: the citation, a line saying what it is, any
    /// instruction, a blank line, and the text.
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
        write_class(f, self.license_class.as_deref())?;
        write!(f, " · indexed {}", self.indexed_at)?;
        if self.dirty == Some(true) {
            write!(f, " · dirty")?;
        }
        writeln!(f)?;
        if let Some(instruction) = &self.instruction {
            writeln!(f, "instruction: {instruction}")?;
        }
        writeln!(f)?;
        write_text(f, &self.text)?;
        if self.truncated {
            writeln!(f, "… (truncated)")?;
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
    license_class: Option<String>,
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

    /// The source's license class, such as `quote`, when it has one.
    pub fn license_class(&self) -> Option<&str> {
        self.license_class.as_deref()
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
const SOURCE_COLUMNS: &str =
    "id, name, revision, license_class, indexed_at, is_current, obsoleted_by";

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
    /// `citation` is a canonical code, document or spec citation, a heading
    /// named by its anchor (`app@<sha>:README.md#install`,
    /// `notes@sha256:<12 hex>#install`), or a spec citation as people write
    /// it (`RFC 9449 §4.3`, `OIDC Core §3.1.3.7 step 13`, a
    /// spec URL), with the corpus's document aliases. A spec citation that
    /// names no version reads the current one, and one that names no
    /// document reads the one current document that has its section and
    /// step. The result's citation always names the pinned version.
    ///
    /// Anything that does not resolve to exactly one span is a typed error,
    /// most of them with candidates: never a guess, and never an empty
    /// success. An index older than its maximum age is
    /// [`Error::StaleIndex`] unless `options.allow_stale` is set.
    pub fn read(&self, citation: &str, options: &ReadOptions) -> Result<ReadResult> {
        self.check_fresh(options.allow_stale)?;
        let text = citation.trim();
        let bad = |source| Error::BadCitation {
            text: text.into(),
            source,
        };
        // A canonical citation is tried first: a code path may hold `§` or
        // the word "section", which the written forms would claim.
        let canonical = match text.parse() {
            Ok(Citation::Code(c)) => return self.read_code(&c, options),
            Ok(Citation::Spec(c)) => return self.read_spec(&c, options),
            Ok(Citation::Document(c)) => return self.read_document(text, &c, options),
            Err(e) => e,
        };
        if let Ok(anchor) = text.parse::<AnchorCitation>() {
            return self.read_anchor(&anchor, options);
        }
        match SpecReference::parse(text, &self.spec_aliases()?) {
            Ok(Some(reference)) => self.read_reference(text, &reference, options),
            Ok(None) => match canonical {
                CitationError::MissingAt => Err(Error::NotACitation { text: text.into() }),
                e => Err(bad(e)),
            },
            Err(CitationError::UnknownDocument { found }) => Err(Error::UnknownSource {
                name: found,
                known: self.source_names(true)?,
            }),
            Err(e) => Err(bad(e)),
        }
    }

    /// The document aliases the last index run stored, as
    /// `(alias, document name)` pairs.
    pub fn aliases(&self) -> Result<Vec<(String, String)>> {
        let mut stmt = self.conn.prepare_cached("SELECT alias, name FROM alias")?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The stored aliases, to resolve the spec citations people write.
    pub(super) fn spec_aliases(&self) -> Result<SpecAliases> {
        let pairs = self.aliases()?;
        Ok(pairs
            .iter()
            .map(|(alias, name)| (alias.as_str(), name.as_str()))
            .collect())
    }

    /// Reads lines of a code file.
    fn read_code(&self, c: &CodeCitation, options: &ReadOptions) -> Result<ReadResult> {
        let (source, file) = self.repository_file(c.repo(), c.commit(), c.path())?;
        let lines = c.lines();
        self.read_lines(&source, &file, lines.start(), lines.end(), options)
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
            (Pin::Commit(commit), Some(path)) => self.repository_file(a.source(), commit, path)?,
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
        let (text, truncated) = cap(cited, options.max_lines);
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
            license_class: source.license_class.clone(),
            indexed_at: source.indexed_at.clone(),
            dirty: document.dirty,
            text,
            truncated,
            instruction: instruction(source.license_class.as_deref(), truncated),
            older_versions,
        })
    }

    /// The source `repo` at `commit`, which a citation may abbreviate as
    /// git does, and its file at `path`.
    fn repository_file(
        &self,
        repo: &str,
        commit: &CommitSha,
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
        let Some(source) = versions
            .into_iter()
            .find(|s| s.revision.starts_with(commit.as_str()))
        else {
            return Err(Error::UnknownVersion {
                name: repo.into(),
                version: commit.to_string(),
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
                repo: format!("{}@{commit}", source.name),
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

    /// Reads a spec citation as people write it.
    pub(super) fn read_reference(
        &self,
        text: &str,
        r: &SpecReference,
        options: &ReadOptions,
    ) -> Result<ReadResult> {
        let Some(doc) = r.doc() else {
            // Only the written forms with `§` or `Section` omit the
            // document, and they always name a section.
            let SpecTarget::Section(section) = r.target() else {
                return Err(Error::NotACitation { text: text.into() });
            };
            let source = self.only_document_with(text, section, r.step())?;
            return self.read_target(&source, r.target(), r.step(), options);
        };
        let versions = self.sources(doc, true)?;
        if versions.is_empty() {
            return Err(Error::UnknownSource {
                name: doc.into(),
                known: self.source_names(true)?,
            });
        }
        let current: Option<DocumentVersion> = self.current_document(doc)?;
        let Some(source) = current else {
            return Err(Error::UnknownVersion {
                name: doc.into(),
                version: "the current version".into(),
                known: versions.iter().map(DocumentVersion::pinned).collect(),
            });
        };
        self.read_target(&source, r.target(), r.step(), options)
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
        // An anchor can find a section, like an appendix, whose number no
        // canonical citation can hold.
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
        let (text, truncated) = cap(&lines, options.max_lines);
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
            license_class: source.license_class.clone(),
            indexed_at: source.indexed_at.clone(),
            dirty: None,
            text,
            truncated,
            instruction: instruction(source.license_class.as_deref(), truncated),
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

    /// The one current document that has `section`, and `step` in it when
    /// one is given.
    ///
    /// Several such documents are [`Error::AmbiguousDocument`] with each
    /// one's citation, and so is none. When none has the step but exactly
    /// one has the section, the error is [`Error::NoSuchStep`] in it.
    fn only_document_with(
        &self,
        text: &str,
        section: &SectionNumber,
        step: Option<u32>,
    ) -> Result<DocumentVersion> {
        let number = section.to_string();
        let cited = |s: &DocumentVersion| match step {
            Some(k) => format!("{}#section-{number}/step-{k}", s.pinned()),
            None => format!("{}#section-{number}", s.pinned()),
        };
        let mut with_step = self.current_documents_with_section(section, step)?;
        if with_step.len() > 1 {
            return Err(Error::AmbiguousDocument {
                reference: text.into(),
                candidates: with_step.iter().map(cited).collect(),
            });
        }
        if let Some(only) = with_step.pop() {
            return Ok(only);
        }
        let mut with_section = match step {
            Some(_) => self.current_documents_with_section(section, None)?,
            None => Vec::new(),
        };
        // With one, `read_target` reports the missing step, with the
        // nearest ones.
        if with_section.len() == 1
            && let Some(only) = with_section.pop()
        {
            return Ok(only);
        }
        Err(Error::AmbiguousDocument {
            reference: text.into(),
            candidates: with_section
                .iter()
                .map(|s| format!("{}#section-{number}", s.pinned()))
                .collect(),
        })
    }

    /// The current document versions that have section `section`, and
    /// step `step` in it when one is given, by document name.
    pub fn current_documents_with_section(
        &self,
        section: &SectionNumber,
        step: Option<u32>,
    ) -> Result<Vec<DocumentVersion>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT s.id, s.name, s.revision, s.license_class, s.indexed_at, s.is_current,
               s.obsoleted_by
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
    /// first number that differs.
    pub(super) fn nearest_sections(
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
        let want = wanted.parts();
        let mut scored = Vec::new();
        for number in numbers {
            let number = number?;
            let Ok(parsed) = number.parse::<SectionNumber>() else {
                continue;
            };
            let have = parsed.parts();
            let shared = want.iter().zip(have).take_while(|(a, b)| a == b).count();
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
        license_class: row.get(3)?,
        indexed_at: row.get(4)?,
        is_current: row.get(5)?,
        obsoleted_by: row.get(6)?,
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
/// pass for the `instruction:` line codecite writes from the license class.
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

/// What starts the line a human form gives a result's instruction on.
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

/// Writes ` · <class>` for a source that has a license class, and
/// nothing for one that has none.
pub(super) fn write_class(f: &mut fmt::Formatter<'_>, license_class: Option<&str>) -> fmt::Result {
    match license_class {
        Some(class) => write!(f, " · {class}"),
        None => Ok(()),
    }
}

/// The instruction a result from a source of `license_class` carries, when
/// its text is `truncated` or whole: quote a `quote` source exactly, and
/// never copy from an `approach_only` one. An `adapt` source, or one with
/// no class, has none.
pub fn instruction(license_class: Option<&str>, truncated: bool) -> Option<String> {
    match license_class {
        Some("quote") if truncated => Some(QUOTE_TRUNCATED_INSTRUCTION.into()),
        Some("quote") => Some(QUOTE_INSTRUCTION.into()),
        _ => copy_instruction(license_class),
    }
}

/// The instruction a code snippet from a source of `license_class`
/// carries: only an `approach_only` source's, never to copy it. Search,
/// grep and definition results carry this one; a `quote` source's text is
/// quoted from `read`.
pub(super) fn copy_instruction(license_class: Option<&str>) -> Option<String> {
    (license_class == Some("approach_only")).then(|| APPROACH_ONLY_INSTRUCTION.into())
}

/// The first `max_lines` of `lines` joined, cut to [`MAX_READ_BYTES`], and
/// whether anything was left out.
fn cap(lines: &[&str], max_lines: u32) -> (String, bool) {
    let max = usize::try_from(max_lines.max(1)).unwrap_or(usize::MAX);
    let kept = &lines[..lines.len().min(max)];
    let text = kept.join("\n");
    let (cut, over) = byte_prefix(&text, MAX_READ_BYTES);
    (cut.to_owned(), over || kept.len() < lines.len())
}

/// The longest prefix of `text` that fits in `max` bytes and ends on a
/// character boundary, and whether it is shorter than `text`.
pub(super) fn byte_prefix(text: &str, max: usize) -> (&str, bool) {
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
            license_spdx: None,
            license_class: Some(if kind == "document" { "quote" } else { "adapt" }),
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
        let aliases: SpecAliases = [
            ("OIDC Core", "openid-connect-core-1_0"),
            ("Core", "openid-connect-core-1_0"),
        ]
        .into_iter()
        .collect();
        store.set_aliases(aliases.iter()).unwrap();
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
        assert_eq!(r.license_class.as_deref(), Some("adapt"));
        assert_eq!(r.instruction, None);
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
    fn max_lines_caps_the_text() {
        let f = fixture();
        let options = ReadOptions {
            max_lines: 2,
            ..ReadOptions::default()
        };
        let r = f
            .store
            .read("app@0123456:src/lib.rs#L1-L5", &options)
            .unwrap();
        assert_eq!(r.text, "pub fn validate() {\n    check();");
        assert!(r.truncated);
        assert_eq!(r.citation, format!("app@{HEAD}:src/lib.rs#L1-L5"));
        let r = f
            .store
            .read(
                "RFC 9449 §4.3",
                &ReadOptions {
                    max_lines: 1,
                    ..options
                },
            )
            .unwrap();
        assert_eq!(r.text, "4.3.  Checking DPoP Proofs");
        assert!(r.truncated);
        // A cut `quote` text says it is partial.
        assert_eq!(r.instruction.as_deref(), Some(QUOTE_TRUNCATED_INSTRUCTION));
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
        // The citation still names the whole line, and reads the same back.
        assert_eq!(r.citation, format!("app@{HEAD}:dist/min.js#L1"));
        assert_eq!(store.read(&r.citation, &options).unwrap(), r);
        // A line within the budget is whole.
        let r = store.read("app@0123456:dist/min.js#L2", &options).unwrap();
        assert_eq!((r.text.as_str(), r.truncated), ("next", false));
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
        assert_eq!((r.license_class.as_deref(), r.dirty), (Some("quote"), None));
        // A quote source's text comes with the instruction to quote it.
        assert_eq!(r.instruction.as_deref(), Some(QUOTE_INSTRUCTION));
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
    fn written_forms_read_the_current_version_and_name_it() {
        let f = fixture();
        let core = "openid-connect-core-1_0@sha256:c0de00000000#section-3.1.3.7";
        for (written, citation) in [
            (
                "RFC 9449 §4.3",
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3".to_owned(),
            ),
            (
                "RFC9449 Section 4.3",
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3".to_owned(),
            ),
            (
                "RFC 9449 §4.3 step 2",
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2".to_owned(),
            ),
            ("OIDC Core §3.1.3.7 step 13", format!("{core}/step-13")),
            ("Core 3.1.3.7(13)", format!("{core}/step-13")),
            (
                "https://www.rfc-editor.org/rfc/rfc9449.html#section-4.3",
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3".to_owned(),
            ),
            (
                "https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation",
                core.to_owned(),
            ),
            ("§3.1.3.7 step 13", format!("{core}/step-13")),
        ] {
            assert_eq!(f.ok(written).citation, citation, "{written}");
        }
        assert_eq!(
            f.ok("Core 3.1.3.7(13)").text,
            "13. If the auth_time Claim was requested, ..."
        );
    }

    #[test]
    fn a_bare_section_in_two_documents_is_ambiguous() {
        let f = fixture();
        let err = f.read("§4.3").unwrap_err();
        assert!(
            matches!(&err, Error::AmbiguousDocument { reference, candidates }
            if reference == "§4.3" && candidates == &[
                "openid-connect-core-1_0@sha256:c0de00000000#section-4.3",
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3",
            ]),
            "{err:?}"
        );
        // Only RFC 9449's §4.3 has a step 2, so it is the one document.
        assert_eq!(
            f.ok("§4.3 step 2").citation,
            "rfc9449@sha256:1a2b3c4d5e6f#section-4.3/step-2"
        );
        let err = f.read("§4.3 step 7").unwrap_err();
        assert!(
            matches!(&err, Error::AmbiguousDocument { candidates, .. } if candidates.len() == 2),
            "{err:?}"
        );
        let err = f.read("§9.9").unwrap_err();
        assert!(
            matches!(&err, Error::AmbiguousDocument { candidates, .. } if candidates.is_empty()),
            "{err:?}"
        );
    }

    #[test]
    fn a_missing_step_or_section_names_the_nearest() {
        let f = fixture();
        let err = f.read("RFC 9449 §4.3 step 14").unwrap_err();
        let pinned = "rfc9449@sha256:1a2b3c4d5e6f#section-4.3";
        assert!(
            matches!(&err, Error::NoSuchStep { section, step: 14, candidates }
                if section == pinned
                && candidates == &[format!("{pinned}/step-12"), format!("{pinned}/step-2"), format!("{pinned}/step-1")]),
            "{err:?}"
        );
        // The only document with §3.1.3.7 reports its missing step.
        let err = f.read("§3.1.3.7 step 14").unwrap_err();
        assert!(
            matches!(&err, Error::NoSuchStep { candidates, .. } if candidates[0].ends_with("/step-13")),
            "{err:?}"
        );
        let err = f.read("RFC 9449 §4.9").unwrap_err();
        assert!(
            matches!(&err, Error::NoSuchSection { document, section, candidates }
            if document == "rfc9449@sha256:1a2b3c4d5e6f" && section == "4.9"
            && candidates == &[
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.4",
                "rfc9449@sha256:1a2b3c4d5e6f#section-4.3",
                "rfc9449@sha256:1a2b3c4d5e6f#section-5",
            ]),
            "{err:?}"
        );
        let err = f
            .read("https://openid.net/specs/openid-connect-core-1_0.html#NoSuchAnchor")
            .unwrap_err();
        assert!(
            matches!(&err, Error::NoSuchSection { section, .. } if section == "#NoSuchAnchor"),
            "{err:?}"
        );
    }

    #[test]
    fn text_that_is_no_citation_or_a_bad_one_is_an_error() {
        let f = fixture();
        assert!(matches!(
            f.read("hello world"),
            Err(Error::NotACitation { .. })
        ));
        assert!(matches!(
            f.read("RFC 9449 §04.3"),
            Err(Error::BadCitation {
                source: CitationError::BadSection { .. },
                ..
            })
        ));
        assert!(matches!(
            f.read("rfc9449@sha256:1a2b#section-4.3"),
            Err(Error::BadCitation {
                source: CitationError::BadHash { .. },
                ..
            })
        ));
        let err = f.read("Foo §3.1").unwrap_err();
        assert!(
            matches!(&err, Error::UnknownSource { name, known }
                if name == "Foo" && known == &["openid-connect-core-1_0", "rfc9449"]),
            "{err:?}"
        );
        assert!(matches!(
            f.read("RFC 9999 §1"),
            Err(Error::UnknownSource { .. })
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
        assert!(matches!(
            f.read("RFC 9449 §4.3"),
            Err(Error::StaleIndex { .. })
        ));
        let options = ReadOptions {
            allow_stale: true,
            ..ReadOptions::default()
        };
        assert!(f.store.read("RFC 9449 §4.3", &options).is_ok());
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
    fn json_and_human_forms() {
        let f = fixture();
        let spec = serde_json::to_value(f.ok("Core 3.1.3.7(13)")).unwrap();
        let keys: Vec<&String> = spec.as_object().unwrap().keys().collect();
        assert_eq!(
            keys,
            [
                "citation",
                "indexed_at",
                "instruction",
                "kind",
                "license_class",
                "strength",
                "text",
                "title",
                "truncated"
            ]
        );
        let code = serde_json::to_value(f.ok("app@0123456:src/lib.rs#L1")).unwrap();
        assert_eq!(code["dirty"], true);
        assert!(code.get("strength").is_none());
        assert!(code.get("instruction").is_none());

        let mut r = f.ok("Core 3.1.3.7(13)");
        r.indexed_at = "2026-10-20T06:00:00Z".into();
        assert_eq!(
            r.to_string(),
            "openid-connect-core-1_0@sha256:c0de00000000#section-3.1.3.7/step-13
step · ID Token Validation · MUST · quote · indexed 2026-10-20T06:00:00Z
instruction: Quote this text exactly, with its citation; never paraphrase it.

13. If the auth_time Claim was requested, ...
"
        );
        let mut r = f
            .store
            .read(
                "app@0123456:src/lib.rs#L1-L2",
                &ReadOptions {
                    max_lines: 1,
                    allow_stale: false,
                },
            )
            .unwrap();
        r.indexed_at = "2026-10-20T06:00:00Z".into();
        assert_eq!(
            r.to_string(),
            format!(
                "app@{HEAD}:src/lib.rs#L1-L2
code · adapt · indexed 2026-10-20T06:00:00Z · dirty

pub fn validate() {{
… (truncated)
"
            )
        );
        // A source with no class prints none before its indexed time.
        r.license_class = None;
        assert_eq!(
            r.to_string(),
            format!(
                "app@{HEAD}:src/lib.rs#L1-L2
code · indexed 2026-10-20T06:00:00Z · dirty

pub fn validate() {{
… (truncated)
"
            )
        );
    }

    #[test]
    fn a_canonical_code_citation_wins_over_written_forms() {
        // `§` and the word "section" in a path are not a written spec form.
        let r = fixture().ok("app@0123456:docs/§4 section.md#L1");
        assert_eq!(r.citation, format!("app@{HEAD}:docs/§4 section.md#L1"));
        assert_eq!(r.text, "# Four");
    }

    #[test]
    fn a_section_without_a_canonical_citation_is_an_error() {
        // Appendix numbers like `A` have no canonical citation form, so
        // read never returns one it could not read back.
        let err = fixture()
            .read("https://www.rfc-editor.org/rfc/rfc9449#appendix-A")
            .unwrap_err();
        assert!(
            matches!(&err, Error::UncitableSection { document, section }
                if document == "rfc9449@sha256:1a2b3c4d5e6f" && section == "A"),
            "{err:?}"
        );
    }

    #[test]
    fn file_lines_count_as_the_chunker_does() {
        assert_eq!(file_lines("\n"), [""]);
        assert_eq!(file_lines("a\r\nb\n"), ["a", "b"]);
        assert_eq!(file_lines("a\n\n"), ["a", ""]);
        assert_eq!(file_lines("a"), ["a"]);
        assert!(file_lines("").is_empty());
    }

    #[test]
    fn a_current_spec_version_names_its_older_ones() {
        let f = fixture();
        let current = f.ok("RFC 9449 §4.3");
        assert_eq!(
            current.older_versions.as_deref(),
            Some(&["rfc9449@sha256:aaaaaaaaaaaa".to_owned()][..])
        );
        // The older version itself, a document with one version, and code
        // name none.
        assert_eq!(
            f.ok("rfc9449@sha256:aaaaaaaaaaaa#section-4.3")
                .older_versions,
            None
        );
        assert_eq!(f.ok("OIDC Core §3.1.3.7").older_versions, None);
        assert_eq!(
            f.ok(&format!("app@{HEAD}:src/lib.rs#L1")).older_versions,
            None
        );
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
        assert_eq!(r.license_class.as_deref(), Some("quote"));
        assert!(r.instruction.is_some());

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
        let err = f
            .read("rfc9449@sha256:1a2b3c4d5e6f#appendix-A")
            .unwrap_err();
        assert!(matches!(err, Error::UncitableSection { .. }), "{err:?}");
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
section · Install · #install · quote · indexed 2026-10-20T06:00:00Z
instruction: Quote this text exactly, with its citation; never paraphrase it.

## Install

Run it.
Then check.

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
        assert_eq!(versions[0].license_class(), Some("quote"));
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
