//! Checking a citation: whether it resolves, what it points at, and, for
//! a spec citation, the findings that say why not. `cite` resolves through `read` and never
//! forks it. [`CitationChecker`] checks every citation written in a text,
//! each through `cite`.

use std::collections::HashMap;
use std::fmt;

use schemars::JsonSchema;
use serde::Serialize;

use super::Store;
use super::read::write_text;
use super::search::MAX_SNIPPET_LINES;
use crate::{Error, ReadOptions, ReadResult, Result, find_citations};

/// How to check a citation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CiteOptions {
    /// Check against an index older than its maximum age instead of
    /// refusing it.
    pub allow_stale: bool,
}

/// What `cite` found, in the shape the CLI prints as JSON. Fields with no
/// value are left out; `findings` is always there.
#[derive(Debug, Clone, Default, PartialEq, Serialize, JsonSchema)]
pub struct CiteResult {
    /// Whether the citation names exactly one span of the corpus.
    pub resolved: bool,
    /// When resolved, the canonical citation, with its pinned version.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub citation: Option<String>,
    /// When resolved, what `read` says it is: `code`, `document`,
    /// `section` or `step`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// The section's heading; a step has its section's.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// The heading's anchor, without `#`, when the citation is one
    /// heading's whole span in a file or fetched document.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<String>,
    /// How agents may use the source: `adapt`, `approach_only` or `quote`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub license_class: Option<String>,
    /// When the source was last indexed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub indexed_at: Option<String>,
    /// The cited text, at most 40 lines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Whether the text stops before the end of what was cited.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub truncated: Option<bool>,
    /// The section's or step's requirement keywords, such as `MUST`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strength: Option<Vec<String>>,
    /// For a `quote` source: quote the text exactly, with its citation.
    /// For an `approach_only` one: never copy it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub instruction: Option<String>,
    /// When not resolved, the pinned citations it could have meant.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub candidates: Vec<String>,
    /// What replaces the cited version: the document that obsoletes it, or
    /// the current version's pinned citation when it is an older one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub superseded_by: Option<String>,
    /// Why the citation does not resolve. Empty for a clean citation.
    pub findings: Vec<Finding>,
}

/// One thing wrong with a citation that names a document in the corpus.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Finding {
    /// The document version has no such section.
    NoSuchSection {
        /// The pinned document: `rfc9449@sha256:1a2b3c4d5e6f`.
        document: String,
        /// The section as cited: `4.9`, or `#anchor` for a URL's anchor.
        section: String,
        /// The nearest sections that do exist, as pinned citations.
        candidates: Vec<String>,
    },
    /// The section has no such step.
    NoSuchStep {
        /// The section, as a pinned citation.
        section: String,
        /// The step asked for.
        step: u32,
        /// The nearest steps, or the section when it has none.
        candidates: Vec<String>,
    },
    /// A Markdown link whose text cites one section and whose URL's anchor
    /// points at another.
    AnchorLabelMismatch {
        /// The link's text: `OIDC Core §3.1.3.6`.
        label: String,
        /// What the text resolves to, as a pinned citation.
        label_citation: String,
        /// The link's URL, with its anchor.
        url: String,
        /// What the anchor resolves to, as a pinned citation.
        url_citation: String,
    },
    /// A bare `§` that is not in exactly one current document.
    AmbiguousDocument {
        /// The citation as given.
        reference: String,
        /// Each current document's pinned citation of it; empty when none
        /// has it.
        candidates: Vec<String>,
    },
}

impl Finding {
    /// The pinned citations the finding offers instead.
    pub fn candidates(&self) -> Vec<String> {
        match self {
            Finding::NoSuchSection { candidates, .. }
            | Finding::NoSuchStep { candidates, .. }
            | Finding::AmbiguousDocument { candidates, .. } => candidates.clone(),
            Finding::AnchorLabelMismatch {
                label_citation,
                url_citation,
                ..
            } => vec![label_citation.clone(), url_citation.clone()],
        }
    }

    /// The finding `read`'s error stands for, or the error back when it
    /// stays an error.
    pub fn from_error(err: Error) -> Result<Finding> {
        Ok(match err {
            Error::NoSuchSection {
                document,
                section,
                candidates,
            } => Finding::NoSuchSection {
                document,
                section,
                candidates,
            },
            Error::NoSuchStep {
                section,
                step,
                candidates,
            } => Finding::NoSuchStep {
                section,
                step,
                candidates,
            },
            Error::AmbiguousDocument {
                reference,
                candidates,
            } => Finding::AmbiguousDocument {
                reference,
                candidates,
            },
            err => return Err(err),
        })
    }
}

impl fmt::Display for Finding {
    /// One line: the finding's type and what it found.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Finding::NoSuchSection {
                document, section, ..
            } => write!(f, "no_such_section: {document} has no section {section}"),
            Finding::NoSuchStep { section, step, .. } => {
                write!(f, "no_such_step: {section} has no step {step}")
            }
            Finding::AnchorLabelMismatch {
                label,
                label_citation,
                url,
                url_citation,
            } => write!(
                f,
                "anchor_label_mismatch: {label} is {label_citation}, but {url} is {url_citation}"
            ),
            Finding::AmbiguousDocument {
                reference,
                candidates,
            } if candidates.is_empty() => {
                write!(f, "ambiguous_document: no current document has {reference}")
            }
            Finding::AmbiguousDocument {
                reference,
                candidates,
            } => write!(
                f,
                "ambiguous_document: {reference} names no document and is in {} current documents",
                candidates.len()
            ),
        }
    }
}

impl CiteResult {
    /// A resolved result from what `read` returned. Nothing supersedes it
    /// yet: the caller that knows sets `superseded_by`.
    pub fn from_read(read: ReadResult) -> CiteResult {
        CiteResult {
            resolved: true,
            citation: Some(read.citation),
            kind: Some(read.kind),
            title: read.title,
            anchor: read.anchor,
            license_class: read.license_class,
            indexed_at: Some(read.indexed_at),
            text: Some(read.text),
            truncated: Some(read.truncated),
            strength: read.strength,
            instruction: read.instruction,
            ..CiteResult::default()
        }
    }
}

impl fmt::Display for CiteResult {
    /// The human form. Resolved: the citation, a line saying what it is,
    /// what supersedes it, any instruction, a blank line and the text. Not resolved:
    /// `unresolved`, the findings and the candidates.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let Some(citation) = &self.citation else {
            writeln!(f, "unresolved")?;
            for finding in &self.findings {
                writeln!(f, "{finding}")?;
            }
            if !self.candidates.is_empty() {
                writeln!(f, "candidates:")?;
                for candidate in &self.candidates {
                    writeln!(f, "  {candidate}")?;
                }
            }
            return Ok(());
        };
        writeln!(f, "{citation}")?;
        write!(f, "{}", self.kind.as_deref().unwrap_or_default())?;
        if let Some(title) = &self.title {
            write!(f, " · {title}")?;
        }
        if let Some(anchor) = &self.anchor {
            write!(f, " · #{anchor}")?;
        }
        if let Some(strength) = self.strength.as_ref().filter(|s| !s.is_empty()) {
            write!(f, " · {}", strength.join(", "))?;
        }
        if let Some(at) = &self.indexed_at {
            super::read::write_class(f, self.license_class.as_deref())?;
            write!(f, " · indexed {at}")?;
        }
        writeln!(f)?;
        if let Some(by) = &self.superseded_by {
            writeln!(f, "superseded by {by}")?;
        }
        if let Some(instruction) = &self.instruction {
            writeln!(f, "instruction: {instruction}")?;
        }
        writeln!(f)?;
        write_text(f, self.text.as_deref().unwrap_or_default())?;
        if self.truncated == Some(true) {
            writeln!(f, "… (truncated)")?;
        }
        Ok(())
    }
}

impl Store {
    /// Checks the citation `citation`.
    ///
    /// It takes what `read` takes. For a spec, a missing section or step is
    /// a finding, with `resolved: false`. Anything else `read` refuses
    /// stays an error, a missing anchor in a file or fetched document among
    /// them. The spec forms people write, Markdown links to spec sections
    /// and `superseded_by` are `codecite-spec`'s `cite`.
    pub fn cite(&self, citation: &str, options: &CiteOptions) -> Result<CiteResult> {
        let read_options = ReadOptions {
            max_lines: snippet_lines(),
            allow_stale: options.allow_stale,
        };
        match self.read(citation, &read_options) {
            Ok(read) => Ok(CiteResult::from_read(read)),
            Err(err) => unresolved(Finding::from_error(err)?),
        }
    }
}

/// How to check the citations written in a text.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CheckOptions {
    /// Check against an index older than its maximum age instead of
    /// refusing it.
    pub allow_stale: bool,
    /// Count a citation of a superseded version as holding up.
    pub allow_superseded: bool,
}

/// Why a written citation does not hold up.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
#[serde(tag = "problem", rename_all = "snake_case")]
pub enum Problem {
    /// `cite` found it names nothing in the corpus: a missing section or
    /// step, a link whose text and anchor disagree, or a bare `§` in no
    /// single document.
    Unresolved {
        /// What `cite` found.
        findings: Vec<Finding>,
        /// The pinned citations it could have meant.
        candidates: Vec<String>,
    },
    /// `read` refused it: an unknown source, version, file or anchor,
    /// lines past the end, or a malformed citation.
    Refused {
        /// The error's kind, as the MCP tools name it: `no_such_file`.
        kind: String,
        /// The error's message.
        message: String,
        /// What the error offers instead.
        candidates: Vec<String>,
    },
    /// It resolves, to a version that something newer supersedes.
    Superseded {
        /// What it resolves to, pinned.
        resolved: String,
        /// What supersedes it.
        superseded_by: String,
    },
}

impl fmt::Display for Problem {
    /// One line: why the citation does not hold up.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Problem::Unresolved { findings, .. } => {
                let lines: Vec<String> = findings.iter().map(ToString::to_string).collect();
                write!(f, "{}", lines.join("; "))
            }
            Problem::Refused { kind, message, .. } => write!(f, "{kind}: {message}"),
            Problem::Superseded { superseded_by, .. } => {
                write!(f, "superseded by {superseded_by}")
            }
        }
    }
}

impl Problem {
    /// The pinned citations or names it offers instead: a superseded
    /// citation's successor.
    pub fn candidates(&self) -> &[String] {
        match self {
            Problem::Unresolved { candidates, .. } | Problem::Refused { candidates, .. } => {
                candidates
            }
            Problem::Superseded { superseded_by, .. } => std::slice::from_ref(superseded_by),
        }
    }
}

/// A citation written in a text that does not hold up, and where.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct CitationProblem {
    /// The line it is written on, from 1.
    pub line: usize,
    /// The character it starts at on that line, from 1.
    pub column: usize,
    /// The citation as written.
    pub citation: String,
    /// Why it does not hold up.
    #[serde(flatten)]
    pub problem: Problem,
}

/// What checking one text found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TextCheck {
    /// How many citations it holds; text that only looked like one is not
    /// counted.
    pub citations: usize,
    /// The ones that do not hold up, in order.
    pub problems: Vec<CitationProblem>,
}

/// How a [`CitationChecker`] checks one citation: [`Store::cite`], or
/// `codecite-spec`'s `cite`, which also takes the spec forms people write.
pub type CiteFn = fn(&Store, &str, &CiteOptions) -> Result<CiteResult>;

/// Checks the citations written in texts against one corpus, each through
/// its [`CiteFn`]. A citation written more than once is checked once.
pub struct CitationChecker<'s> {
    store: &'s Store,
    cite: CiteFn,
    allow_superseded: bool,
    /// Each citation checked so far: `None` when it is no citation, else
    /// its problem, if any.
    seen: HashMap<String, Option<Option<Problem>>>,
}

impl Store {
    /// A checker for the citations written in texts, checking each with
    /// `cite`. A stale index is refused here, once, unless
    /// `options.allow_stale` is set.
    pub fn citation_checker(
        &self,
        options: &CheckOptions,
        cite: CiteFn,
    ) -> Result<CitationChecker<'_>> {
        self.check_fresh(options.allow_stale)?;
        Ok(CitationChecker {
            store: self,
            cite,
            allow_superseded: options.allow_superseded,
            seen: HashMap::new(),
        })
    }
}

impl CitationChecker<'_> {
    /// Checks every citation [`find_citations`] finds in `text`. A
    /// citation that does not resolve, that `read` refuses, or that names a
    /// superseded version (unless allowed) is a problem; text that `cite`
    /// says is no citation at all is skipped. An error that is not about
    /// the citation, such as a database error, stops the check.
    pub fn check(&mut self, text: &str) -> Result<TextCheck> {
        let mut checked = TextCheck::default();
        for written in find_citations(text) {
            let problem = match self.seen.get(written.text) {
                Some(known) => known.clone(),
                None => {
                    let found = self.problem(written.text)?;
                    self.seen.insert(written.text.to_owned(), found.clone());
                    found
                }
            };
            let Some(problem) = problem else {
                continue;
            };
            checked.citations += 1;
            if let Some(problem) = problem {
                checked.problems.push(CitationProblem {
                    line: written.line,
                    column: written.column,
                    citation: written.text.to_owned(),
                    problem,
                });
            }
        }
        Ok(checked)
    }

    /// `None` when `citation` is no citation; else its problem, if any.
    fn problem(&self, citation: &str) -> Result<Option<Option<Problem>>> {
        // The checker refused a stale index when it was made.
        let options = CiteOptions { allow_stale: true };
        let result = match (self.cite)(self.store, citation, &options) {
            Ok(result) => result,
            Err(Error::NotACitation { .. }) => return Ok(None),
            Err(
                err @ (Error::NotASpecCitation { .. }
                | Error::BadCitation { .. }
                | Error::UnknownSource { .. }
                | Error::UnknownVersion { .. }
                | Error::AmbiguousDocument { .. }
                | Error::NoSuchSection { .. }
                | Error::NoSuchAnchor { .. }
                | Error::UncitableSection { .. }
                | Error::NoSuchStep { .. }
                | Error::NoSuchFile { .. }
                | Error::LinesPastEnd { .. }),
            ) => {
                return Ok(Some(Some(Problem::Refused {
                    kind: err.kind().to_owned(),
                    message: err.to_string(),
                    candidates: err.candidates().to_vec(),
                })));
            }
            Err(err) => return Err(err),
        };
        if !result.resolved {
            return Ok(Some(Some(Problem::Unresolved {
                findings: result.findings,
                candidates: result.candidates,
            })));
        }
        Ok(Some(match (result.citation, result.superseded_by) {
            (Some(resolved), Some(superseded_by)) if !self.allow_superseded => {
                Some(Problem::Superseded {
                    resolved,
                    superseded_by,
                })
            }
            _ => None,
        }))
    }
}

/// A result with one finding, not resolved.
fn unresolved(finding: Finding) -> Result<CiteResult> {
    Ok(CiteResult {
        candidates: finding.candidates(),
        findings: vec![finding],
        ..CiteResult::default()
    })
}

/// The most lines of text a result holds: a search snippet's.
fn snippet_lines() -> u32 {
    u32::try_from(MAX_SNIPPET_LINES).unwrap_or(u32::MAX)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ChunkRecord, DocumentRecord, SourceRecord};

    const RFC9449: &str = "1a2b3c4d5e6f00000000000000000000000000000000000000000000000000ff";
    const PINNED: &str = "rfc9449@sha256:1a2b3c4d5e6f";

    /// RFC 9449 with a §4.3 and no step.
    fn fixture() -> (Store, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.db");
        let mut store = Store::open_read_write(&path).unwrap();
        let rfc = store
            .upsert_source(&SourceRecord {
                name: "rfc9449",
                kind: "document",
                url: "https://example.com",
                revision: RFC9449,
                license_spdx: None,
                license_class: Some("quote"),
                is_current: true,
                obsoleted_by: None,
                updated_by: None,
                role_globs: None,
            })
            .unwrap();
        let section = ChunkRecord {
            kind: "section",
            start_line: 1,
            end_line: 1,
            text: "4.3.  Checking DPoP Proofs",
            number: Some("4.3"),
            anchor: Some("section-4.3"),
            title: Some("Checking DPoP Proofs"),
            parent: None,
            strength: &[],
            symbol: None,
        };
        let doc = DocumentRecord {
            path: "rfc9449",
            language: None,
            content_hash: b"rfc9449",
            size_bytes: 1,
            dirty: false,
            text: None,
            chunks: vec![section],
        };
        store.write_document(rfc, &doc).unwrap();
        store.set_indexed_at(30).unwrap();
        drop(store);
        (Store::open_read_only(&path).unwrap(), dir)
    }

    #[test]
    fn core_cites_canonical_citations_and_leaves_the_written_forms() {
        let (store, _dir) = fixture();
        let options = CiteOptions::default();
        let r = store
            .cite(&format!("{PINNED}#section-4.3"), &options)
            .unwrap();
        assert!(r.resolved, "{r:?}");
        assert_eq!(r.superseded_by, None);
        let r = store
            .cite(&format!("{PINNED}#section-4.3/step-2"), &options)
            .unwrap();
        assert!(!r.resolved, "{r:?}");
        // The spec forms people write are codecite-spec's.
        for written in [
            "RFC 9449 §4.3",
            "[§4.3](https://www.rfc-editor.org/rfc/rfc9449.html#section-4.3)",
        ] {
            assert!(
                matches!(
                    store.cite(written, &options),
                    Err(Error::NotACitation { .. })
                ),
                "{written}"
            );
        }
    }

    #[test]
    fn the_checker_checks_with_the_cite_it_is_given() {
        let (store, _dir) = fixture();
        let text = format!("See {PINNED}#section-4.3 and RFC 9449 §4.3.");
        let mut checker = store
            .citation_checker(&CheckOptions::default(), Store::cite)
            .unwrap();
        let checked = checker.check(&text).unwrap();
        assert_eq!(checked.citations, 1, "{checked:?}");
        assert!(checked.problems.is_empty(), "{checked:?}");
    }
}
