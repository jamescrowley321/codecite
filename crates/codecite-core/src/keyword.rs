//! Requirement keywords: the uppercase BCP 14 words (RFC 2119, RFC 8174)
//! that say how strongly a spec requires something.

use std::fmt;
use std::str::FromStr;

/// One BCP 14 requirement keyword. Two-word keywords such as `MUST NOT`
/// are one keyword, not `MUST` plus `NOT`.
///
/// The variants are in the order RFC 2119 lists them, and sort that way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Keyword {
    /// `MUST`
    Must,
    /// `MUST NOT`
    MustNot,
    /// `REQUIRED`
    Required,
    /// `SHALL`
    Shall,
    /// `SHALL NOT`
    ShallNot,
    /// `SHOULD`
    Should,
    /// `SHOULD NOT`
    ShouldNot,
    /// `RECOMMENDED`
    Recommended,
    /// `NOT RECOMMENDED`
    NotRecommended,
    /// `MAY`
    May,
    /// `OPTIONAL`
    Optional,
}

impl Keyword {
    /// Every keyword, in order.
    pub const ALL: [Keyword; 11] = [
        Self::Must,
        Self::MustNot,
        Self::Required,
        Self::Shall,
        Self::ShallNot,
        Self::Should,
        Self::ShouldNot,
        Self::Recommended,
        Self::NotRecommended,
        Self::May,
        Self::Optional,
    ];

    /// The keyword as a spec writes it: `MUST NOT`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Must => "MUST",
            Self::MustNot => "MUST NOT",
            Self::Required => "REQUIRED",
            Self::Shall => "SHALL",
            Self::ShallNot => "SHALL NOT",
            Self::Should => "SHOULD",
            Self::ShouldNot => "SHOULD NOT",
            Self::Recommended => "RECOMMENDED",
            Self::NotRecommended => "NOT RECOMMENDED",
            Self::May => "MAY",
            Self::Optional => "OPTIONAL",
        }
    }
}

impl fmt::Display for Keyword {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A string that is not one of the eleven keywords.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not a BCP 14 requirement keyword: {found:?}")]
pub struct UnknownKeyword {
    /// The string that was parsed.
    pub found: String,
}

impl FromStr for Keyword {
    type Err = UnknownKeyword;

    /// Parses a keyword exactly as [`Keyword::as_str`] writes it: uppercase,
    /// with one space in the two-word keywords.
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::ALL
            .into_iter()
            .find(|k| k.as_str() == s)
            .ok_or_else(|| UnknownKeyword { found: s.into() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_keyword_parses_back_from_its_string() {
        for k in Keyword::ALL {
            assert_eq!(k.as_str().parse(), Ok(k));
            assert_eq!(k.to_string(), k.as_str());
        }
        assert_eq!(
            "must".parse::<Keyword>(),
            Err(UnknownKeyword {
                found: "must".into()
            })
        );
        assert!("MUST  NOT".parse::<Keyword>().is_err());
        assert!("NOT".parse::<Keyword>().is_err());
    }
}
