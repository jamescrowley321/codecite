//! Canonical citations: the exact strings codecite hands to agents to name a
//! span of code, lines of a fetched document, or a spec section.
//!
//! Parsing is strict. Every string the parser accepts formats back to exactly
//! the same string, so each span has one spelling. The `anchor` submodule
//! parses references to a heading by its anchor, which is not canonical.
//! The spec citation forms people write live in `codecite-spec`.

use std::fmt;
use std::str::FromStr;

mod anchor;
pub use anchor::{AnchorCitation, Pin};

mod code;
pub use code::{CodeCitation, CommitSha, LineRange};

mod document;
pub use document::DocumentCitation;

mod spec;
pub use spec::{ContentHash, SectionNumber, SpecCitation, SpecTarget, is_doc_name};

mod find;
pub use find::{WrittenCitation, find_citations};

/// A canonical citation of any form.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Citation {
    /// A span of code: `<repo>@<sha>:<path>#L<a>-L<b>`.
    Code(CodeCitation),
    /// A spec section or step: `<doc>@sha256:<hash>#section-<n>[/step-<k>]`.
    Spec(SpecCitation),
    /// Lines of a fetched document: `<doc>@sha256:<hash>#L<a>-L<b>`.
    Document(DocumentCitation),
}

impl FromStr for Citation {
    type Err = CitationError;

    /// Picks the code form unless the text after the first `@` starts with
    /// `sha256:`. Under `sha256:`, a fragment of `L` and a digit names
    /// document lines; any other fragment is a spec section.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let (_, rest) = s.split_once('@').ok_or(CitationError::MissingAt)?;
        if rest.starts_with("sha256:") {
            let fragment = rest.split_once('#').map_or("", |(_, f)| f);
            if is_line_fragment(fragment) {
                s.parse().map(Citation::Document)
            } else {
                s.parse().map(Citation::Spec)
            }
        } else {
            s.parse().map(Citation::Code)
        }
    }
}

impl fmt::Display for Citation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Citation::Code(c) => c.fmt(f),
            Citation::Spec(c) => c.fmt(f),
            Citation::Document(c) => c.fmt(f),
        }
    }
}

/// Why a string is not a canonical citation.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum CitationError {
    /// The string has no `@` after the repo or document name.
    #[error("no `@` between the name and the version")]
    MissingAt,

    /// The string starts with `@`.
    #[error("nothing before `@`")]
    EmptyName,

    /// The repo or document name has a character citations don't allow.
    #[error("name {found:?} has a character citations don't allow")]
    BadName {
        /// The name as written.
        found: String,
    },

    /// The commit is not 7 to 64 lowercase hex digits.
    #[error("commit {found:?} is not 7 to 64 lowercase hex digits")]
    BadSha {
        /// The commit as written.
        found: String,
    },

    /// A code citation has no `:` after the commit.
    #[error("no `:` between the commit and the path")]
    MissingPath,

    /// A code citation's path is empty.
    #[error("empty path")]
    EmptyPath,

    /// A code citation has no `#L` line range after the path.
    #[error("no `#L` line range after the path")]
    MissingLines,

    /// A number is empty, not decimal, zero, too big or has a leading zero.
    #[error("{what} {found:?} is not a number from 1 without leading zeros")]
    BadNumber {
        /// Which number: `line`, `section`, `step` or `RFC`.
        what: &'static str,
        /// The number as written.
        found: String,
    },

    /// A line range ends before it starts.
    #[error("line range L{start}-L{end} ends before it starts")]
    ReversedRange {
        /// The first line.
        start: u32,
        /// The last line.
        end: u32,
    },

    /// A one-line range is written as a range; the canonical form is `#L<n>`.
    #[error("a single line is written #L{line}, not #L{line}-L{line}")]
    SingleLineRange {
        /// The line.
        line: u32,
    },

    /// The spec content hash is not 12 lowercase hex digits.
    #[error("content hash {found:?} is not 12 lowercase hex digits")]
    BadHash {
        /// The hash as written.
        found: String,
    },

    /// A spec citation has no `#section-` after the hash.
    #[error("no `#section-` after the hash")]
    MissingSection,

    /// A spec citation names a step but no section.
    #[error("a step needs a section: write #section-<n>/step-<k>")]
    StepWithoutSection,

    /// The section is not dot-separated numbers.
    #[error("section {found:?} is not dot-separated numbers like 3.1.3.7")]
    BadSection {
        /// The section as written.
        found: String,
    },

    /// A written citation names a document that is neither an RFC nor a
    /// known alias.
    #[error("no document is called {found:?}")]
    UnknownDocument {
        /// The document as written.
        found: String,
    },

    /// A written citation has text after it that is not a step.
    #[error("unexpected {found:?} after the citation")]
    TrailingText {
        /// The text after the citation, trimmed.
        found: String,
    },

    /// A spec URL has no `#` anchor naming a section.
    #[error("spec URL {url:?} has no #anchor naming a section")]
    UrlWithoutAnchor {
        /// The URL as written.
        url: String,
    },

    /// An anchor has whitespace or a character no heading anchor has.
    #[error("anchor {found:?} has whitespace or a character anchors don't have")]
    BadAnchor {
        /// The anchor as written, without `#`.
        found: String,
    },

    /// An anchor reference has no `#` after the path or hash.
    #[error("no `#` anchor after the path or hash")]
    MissingAnchor,

    /// An anchor reference has `#` and nothing after it.
    #[error("empty anchor after `#`")]
    EmptyAnchor,

    /// An anchor reference's fragment names lines or a spec section, which
    /// the canonical citation forms spell.
    #[error("#{found} names lines or a spec section, not a heading anchor")]
    NotAnAnchor {
        /// The fragment as written, without `#`.
        found: String,
    },
}

/// Whether a fragment names lines: `L` then a digit. Heading anchors are
/// lowercase, so `l10` stays free for them.
pub(crate) fn is_line_fragment(fragment: &str) -> bool {
    fragment
        .strip_prefix('L')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit()))
}

/// Parses a canonical number: decimal digits only, no leading zero, at least
/// 1, and small enough for a `u32`. `what` names the number in the
/// error, such as `"RFC"` or `"step"`.
pub fn parse_number(s: &str, what: &'static str) -> Result<u32, CitationError> {
    let bad = || CitationError::BadNumber {
        what,
        found: s.into(),
    };
    // The digit check comes first: `u32::from_str` accepts a leading `+`.
    if s.is_empty() || !s.chars().all(|c| c.is_ascii_digit()) || s.starts_with('0') {
        return Err(bad());
    }
    s.parse().map_err(|_| bad())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citation_picks_the_code_form() {
        let s = "github.com/panva/openid-client@3f2a9c1:lib/client.js#L412-L455";
        let c: Citation = s.parse().unwrap();
        assert!(matches!(c, Citation::Code(_)));
        assert_eq!(c.to_string(), s);
    }

    #[test]
    fn citation_picks_the_spec_form() {
        let s = "openid-connect-core-1_0@sha256:1a2b3c4d5e6f#section-3.1.3.7/step-13";
        let c: Citation = s.parse().unwrap();
        assert!(matches!(c, Citation::Spec(_)));
        assert_eq!(c.to_string(), s);
    }

    #[test]
    fn citation_picks_the_document_form_for_lines_under_a_hash() {
        let s = "rfc9449@sha256:1a2b3c4d5e6f#L120-L140";
        let c: Citation = s.parse().unwrap();
        assert!(matches!(c, Citation::Document(_)));
        assert_eq!(c.to_string(), s);
        let s = "rfc9449@sha256:1a2b3c4d5e6f#section-4.3";
        assert!(matches!(s.parse::<Citation>(), Ok(Citation::Spec(_))));
        assert_eq!(
            "rfc9449@sha256:1a2b3c4d5e6f#L10-L10".parse::<Citation>(),
            Err(CitationError::SingleLineRange { line: 10 })
        );
    }

    #[test]
    fn an_anchor_is_not_a_canonical_citation() {
        assert!(
            "notes@sha256:1a2b3c4d5e6f#install"
                .parse::<Citation>()
                .is_err()
        );
        assert!(
            "repo@abc1234:README.md#install"
                .parse::<Citation>()
                .is_err()
        );
    }

    #[test]
    fn citation_without_at_is_an_error() {
        assert_eq!(
            "rfc9449#section-4.3".parse::<Citation>(),
            Err(CitationError::MissingAt)
        );
    }

    #[test]
    fn citation_with_a_bad_hash_reports_the_hash() {
        assert!(matches!(
            "rfc9449@sha256:1a2b#section-4.3".parse::<Citation>(),
            Err(CitationError::BadHash { .. })
        ));
    }
}
