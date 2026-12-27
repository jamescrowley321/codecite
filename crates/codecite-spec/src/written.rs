//! The spec citation forms people write: `RFC 9449 §4.3`,
//! `RFC9449 Section 4.3`, `OIDC Core §3.1.3.7 step 13`, `Core 3.1.3.7(13)`, a
//! bare `§3.1.3.7`, an appendix as `RFC 8693 §A.1` or `RFC 8693 Appendix A`,
//! and spec URLs with an anchor. They parse to an unresolved
//! [`SpecReference`]; resolving one against a corpus is `read`'s and `cite`'s
//! job.

use std::collections::{BTreeSet, HashMap};

use codecite_core::{CitationError, SectionNumber, SpecTarget, is_doc_name, parse_number};

/// The names people write for spec documents, such as `OIDC Core` for
/// `openid-connect-core-1_0`. The manifest supplies them. Lookups ignore
/// ASCII case and treat any run of whitespace as one space.
///
/// A query adds each document's own name, which then names that document
/// too. An alias wins over a name. A name matches as written, or in
/// another ASCII case when only one document's name matches so: of
/// `Notes` and `notes`, `NOTES` names neither.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SpecAliases {
    aliases: HashMap<String, String>,
    documents: BTreeSet<String>,
}

impl SpecAliases {
    /// An empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Makes `alias` name the document `doc`, replacing any earlier entry.
    pub fn insert(&mut self, alias: &str, doc: &str) {
        self.aliases.insert(normalize(alias), doc.into());
    }

    /// Makes each of `names`, the corpus's document names, name its own
    /// document. They are no aliases: [`SpecAliases::iter`] leaves them out.
    pub fn insert_documents<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        self.documents.extend(names.into_iter().map(String::from));
    }

    /// The document `alias` names, if any: by an alias, or else by its
    /// own name.
    pub fn get(&self, alias: &str) -> Option<&str> {
        if let Some(doc) = self.aliases.get(&normalize(alias)) {
            return Some(doc);
        }
        let name = alias.trim();
        if let Some(doc) = self.documents.get(name) {
            return Some(doc);
        }
        let mut matches = self
            .documents
            .iter()
            .filter(|doc| doc.eq_ignore_ascii_case(name));
        let doc = matches.next()?;
        matches.next().is_none().then_some(doc.as_str())
    }

    /// The document `text` names as a citation's document does: an alias,
    /// a document's own name, or `RFC 6749` / `rfc6749` as `rfc6749`.
    /// `None` for anything else.
    pub fn document(&self, text: &str) -> Option<String> {
        resolve_doc(text, self).ok().flatten()
    }

    /// Each alias, as lookups normalize it, with the document it names, in
    /// no particular order.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.aliases
            .iter()
            .map(|(alias, doc)| (alias.as_str(), doc.as_str()))
    }
}

impl<'a> FromIterator<(&'a str, &'a str)> for SpecAliases {
    fn from_iter<I: IntoIterator<Item = (&'a str, &'a str)>>(iter: I) -> Self {
        let mut aliases = Self::new();
        for (alias, doc) in iter {
            aliases.insert(alias, doc);
        }
        aliases
    }
}

/// Lowercases ASCII and collapses whitespace, so `OIDC  Core` and
/// `oidc core` are the same alias.
fn normalize(s: &str) -> String {
    s.split_whitespace()
        .map(str::to_ascii_lowercase)
        .collect::<Vec<_>>()
        .join(" ")
}

/// A spec citation as people write it, not yet resolved against a corpus:
/// an optional document, a target and an optional step.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SpecReference {
    doc: Option<String>,
    target: SpecTarget,
    step: Option<u32>,
}

impl SpecReference {
    /// The document, such as `rfc9449`, or `None` for a bare `§3.1` that
    /// names none.
    pub fn doc(&self) -> Option<&str> {
        self.doc.as_deref()
    }

    /// The section or anchor cited.
    pub fn target(&self) -> &SpecTarget {
        &self.target
    }

    /// The step inside the section, if the citation names one.
    pub fn step(&self) -> Option<u32> {
        self.step
    }

    /// The same reference with its document set to `doc`, such as a bare
    /// `§3.1.3.6` given the document of the URL it links to.
    pub fn in_document(self, doc: &str) -> Self {
        Self {
            doc: Some(doc.into()),
            ..self
        }
    }

    /// Parses one written spec citation.
    ///
    /// Returns `Ok(None)` when `s` is not shaped like a written spec citation
    /// at all, so a caller can try another parser, and `Err` when it is
    /// shaped like one but malformed.
    pub fn parse(s: &str, aliases: &SpecAliases) -> Result<Option<Self>, CitationError> {
        let s = s.trim();
        // The URL branch owns every string with a scheme, even one with a
        // space or `§` in its anchor.
        if let Some(rest) = s
            .strip_prefix("https://")
            .or_else(|| s.strip_prefix("http://"))
        {
            return Self::url(s, rest);
        }
        if let Some((doc, locator)) = s.split_once('§') {
            return Self::written(resolve_doc(doc, aliases)?, locator.trim_start()).map(Some);
        }
        let words: Vec<&str> = s.split_whitespace().collect();
        let word = |w: &&str| w.eq_ignore_ascii_case("section") || w.eq_ignore_ascii_case(APPENDIX);
        if let Some(i) = words.iter().position(word) {
            let doc = resolve_doc(&words[..i].join(" "), aliases)?;
            let locator = words[i + 1..].join(" ");
            let reference = Self::written(doc, &locator)?;
            // `Appendix 3` names no appendix.
            if words[i].eq_ignore_ascii_case(APPENDIX) && !reference.is_appendix() {
                return Err(CitationError::BadSection { found: locator });
            }
            return Ok(Some(reference));
        }
        Self::bare(s, aliases)
    }

    /// An RFC Editor or OpenID spec URL with an anchor; `rest` is `url`
    /// without its scheme. Any other URL is no match.
    fn url(url: &str, rest: &str) -> Result<Option<Self>, CitationError> {
        let rest = rest.strip_prefix("www.").unwrap_or(rest);
        let (path, anchor) = match rest.split_once('#') {
            Some((path, anchor)) => (path, Some(anchor)),
            None => (rest, None),
        };
        if let Some(name) = path.strip_prefix("rfc-editor.org/rfc/") {
            let name = name.strip_suffix(".html").unwrap_or(name);
            let Some(n) = name
                .strip_prefix("rfc")
                .filter(|n| n.starts_with(|c: char| c.is_ascii_digit()))
            else {
                return Ok(None);
            };
            let doc = format!("rfc{}", parse_number(n, "RFC")?);
            let anchor = need_anchor(url, anchor)?;
            let target = match anchor.strip_prefix("section-") {
                Some(section) => SpecTarget::Section(url_section(section)?),
                None => SpecTarget::Anchor(anchor.into()),
            };
            return Ok(Some(Self {
                doc: Some(doc),
                target,
                step: None,
            }));
        }
        if let Some(file) = path.strip_prefix("openid.net/specs/") {
            let Some(name) = file.strip_suffix(".html").filter(|n| is_doc_name(n)) else {
                return Ok(None);
            };
            return Ok(Some(Self {
                doc: Some(name.into()),
                target: SpecTarget::Anchor(need_anchor(url, anchor)?.into()),
                step: None,
            }));
        }
        Ok(None)
    }

    /// Whether the target is an appendix or a section of one.
    fn is_appendix(&self) -> bool {
        matches!(&self.target, SpecTarget::Section(n) if n.appendix().is_some())
    }

    /// Builds a reference from a document and the text after `§`,
    /// `Section` or `Appendix`. After `§`, the word `Appendix` may come
    /// first: `§ Appendix A`.
    fn written(doc: Option<String>, locator: &str) -> Result<Self, CitationError> {
        let named = appendix_word(locator);
        let (section, step) = parse_locator(named.unwrap_or(locator))?;
        if named.is_some() && section.appendix().is_none() {
            return Err(CitationError::BadSection {
                found: locator.into(),
            });
        }
        Ok(Self {
            doc,
            target: SpecTarget::Section(section),
            step,
        })
    }

    /// The bare form `<doc> <n>(<k>)`. Only a known document marks it as a
    /// citation, so an unknown one is no match rather than an error.
    fn bare(s: &str, aliases: &SpecAliases) -> Result<Option<Self>, CitationError> {
        let Some((doc, last)) = s.rsplit_once(char::is_whitespace) else {
            return Ok(None);
        };
        if !last.starts_with(|c: char| c.is_ascii_digit()) || !last.ends_with(')') {
            return Ok(None);
        }
        let doc = match resolve_doc(doc, aliases) {
            Ok(Some(doc)) => doc,
            Ok(None) | Err(CitationError::UnknownDocument { .. }) => return Ok(None),
            Err(e) => return Err(e),
        };
        Self::written(Some(doc), last).map(Some)
    }
}

/// Resolves the document text before `§` or `Section`: empty is `None`, an
/// alias wins, then a document's own name, then `RFC <n>` or `RFC<n>`, in
/// any ASCII case, is `rfc<n>`.
fn resolve_doc(text: &str, aliases: &SpecAliases) -> Result<Option<String>, CitationError> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    if let Some(doc) = aliases.get(text) {
        return Ok(Some(doc.into()));
    }
    if let Some((prefix, n)) = text.split_at_checked(3)
        && prefix.eq_ignore_ascii_case("rfc")
    {
        return Ok(Some(format!("rfc{}", parse_number(n.trim(), "RFC")?)));
    }
    Err(CitationError::UnknownDocument { found: text.into() })
}

/// The section an RFC URL's `section-<n>` anchor names; `section` is what
/// follows `section-`. Besides the canonical `4.3` and `A.1`, it takes
/// the anchors an earlier xml2rfc v3 wrote for an appendix, which a reader
/// copies from such a page: `appendix.a` for Appendix A and `a.1` for A.1.
/// The section is looked up by its number, so the URL resolves whichever
/// way the indexed page anchors it.
fn url_section(section: &str) -> Result<SectionNumber, CitationError> {
    if let Ok(number) = section.parse() {
        return Ok(number);
    }
    let bad = || CitationError::BadSection {
        found: section.into(),
    };
    let rest = section.strip_prefix("appendix.").unwrap_or(section);
    let mut chars = rest.chars();
    let letter = chars
        .next()
        .filter(char::is_ascii_lowercase)
        .ok_or_else(bad)?;
    format!("{}{}", letter.to_ascii_uppercase(), chars.as_str())
        .parse()
        .map_err(|_| bad())
}

/// The anchor of a recognized spec URL, which must be present, non-empty
/// and free of whitespace.
fn need_anchor<'a>(url: &str, anchor: Option<&'a str>) -> Result<&'a str, CitationError> {
    match anchor {
        None | Some("") => Err(CitationError::UrlWithoutAnchor { url: url.into() }),
        Some(a) if a.contains(char::is_whitespace) => {
            Err(CitationError::BadAnchor { found: a.into() })
        }
        Some(a) => Ok(a),
    }
}

/// The word that names an appendix, in any ASCII case.
const APPENDIX: &str = "appendix";

/// What follows the word `Appendix` and its whitespace, when `locator`
/// starts with them.
fn appendix_word(locator: &str) -> Option<&str> {
    let word = locator.get(..APPENDIX.len())?;
    let rest = &locator[APPENDIX.len()..];
    (word.eq_ignore_ascii_case(APPENDIX) && rest.starts_with(char::is_whitespace))
        .then(|| rest.trim_start())
}

/// The section a locator names when it names no step: `2.4`, `A.1`, `a.1`
/// or `Appendix A`, as after `§` in a written citation. `None` for
/// anything else, `Appendix 3` among them.
pub(crate) fn section_number(locator: &str) -> Option<SectionNumber> {
    let named = appendix_word(locator);
    let (section, step) = parse_locator(named.unwrap_or(locator)).ok()?;
    (step.is_none() && (named.is_none() || section.appendix().is_some())).then_some(section)
}

/// Parses `<section>`, `<section>(<step>)` or `<section> step <step>`.
/// The section is a number, or an appendix's: a letter in either case,
/// read as its capital, alone or with numbers after it (`A`, `a.1`).
fn parse_locator(locator: &str) -> Result<(SectionNumber, Option<u32>), CitationError> {
    // An appendix letter stands alone: the `A` of `Abstract` is none.
    let mut chars = locator.chars();
    let letter = chars.next().filter(char::is_ascii_alphabetic).filter(|_| {
        !chars
            .as_str()
            .starts_with(|c: char| c.is_ascii_alphanumeric())
    });
    let numbers = if letter.is_some() {
        chars.as_str()
    } else {
        locator
    };
    // `find` returns a char boundary, so `split_at` cannot panic on
    // multibyte input.
    let end = numbers
        .find(|c: char| !(c.is_ascii_digit() || c == '.'))
        .unwrap_or(numbers.len());
    let (numbers, rest) = numbers.split_at(end);
    let section = match letter {
        Some(letter) => format!("{}{numbers}", letter.to_ascii_uppercase()).parse()?,
        None => numbers.parse()?,
    };
    let step = if rest.is_empty() {
        None
    } else if let Some(k) = rest.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        Some(parse_number(k, "step")?)
    } else if let Some(k) = step_word(rest) {
        Some(parse_number(k, "step")?)
    } else {
        return Err(CitationError::TrailingText {
            found: rest.trim().into(),
        });
    };
    Ok((section, step))
}

/// The `<k>` in ` step <k>`, when that is all of `rest`.
fn step_word(rest: &str) -> Option<&str> {
    if !rest.starts_with(char::is_whitespace) {
        return None;
    }
    let mut words = rest.split_whitespace();
    match (words.next(), words.next(), words.next()) {
        (Some(w), Some(k), None) if w.eq_ignore_ascii_case("step") => Some(k),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whether an error is the kind a malformed-input case expects.
    type ErrorCheck = fn(&CitationError) -> bool;

    fn aliases() -> SpecAliases {
        [
            ("OIDC Core", "openid-connect-core-1_0"),
            ("OIDC Core 1.0", "openid-connect-core-1_0"),
            ("OpenID Connect Core 1.0", "openid-connect-core-1_0"),
            ("Core", "openid-connect-core-1_0"),
            ("OIDC Discovery 1.0", "openid-connect-discovery-1_0"),
            ("Back-Channel Logout 1.0", "openid-connect-backchannel-1_0"),
        ]
        .into_iter()
        .collect()
    }

    /// The document a written citation names, given the table.
    fn doc_of(s: &str, aliases: &SpecAliases) -> Result<String, CitationError> {
        let r = SpecReference::parse(s, aliases)?.expect("a written citation");
        Ok(r.doc().expect("a document").to_owned())
    }

    #[test]
    fn names_that_differ_only_in_case_are_each_their_own_document() {
        let mut aliases = SpecAliases::new();
        aliases.insert_documents(["Notes", "notes", "openid-connect-core-1_0"]);
        assert_eq!(doc_of("Notes §1", &aliases).unwrap(), "Notes");
        assert_eq!(doc_of("notes §1", &aliases).unwrap(), "notes");
        assert_eq!(doc_of("notes Section 1", &aliases).unwrap(), "notes");
        // Neither spelling: it names no one document, so it names none.
        let err = doc_of("NOTES §1", &aliases).unwrap_err();
        assert!(
            matches!(&err, CitationError::UnknownDocument { found } if found == "NOTES"),
            "{err:?}"
        );
        // A name with one spelling ignores case.
        assert_eq!(
            doc_of("OpenID-Connect-Core-1_0 §2", &aliases).unwrap(),
            "openid-connect-core-1_0"
        );
        assert_eq!(aliases.document("NOTES"), None);
        assert_eq!(aliases.document("Notes").as_deref(), Some("Notes"));
    }

    #[test]
    fn an_alias_spelled_as_another_documents_name_keeps_its_meaning() {
        // In either order of filling the table.
        let mut names_first = SpecAliases::new();
        names_first.insert_documents(["logout-1_0", "session-1_0"]);
        names_first.insert("session-1_0", "logout-1_0");
        let mut alias_first = SpecAliases::new();
        alias_first.insert("Session-1_0", "logout-1_0");
        alias_first.insert_documents(["logout-1_0", "session-1_0"]);
        for aliases in [&names_first, &alias_first] {
            assert_eq!(doc_of("session-1_0 §2", aliases).unwrap(), "logout-1_0");
            assert_eq!(doc_of("logout-1_0 §2", aliases).unwrap(), "logout-1_0");
        }
        // The names are no aliases: only what the manifest gave is stored.
        assert_eq!(names_first.iter().count(), 1);
    }

    #[test]
    fn the_rfc_prefix_ignores_case() {
        for written in ["Rfc 9449 §4.3", "rFC9449 Section 4.3", "RFC 9449 §4.3"] {
            assert_eq!(
                doc_of(written, &SpecAliases::new()).unwrap(),
                "rfc9449",
                "{written}"
            );
        }
        // A document whose name starts with `rfc` is read by its name.
        let mut aliases = SpecAliases::new();
        aliases.insert_documents(["rfc-notes"]);
        assert_eq!(doc_of("rfc-notes §1", &aliases).unwrap(), "rfc-notes");
        assert_eq!(aliases.document("Rfc 6749").as_deref(), Some("rfc6749"));
    }

    /// Parses `s` and checks the document, section parts and step.
    fn check(s: &str, doc: Option<&str>, section: &[u32], step: Option<u32>) {
        let r = SpecReference::parse(s, &aliases())
            .unwrap_or_else(|e| panic!("{s}: {e}"))
            .unwrap_or_else(|| panic!("{s}: no match"));
        assert_eq!(r.doc(), doc, "{s}");
        match r.target() {
            SpecTarget::Section(n) => assert_eq!(n.parts(), section, "{s}"),
            SpecTarget::Anchor(a) => panic!("{s}: anchor {a}"),
        }
        assert_eq!(r.step(), step, "{s}");
    }

    #[test]
    fn forms_from_the_issue() {
        check("RFC 9449 §4.3", Some("rfc9449"), &[4, 3], None);
        check("RFC9449 Section 4.3", Some("rfc9449"), &[4, 3], None);
        check(
            "OIDC Core §3.1.3.7 step 13",
            Some("openid-connect-core-1_0"),
            &[3, 1, 3, 7],
            Some(13),
        );
        check(
            "Core 3.1.3.7(13)",
            Some("openid-connect-core-1_0"),
            &[3, 1, 3, 7],
            Some(13),
        );
        check("§3.1.3.7 step 12", None, &[3, 1, 3, 7], Some(12));
    }

    /// Parses `s` and checks the document, the section as it is written
    /// canonically, and the step.
    fn check_appendix(s: &str, doc: Option<&str>, section: &str, step: Option<u32>) {
        let r = SpecReference::parse(s, &aliases())
            .unwrap_or_else(|e| panic!("{s}: {e}"))
            .unwrap_or_else(|| panic!("{s}: no match"));
        assert_eq!(r.doc(), doc, "{s}");
        assert_eq!(
            r.target(),
            &SpecTarget::Section(section.parse().unwrap()),
            "{s}"
        );
        assert_eq!(r.step(), step, "{s}");
    }

    #[test]
    fn an_appendix_is_cited_by_its_letter() {
        let rfc = Some("rfc8693");
        check_appendix("RFC 8693 §A", rfc, "A", None);
        check_appendix("RFC 8693 §A.1", rfc, "A.1", None);
        check_appendix("RFC 8693 Appendix A", rfc, "A", None);
        check_appendix("RFC 8693 appendix A.1", rfc, "A.1", None);
        check_appendix("RFC8693 APPENDIX B.2.10", rfc, "B.2.10", None);
        check_appendix("RFC 8693 Section A.1", rfc, "A.1", None);
        check_appendix("RFC 8693 § Appendix A.1", rfc, "A.1", None);
        check_appendix("RFC 8693 §a.1", rfc, "A.1", None);
        check_appendix("RFC 8693 appendix a", rfc, "A", None);
        check_appendix("§A.1", None, "A.1", None);
        check_appendix("Appendix A", None, "A", None);
        check_appendix(
            "OIDC Core Appendix A.3",
            Some("openid-connect-core-1_0"),
            "A.3",
            None,
        );
        check_appendix("RFC 8693 §A.1 step 2", rfc, "A.1", Some(2));
        check_appendix("RFC 8693 Appendix A.1(2)", rfc, "A.1", Some(2));
        // A numbered section still parses as before.
        check("RFC 8693 §2.1", rfc, &[2, 1], None);
    }

    #[test]
    fn a_malformed_appendix_is_an_error() {
        use CitationError::*;
        let cases: &[(&str, ErrorCheck)] = &[
            ("RFC 8693 Appendix 3", |e| matches!(e, BadSection { .. })),
            ("RFC 8693 § Appendix 3", |e| matches!(e, BadSection { .. })),
            ("RFC 8693 Appendix", |e| matches!(e, BadSection { .. })),
            ("RFC 8693 §Abstract", |e| matches!(e, BadSection { .. })),
            ("RFC 8693 §AB", |e| matches!(e, BadSection { .. })),
            ("RFC 8693 §A1", |e| matches!(e, BadSection { .. })),
            ("RFC 8693 §A.", |e| matches!(e, BadSection { .. })),
            ("RFC 8693 §A.01", |e| matches!(e, BadSection { .. })),
            ("RFC 8693 §É.1", |e| matches!(e, BadSection { .. })),
            ("RFC 8693 Appendix A.1 and more", |e| {
                matches!(e, TrailingText { .. })
            }),
            ("Foo Appendix A", |e| matches!(e, UnknownDocument { .. })),
        ];
        for (s, expected) in cases {
            let err = SpecReference::parse(s, &aliases()).unwrap_err();
            assert!(expected(&err), "{s}: {err:?}");
        }
    }

    /// Citation shapes found in ~/repos/auth/identity-model at 9458d60
    /// (grep for `§` and `Section`), as written there.
    #[test]
    fn shapes_from_identity_model() {
        let core = Some("openid-connect-core-1_0");
        check("RFC 9449 §8", Some("rfc9449"), &[8], None);
        check("RFC 6749 §2.3.1", Some("rfc6749"), &[2, 3, 1], None);
        check("OIDC Core §3.1.3.7", core, &[3, 1, 3, 7], None);
        check("OIDC Core 1.0 §3.1.3.7", core, &[3, 1, 3, 7], None);
        check(
            "OIDC Discovery 1.0 §3",
            Some("openid-connect-discovery-1_0"),
            &[3],
            None,
        );
        check(
            "Back-Channel Logout 1.0 §2.4 step 2",
            Some("openid-connect-backchannel-1_0"),
            &[2, 4],
            Some(2),
        );
        check("§3.3.2.11", None, &[3, 3, 2, 11], None);
        check("§3.1.3.7 step 11", None, &[3, 1, 3, 7], Some(11));
        check("RFC 7592 Section 2.3", Some("rfc7592"), &[2, 3], None);
        check("OpenID Connect Core 1.0 Section 9", core, &[9], None);
        check("OIDC Core Section 10.1", core, &[10, 1], None);
        check("Section 2.2", None, &[2, 2], None);
    }

    #[test]
    fn spacing_and_case_are_forgiven() {
        let core = Some("openid-connect-core-1_0");
        check("  oidc  core   §3.1  ", core, &[3, 1], None);
        check("RFC 9449 § 4.3", Some("rfc9449"), &[4, 3], None);
        check("rfc9449 section 4.3", Some("rfc9449"), &[4, 3], None);
        check("Core §3.1.3.7 Step 13", core, &[3, 1, 3, 7], Some(13));
        check("Core §3.1.3.7(13)", core, &[3, 1, 3, 7], Some(13));
    }

    #[test]
    fn in_document_names_the_document() {
        let r = SpecReference::parse("§3.1.3.6 step 2", &aliases())
            .unwrap()
            .unwrap()
            .in_document("openid-connect-core-1_0");
        assert_eq!(r.doc(), Some("openid-connect-core-1_0"));
        assert_eq!(r.target(), &SpecTarget::Section("3.1.3.6".parse().unwrap()));
        assert_eq!(r.step(), Some(2));
    }

    #[test]
    fn iter_yields_normalized_aliases() {
        let a: SpecAliases = [("OIDC  Core", "openid-connect-core-1_0")]
            .into_iter()
            .collect();
        let pairs: Vec<(&str, &str)> = a.iter().collect();
        assert_eq!(pairs, [("oidc core", "openid-connect-core-1_0")]);
        let again: SpecAliases = a.iter().collect();
        assert_eq!(again, a);
    }

    #[test]
    fn an_alias_wins_over_the_rfc_rule() {
        let a: SpecAliases = [("RFC 6749bis", "draft-ietf-oauth-v2-1")]
            .into_iter()
            .collect();
        let r = SpecReference::parse("RFC 6749bis §4.1", &a)
            .unwrap()
            .unwrap();
        assert_eq!(r.doc(), Some("draft-ietf-oauth-v2-1"));
    }

    #[test]
    fn non_citations_are_none() {
        for s in [
            "",
            "hello world",
            "rfc9449@sha256:1a2b3c4d5e6f#section-4.3",
            "github.com/panva/openid-client@3f2a9c1:lib/client.js#L412",
            "len(2)",
            "Unknown 3.1(2)",
            "Core 3.1.3.7",
        ] {
            assert_eq!(SpecReference::parse(s, &aliases()), Ok(None), "{s:?}");
        }
    }

    #[test]
    fn malformed_citations_are_errors() {
        use CitationError::*;
        let cases: &[(&str, ErrorCheck)] = &[
            ("Foo §3.1", |e| matches!(e, UnknownDocument { .. })),
            ("Foo Section 3.1", |e| matches!(e, UnknownDocument { .. })),
            ("§", |e| matches!(e, BadSection { .. })),
            ("RFC 9449 §04.3", |e| matches!(e, BadSection { .. })),
            ("§3.1.3.7.", |e| matches!(e, BadSection { .. })),
            ("RFC 09449 §4.3", |e| {
                matches!(e, BadNumber { what: "RFC", .. })
            }),
            ("RFC §4.3", |e| matches!(e, BadNumber { what: "RFC", .. })),
            ("§3.1.3.7 step 0", |e| {
                matches!(e, BadNumber { what: "step", .. })
            }),
            ("§3.1.3.7 step 4-6", |e| {
                matches!(e, BadNumber { what: "step", .. })
            }),
            ("Core 3.1.3.7(013)", |e| {
                matches!(e, BadNumber { what: "step", .. })
            }),
            ("§3.1.3.7 steps 4-6", |e| matches!(e, TrailingText { .. })),
            ("§2 / §3.1.3.7", |e| matches!(e, TrailingText { .. })),
            ("§5.1–5.2", |e| matches!(e, TrailingText { .. })),
            ("RFC 9449 §8: honor", |e| matches!(e, TrailingText { .. })),
            ("§3.1.3.7 step 12 extra", |e| {
                matches!(e, TrailingText { .. })
            }),
        ];
        for (s, want) in cases {
            let got = SpecReference::parse(s, &aliases());
            assert!(matches!(&got, Err(e) if want(e)), "{s}: {got:?}");
        }
    }

    #[test]
    fn multibyte_input_is_not_a_panic() {
        for s in ["§3.1é", "§é", "Coreé 3.1(2)", "Core 3.1(2é)", "é Section 1"] {
            let _ = SpecReference::parse(s, &aliases());
        }
    }

    /// Parses a URL and checks the document and target.
    fn check_url(s: &str, doc: &str, target: SpecTarget) {
        let r = SpecReference::parse(s, &aliases())
            .unwrap_or_else(|e| panic!("{s}: {e}"))
            .unwrap_or_else(|| panic!("{s}: no match"));
        assert_eq!(r.doc(), Some(doc), "{s}");
        assert_eq!(r.target(), &target, "{s}");
        assert_eq!(r.step(), None, "{s}");
    }

    fn section(s: &str) -> SpecTarget {
        SpecTarget::Section(s.parse().unwrap())
    }

    fn anchor(s: &str) -> SpecTarget {
        SpecTarget::Anchor(s.into())
    }

    #[test]
    fn urls_from_the_issue() {
        check_url(
            "https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation",
            "openid-connect-core-1_0",
            anchor("IDTokenValidation"),
        );
        check_url(
            "https://www.rfc-editor.org/rfc/rfc9449.html#section-4.3",
            "rfc9449",
            section("4.3"),
        );
    }

    /// An earlier xml2rfc v3 anchors an appendix `section-appendix.a` and
    /// what is under it `section-a.1`, as RFC 8693 is published. A URL
    /// copied from such a page names the section `A` or `A.1`.
    #[test]
    fn a_url_with_an_earlier_v3_appendix_anchor_names_the_appendix() {
        for (fragment, number) in [
            ("section-appendix.a", "A"),
            ("section-appendix.b", "B"),
            ("section-a", "A"),
            ("section-a.1", "A.1"),
            ("section-a.1.1", "A.1.1"),
            ("section-A.1", "A.1"),
        ] {
            for page in ["rfc8693", "rfc8693.html"] {
                let url = format!("https://www.rfc-editor.org/rfc/{page}#{fragment}");
                check_url(&url, "rfc8693", section(number));
            }
        }
        // Anything else after `section-` is still a bad section.
        for fragment in [
            "section-appendix.",
            "section-appendix.ab",
            "section-appendix.a.",
            "section-appendix.1",
            "section-appendix.A",
            "section-ab.1",
            "section-a1",
            "section-a.",
            "section-a.01",
            "section-abstract",
            "section-é.1",
        ] {
            let url = format!("https://www.rfc-editor.org/rfc/rfc8693.html#{fragment}");
            let err = SpecReference::parse(&url, &aliases()).unwrap_err();
            assert!(
                matches!(err, CitationError::BadSection { .. }),
                "{url}: {err:?}"
            );
        }
    }

    /// URL shapes found in ~/repos/auth/identity-model at 9458d60
    /// (grep for `openid.net/specs` and `rfc-editor.org`).
    #[test]
    fn urls_from_identity_model() {
        check_url(
            "https://www.rfc-editor.org/rfc/rfc6749#section-5.2",
            "rfc6749",
            section("5.2"),
        );
        check_url(
            "https://www.rfc-editor.org/rfc/rfc8693#section-2.2.1",
            "rfc8693",
            section("2.2.1"),
        );
        check_url(
            "https://www.rfc-editor.org/rfc/rfc7636#appendix-B",
            "rfc7636",
            anchor("appendix-B"),
        );
        check_url(
            "https://openid.net/specs/openid-connect-discovery-1_0.html#ProviderMetadata",
            "openid-connect-discovery-1_0",
            anchor("ProviderMetadata"),
        );
        check_url(
            "http://openid.net/specs/openid-connect-basic-1_0-32.html#ClaimStability",
            "openid-connect-basic-1_0-32",
            anchor("ClaimStability"),
        );
        check_url(
            "https://rfc-editor.org/rfc/rfc9449#section-8",
            "rfc9449",
            section("8"),
        );
    }

    #[test]
    fn other_urls_are_none() {
        for s in [
            "https://example.com/rfc9449#section-4.3",
            "https://www.rfc-editor.org/info/rfc9449",
            "https://www.rfc-editor.org/rfc/",
            "https://openid.net/specs/",
            "https://openid.net/specs/a/b.html#x",
            "https://openid.net/foundation/",
        ] {
            assert_eq!(SpecReference::parse(s, &aliases()), Ok(None), "{s}");
        }
    }

    #[test]
    fn malformed_urls_are_errors() {
        use CitationError::*;
        let cases: &[(&str, ErrorCheck)] = &[
            ("https://www.rfc-editor.org/rfc/rfc9449", |e| {
                matches!(e, UrlWithoutAnchor { .. })
            }),
            ("https://www.rfc-editor.org/rfc/rfc9449#", |e| {
                matches!(e, UrlWithoutAnchor { .. })
            }),
            (
                "https://openid.net/specs/openid-connect-discovery-1_0.html",
                |e| matches!(e, UrlWithoutAnchor { .. }),
            ),
            ("https://www.rfc-editor.org/rfc/rfc9449#section-04.3", |e| {
                matches!(e, BadSection { .. })
            }),
            ("https://www.rfc-editor.org/rfc/rfc09449#section-1", |e| {
                matches!(e, BadNumber { what: "RFC", .. })
            }),
            (
                "https://openid.net/specs/openid-connect-core-1_0.html#ID Token",
                |e| matches!(e, BadAnchor { .. }),
            ),
        ];
        for (s, want) in cases {
            let got = SpecReference::parse(s, &aliases());
            assert!(matches!(&got, Err(e) if want(e)), "{s}: {got:?}");
        }
    }
}
