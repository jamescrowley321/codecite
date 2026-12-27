//! The requirements governing a spec section: the normative statements of
//! the section, its subsections and the sections linked to it by
//! reference, each with its pinned citation.

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::LazyLock;

use regex::Regex;
use schemars::JsonSchema;
use serde::Serialize;

use codecite_core::{
    Citation, DocumentVersion, Error, MAX_READ_BYTES, ReadOptions, Result, Scope, SearchQuery,
    SectionNumber, Store, defuse_instruction,
};

use crate::normative::collapse;
use crate::read::spec_aliases;
use crate::{Level, StatementKind, normative_level, normative_statements, requirement_keywords};

/// How many search hits a topic looks through for one with a citation
/// form; appendices have none.
const TOPIC_HITS: u32 = 10;

/// How to gather requirements.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RequirementsOptions {
    /// Read an index older than its maximum age instead of refusing it.
    pub allow_stale: bool,
    /// List the statements of the related sections too (`referenced`,
    /// `referring` and `context`), not only how many each has.
    pub related: bool,
}

/// The normative statements found governing a spec section, grouped by
/// the section that states it: what `codecite requirements --json` prints and the MCP
/// `requirements` tool returns.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Requirements {
    /// The section asked about, pinned: `doc@sha256:<12 hex>#section-2.6`.
    /// A step citation asks about its section.
    pub citation: String,
    /// The section's heading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// When the document was last indexed.
    pub indexed_at: String,
    /// The governing sections: the one asked about, its subsections, then
    /// the sections linked to it by reference, in document order. A
    /// related section (`referenced`, `referring` or `context`) has its
    /// `statement_count` and no `statements`, unless they were asked for.
    pub sections: Vec<RequirementSection>,
    /// Whether statements or sections were left out to keep the result
    /// within 64 KiB (`MAX_READ_BYTES`), counted as serialized JSON.
    pub truncated: bool,
    /// Whether the related sections' statements were asked for, which the
    /// human form needs to know.
    #[serde(skip)]
    #[schemars(skip)]
    related: bool,
}

/// One governing section and its normative statements.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct RequirementSection {
    /// The section, pinned.
    pub citation: String,
    /// Its heading.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Why it governs: `asked`; `subsection` of it; `enclosing` it, short
    /// of the top-level section; `referenced` by it, a subsection or an
    /// enclosing section (`Section 2.4`, or a section whose title one of
    /// their titles holds); `referring` to one of those; or `context`, the
    /// enclosing section of a referring subsection.
    pub relation: String,
    /// How many statements it has, listed in `statements` or not.
    pub statement_count: usize,
    /// Its statements: `MUST`-level first, then its steps in order, then
    /// `SHOULD`-level. Empty when it states no rule, and for a related
    /// section (`referenced`, `referring` or `context`) unless the
    /// related sections' statements were asked for.
    pub statements: Vec<Requirement>,
}

/// One normative statement.
#[derive(Debug, Clone, PartialEq, Serialize, JsonSchema)]
pub struct Requirement {
    /// The section or step that holds it, pinned.
    pub citation: String,
    /// `sentence`, `row` (a claim or parameter table row, `term: value`)
    /// or `step`.
    pub kind: String,
    /// Its requirement keywords, such as `MUST NOT`, and `PROHIBITED` for
    /// a row that says so. A step of the section asked about may have
    /// none: every step of it is listed.
    pub keywords: Vec<String>,
    /// The statement, with each run of whitespace one space.
    pub text: String,
}

impl fmt::Display for Requirements {
    /// The human form: the section asked about, then each
    /// governing section and its statements, one per line. The related
    /// sections come last, one line each with how many rules it has,
    /// unless their statements were asked for.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.citation)?;
        if let Some(title) = &self.title {
            write!(f, " · {title}")?;
        }
        writeln!(f, " · indexed {}", self.indexed_at)?;
        let mut short_started = false;
        for section in &self.sections {
            let short = !self.related && is_related(&section.relation);
            if short && !short_started {
                writeln!(f, "\nRelated sections (--related prints their rules):")?;
                short_started = true;
            } else if !short {
                writeln!(f)?;
            }
            write!(f, "{}", section.citation)?;
            if let Some(title) = &section.title {
                write!(f, " · {title}")?;
            }
            write!(f, " ({})", section.relation)?;
            if short {
                let count = section.statement_count;
                let rules = if count == 1 { "rule" } else { "rules" };
                write!(f, " · {count} {rules}")?;
            }
            writeln!(f)?;
            for statement in &section.statements {
                // A statement's text after its first line starts a line
                // of its own, so it can't pass for a line codecite writes.
                let text: Vec<_> = statement.text.split('\n').map(defuse_instruction).collect();
                let text = text.join("\n");
                if statement.keywords.is_empty() {
                    writeln!(f, "  - {text}")?;
                } else {
                    let keywords = statement.keywords.join(", ");
                    writeln!(f, "  [{keywords}] {text}")?;
                }
            }
        }
        if self.truncated {
            writeln!(f, "\n… (truncated)")?;
        }
        Ok(())
    }
}

/// Whether `relation` is one of a related section: one linked to the
/// section asked about by a reference, not part of it or around it.
fn is_related(relation: &str) -> bool {
    [Relation::Referenced, Relation::Referring, Relation::Context]
        .iter()
        .any(|r| r.as_str() == relation)
}

/// A section or step row of one document version.
struct Chunk {
    id: i64,
    number: String,
    title: Option<String>,
    parent: Option<i64>,
    start_line: i64,
    end_line: i64,
    text: String,
}

/// Why a section governs, in the order a section's first reason wins.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Relation {
    Asked,
    Subsection,
    Enclosing,
    Referenced,
    Referring,
    Context,
}

impl Relation {
    fn as_str(self) -> &'static str {
        match self {
            Self::Asked => "asked",
            Self::Subsection => "subsection",
            Self::Enclosing => "enclosing",
            Self::Referenced => "referenced",
            Self::Referring => "referring",
            Self::Context => "context",
        }
    }
}

/// The normative statements governing the section `citation` names:
/// a canonical spec citation or one as people write it, as
/// [`Store::read`] takes it; a step asks about its section.
///
/// The governing sections are, in one document version: the section,
/// with every one of its steps; its subsections, with theirs; the
/// sections enclosing it, short of the top-level one, whose links below
/// count as its own; the
/// sections it or a subsection names (`Section 2.4`, but not
/// `Section 2 of [JWT]`) or whose title of two or more words its title
/// holds; the sections that name it or a subsection; and the enclosing
/// section of each such referring subsection. Elsewhere only steps
/// with a requirement keyword count. Statements come from
/// [`normative_statements`]. A section linked by a reference
/// (`referenced`, `referring`, `context`) carries only its statement
/// count unless [`RequirementsOptions::related`] asks for the statements.
///
/// A citation `read` refuses is the same error, and a code citation is
/// [`Error::NotASpecCitation`].
pub fn requirements(
    store: &Store,
    citation: &str,
    options: &RequirementsOptions,
) -> Result<Requirements> {
    let read = crate::read(
        store,
        citation,
        &ReadOptions {
            max_lines: 1,
            allow_stale: options.allow_stale,
        },
    )?;
    let Ok(Citation::Spec(spec)) = read.citation.parse::<Citation>() else {
        return Err(Error::NotASpecCitation {
            text: citation.trim().into(),
        });
    };
    let source = store
        .document_versions(spec.doc())?
        .into_iter()
        .find(|s| s.revision().starts_with(spec.hash().as_str()))
        .ok_or_else(|| Error::UnknownVersion {
            name: spec.doc().into(),
            version: format!("sha256:{}", spec.hash()),
            known: Vec::new(),
        })?;
    requirements_of(store, &source, &spec.section().to_string(), options.related)
}

/// The requirements of the section of `document` (a name, an alias or
/// `RFC 6749`, as a citation names its document)
/// that a spec search for `topic` ranks first in its current version,
/// among the first ten hits that are numbered sections, not appendices.
/// No such section is [`Error::NoSectionOnTopic`].
pub fn requirements_on(
    store: &Store,
    topic: &str,
    document: &str,
    options: &RequirementsOptions,
) -> Result<Requirements> {
    store.check_fresh(options.allow_stale)?;
    let aliases = spec_aliases(store)?;
    let resolved = aliases.document(document);
    let name = resolved.as_deref().unwrap_or(document.trim());
    let Some(source) = store.current_document(name)? else {
        let versions = store.document_versions(name)?;
        if versions.is_empty() {
            return Err(Error::UnknownSource {
                name: name.into(),
                known: store.document_names()?,
            });
        }
        return Err(Error::UnknownVersion {
            name: name.into(),
            version: "the current version".into(),
            known: versions.iter().map(DocumentVersion::pinned).collect(),
        });
    };
    let glob = glob_literal(name);
    // A lookup of this function's own, so the corpus's `max_results` does
    // not apply: under it, the hits kept could all be appendices.
    let results = store.search_internal(&SearchQuery {
        text: topic,
        language: None,
        path: std::slice::from_ref(&glob),
        exclude: &[],
        no_tests: false,
        only: Some(Scope::Spec),
        limit: TOPIC_HITS,
        allow_stale: options.allow_stale,
        dense: None,
    })?;
    // A topic asks for the section that rules on it. An appendix is
    // indexed and found, but holds examples and history, so it is never
    // the pick; a citation asks for one by name.
    let numbered = |citation: &str| matches!(citation.parse(), Ok(Citation::Spec(c)) if c.section().appendix().is_none());
    let Some(top) = results.iter().find(|r| numbered(&r.citation)) else {
        return Err(Error::NoSectionOnTopic {
            document: source.pinned(),
            topic: topic.into(),
        });
    };
    requirements(store, &top.citation, options)
}

/// The requirements of section `number` of one document version, the
/// related sections' statements listed with `related` and only counted
/// without.
fn requirements_of(
    store: &Store,
    source: &DocumentVersion,
    number: &str,
    related: bool,
) -> Result<Requirements> {
    let document = source.pinned();
    let sections = numbered_chunks(store, source, "section")?;
    let steps = numbered_chunks(store, source, "step")?;
    let Some(asked) = sections.iter().position(|s| s.number == number) else {
        return Err(Error::NoSuchSection {
            document,
            section: number.into(),
            candidates: Vec::new(),
        });
    };
    let relations = governing(&sections, asked);

    let mut order: Vec<usize> = (0..sections.len())
        .filter(|i| relations.contains_key(i))
        .collect();
    // The asked section, its subsections, then the rest, each in
    // document order.
    order.sort_by_key(|i| (relations[i].min(Relation::Referenced), *i));

    // What the sections serialize to, headers and statements, stays
    // within the budget; the fields around them take the rest.
    let mut budget = MAX_READ_BYTES - 1024;
    let mut truncated = false;
    let mut groups = Vec::new();
    for i in order {
        let section = &sections[i];
        let relation = relations[&i];
        let all_steps = matches!(relation, Relation::Asked | Relation::Subsection);
        let citation = format!("{document}#section-{}", section.number);
        let mut statements = statements_of(section, &steps, &citation, all_steps);
        let mut group = RequirementSection {
            citation,
            title: section.title.clone(),
            relation: relation.as_str().into(),
            statement_count: statements.len(),
            statements: Vec::new(),
        };
        if !related && is_related(relation.as_str()) {
            statements.clear();
        }
        let header = serialized_len(&group) + 1;
        if header > budget {
            truncated = true;
            break;
        }
        budget -= header;
        for statement in statements {
            let cost = serialized_len(&statement) + 1;
            if cost > budget {
                truncated = true;
                break;
            }
            budget -= cost;
            group.statements.push(statement);
        }
        groups.push(group);
        if truncated {
            break;
        }
    }
    let asked = &sections[asked];
    Ok(Requirements {
        citation: format!("{document}#section-{}", asked.number),
        title: asked.title.clone(),
        indexed_at: source.indexed_at().to_owned(),
        sections: groups,
        truncated,
        related,
    })
}

/// The `kind` chunks of a document version that have a number, in
/// document order.
fn numbered_chunks(store: &Store, source: &DocumentVersion, kind: &str) -> Result<Vec<Chunk>> {
    Ok(store
        .version_chunks(source, kind)?
        .into_iter()
        .filter_map(|c| {
            Some(Chunk {
                id: c.id,
                number: c.number?,
                title: c.title,
                parent: c.parent_id,
                start_line: c.start_line.into(),
                end_line: c.end_line.into(),
                text: c.text,
            })
        })
        .collect())
}

/// How many bytes `value` serializes to as JSON.
fn serialized_len<T: Serialize>(value: &T) -> usize {
    serde_json::to_string(value).map_or(usize::MAX, |s| s.len())
}

/// The governing sections of `sections[asked]`, by index, with why each
/// governs. Sections without a canonical number are left out.
fn governing(sections: &[Chunk], asked: usize) -> HashMap<usize, Relation> {
    let index: HashMap<i64, usize> = sections
        .iter()
        .enumerate()
        .map(|(i, s)| (s.id, i))
        .collect();
    let by_number: HashMap<&str, usize> = sections
        .iter()
        .enumerate()
        .rev()
        .map(|(i, s)| (s.number.as_str(), i))
        .collect();
    let citable = |i: &usize| sections[*i].number.parse::<SectionNumber>().is_ok();
    let mut relations = HashMap::new();
    let add = |relations: &mut HashMap<usize, Relation>, i: usize, relation: Relation| {
        if citable(&i) {
            relations.entry(i).or_insert(relation);
        }
    };
    add(&mut relations, asked, Relation::Asked);

    // The subsections, at any depth.
    let mut family = vec![asked];
    let mut k = 0;
    while k < family.len() {
        let id = sections[family[k]].id;
        for (i, s) in sections.iter().enumerate() {
            if s.parent == Some(id) && !family.contains(&i) {
                family.push(i);
                add(&mut relations, i, Relation::Subsection);
            }
        }
        k += 1;
    }
    // The enclosing sections, up to but not including the top-level one,
    // whose links are a whole chapter's: a rule for §2.3.1 can hang off
    // §2.3 (RFC 6749 §3.2.1 names §2.3, not §2.3.1).
    let mut enclosing = Vec::new();
    let mut parent = sections[asked].parent.and_then(|p| index.get(&p).copied());
    while let Some(p) = parent {
        let grandparent = sections[p].parent.and_then(|g| index.get(&g).copied());
        if grandparent.is_none() {
            break;
        }
        enclosing.push(p);
        add(&mut relations, p, Relation::Enclosing);
        parent = grandparent;
    }

    // The sections whose links count: the asked one, its subsections and
    // its enclosing sections.
    let linked: Vec<usize> = family.iter().chain(&enclosing).copied().collect();
    let linked_set: HashSet<usize> = linked.iter().copied().collect();
    let linked_numbers: HashSet<&str> = linked
        .iter()
        .map(|&i| sections[i].number.as_str())
        .collect();

    // What they name.
    for &i in &linked {
        for number in section_references(&sections[i].text) {
            if let Some(&j) = by_number.get(number.as_str())
                && !linked_set.contains(&j)
            {
                add(&mut relations, j, Relation::Referenced);
            }
        }
    }
    for &i in std::iter::once(&asked).chain(&enclosing) {
        let Some(title) = sections[i].title.as_deref() else {
            continue;
        };
        for (j, s) in sections.iter().enumerate() {
            if let Some(other) = s.title.as_deref()
                && !linked_set.contains(&j)
                && other.split_whitespace().count() >= 2
                && holds_phrase(title, other)
                // A shared heading, like RFC 6749's three "Access Token
                // Request" sections, one per grant, is no reference.
                && !holds_phrase(other, title)
            {
                add(&mut relations, j, Relation::Referenced);
            }
        }
    }

    // What names them, and the enclosing section of a referring
    // subsection.
    for (j, s) in sections.iter().enumerate() {
        if linked_set.contains(&j) {
            continue;
        }
        let refers = section_references(&s.text)
            .iter()
            .any(|n| linked_numbers.contains(n.as_str()));
        if refers && citable(&j) {
            add(&mut relations, j, Relation::Referring);
            if let Some(&parent) = s.parent.as_ref().and_then(|p| index.get(p))
                && !linked_set.contains(&parent)
            {
                add(&mut relations, parent, Relation::Context);
            }
        }
    }
    relations
}

/// The normative statements of `section`: its sentences and rows, with
/// its steps' lines left to the steps, and its steps (every one with
/// `all_steps`, else those with a requirement keyword). `MUST`-level
/// sentences and rows come first, then the steps, then `SHOULD`-level.
fn statements_of(
    section: &Chunk,
    steps: &[Chunk],
    citation: &str,
    all_steps: bool,
) -> Vec<Requirement> {
    let own: Vec<&Chunk> = steps
        .iter()
        .filter(|s| s.parent == Some(section.id) && s.number.parse::<u32>().is_ok())
        .collect();
    let in_step = |line: usize| {
        let line = section.start_line + i64::try_from(line).unwrap_or(i64::MAX);
        own.iter()
            .any(|s| s.start_line <= line && line <= s.end_line)
    };
    let text: Vec<&str> = section
        .text
        .lines()
        .enumerate()
        .map(|(i, line)| if in_step(i) { "" } else { line })
        .collect();

    let mut ranked: Vec<(u8, Requirement)> = Vec::new();
    for statement in normative_statements(&text.join("\n")) {
        let mut keywords: Vec<String> = statement
            .keywords
            .iter()
            .map(|k| k.as_str().to_owned())
            .collect();
        if statement.prohibited {
            keywords.push("PROHIBITED".into());
        }
        let tier = if statement.level() == Level::Must {
            0
        } else {
            2
        };
        let kind = match statement.kind {
            StatementKind::Sentence => "sentence",
            StatementKind::Row => "row",
        };
        ranked.push((
            tier,
            Requirement {
                citation: citation.into(),
                kind: kind.into(),
                keywords,
                text: statement.text,
            },
        ));
    }
    for step in own {
        let keywords = requirement_keywords(&step.text);
        if !all_steps && normative_level(&keywords).is_none() {
            continue;
        }
        ranked.push((
            1,
            Requirement {
                citation: format!("{citation}/step-{}", step.number),
                kind: "step".into(),
                keywords: keywords.iter().map(|k| k.as_str().to_owned()).collect(),
                text: collapse(&step.text),
            },
        ));
    }
    // A stable sort keeps document order within a tier.
    ranked.sort_by_key(|(tier, _)| *tier);
    ranked.into_iter().map(|(_, r)| r).collect()
}

/// `Section 2.4`, `Sections 4.1 and 4.2`, `Section 4.1, 4.2 or 5`, and an
/// appendix's: `Section A.1`, `Appendix A`, `Appendix A.1`, `Appendices A
/// and B`. The numbers are the one group that matched.
///
/// A lone capital is an appendix only right after `Appendix`, or in a list
/// after `Appendices`: after `Section`, and after `Appendix B and`, a
/// capital may start a word (`Section 2 and A token`), so there an
/// appendix needs a number below it (`A.1`).
static SECTION_REFERENCE: LazyLock<Regex> = LazyLock::new(|| {
    let section = r"(?:\d+(?:\.\d+)*|[A-Z](?:\.\d+)+)";
    let appendix = r"[A-Z](?:\.\d+)*\b";
    let next = r"(?:\s*,\s*|\s*,?\s+(?:and|or)\s+)";
    Regex::new(&format!(
        r"\b(?:Sections?\s+({section}(?:{next}{section})*)|Appendix\s+({appendix})|Appendices\s+({appendix}(?:{next}{appendix})*))"
    ))
    .expect("a valid pattern")
});

/// A section or appendix number among those a [`SECTION_REFERENCE`] match
/// lists.
static NUMBER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:\d+(?:\.\d+)*|[A-Z](?:\.\d+)*)").expect("a valid pattern"));

/// A document named just before a reference: `RFC 7519`, `BCP 14`, `STD 68`.
static DOCUMENT_BEFORE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:RFC|BCP|STD)\s*\d+$").expect("a valid pattern"));

/// A document named just after a reference: `of [JWT]`, `in RFC 7519`,
/// `of OpenID Connect Core 1.0 [OpenID.Core]`, `of OAuth 2.0 (Hardt, D.,
/// …) [RFC6749]`, but not `of this specification`.
static DOCUMENT_AFTER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"^(?:of|in)\s+(?:\[|(?:RFC|BCP|STD)\s*\d|(?:[A-Z0-9][\w.\-]*\s+){0,5}[A-Z0-9][\w.\-]*\s*(?:\([^()]{0,300}\)\s*)?\[)",
    )
        .expect("a valid pattern")
});

/// The section numbers `text` names in its own document, an appendix's
/// among them (`A.1` for `Appendix A.1` or `Section A.1`). A reference into
/// another document is left out: one with a document right before it
/// (`[RFC3986] Section 3.4`, `[RFC6749], Section 4.1`, `[RFC2617]
/// (Section 2)`, `RFC 7519 Section 4`) or right after it (`Section 2 of
/// [JWT]`, `Section 7.1 in [RFC7519]`, `Section 3 of RFC 7519`, a title of
/// up to six words and an optional parenthesis before its `[tag]`).
fn section_references(text: &str) -> Vec<String> {
    let mut found = Vec::new();
    for captures in SECTION_REFERENCE.captures_iter(text) {
        let (Some(m), Some(numbers)) = (
            captures.get(0),
            (1..=3).find_map(|group| captures.get(group)),
        ) else {
            continue;
        };
        let before = text[..m.start()]
            .trim_end_matches(|c: char| c.is_whitespace() || matches!(c, ',' | '('));
        let after = text[m.end()..].trim_start();
        if before.ends_with(']')
            || DOCUMENT_BEFORE.is_match(before)
            || DOCUMENT_AFTER.is_match(after)
        {
            continue;
        }
        found.extend(
            NUMBER
                .find_iter(numbers.as_str())
                .map(|n| n.as_str().to_owned()),
        );
    }
    found
}

/// Whether `phrase` is a run of whole words in `text`.
fn holds_phrase(text: &str, phrase: &str) -> bool {
    let words: Vec<&str> = text.split_whitespace().collect();
    let want: Vec<&str> = phrase.split_whitespace().collect();
    !want.is_empty() && words.windows(want.len()).any(|w| w == want.as_slice())
}

/// `name` as a SQLite `GLOB` pattern that matches only itself.
fn glob_literal(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '*' | '?' | '[' => format!("[{c}]"),
            c => c.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use codecite_core::{ChunkRecord, DocumentRecord, Keyword, SourceRecord};

    use crate::SpecAliases;

    const LOGOUT: &str = "1060000000000000000000000000000000000000000000000000000000000106";
    const PINNED: &str = "logout-1_0@sha256:106000000000";
    const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

    fn chunk<'a>(
        kind: &'a str,
        number: &'a str,
        title: Option<&'a str>,
        parent: Option<usize>,
        start: u32,
        text: &'a str,
    ) -> ChunkRecord<'a> {
        let end = start + u32::try_from(text.lines().count()).unwrap() - 1;
        ChunkRecord {
            kind,
            start_line: start,
            end_line: end,
            text,
            number: Some(number),
            anchor: None,
            title,
            parent,
            strength: &[Keyword::Must],
            symbol: None,
            test: false,
        }
    }

    fn section<'a>(
        number: &'a str,
        title: &'a str,
        parent: Option<usize>,
        start: u32,
        text: &'a str,
    ) -> ChunkRecord<'a> {
        chunk("section", number, Some(title), parent, start, text)
    }

    fn step<'a>(number: &'a str, parent: usize, line: u32, text: &'a str) -> ChunkRecord<'a> {
        chunk("step", number, None, Some(parent), line, text)
    }

    /// A logout spec. §2.2 is the one asked about: it has two steps and a
    /// subsection, names §3, and has §2.1's title in its own; §4.1 names
    /// §2.2, and its parent §4 holds no rule; §2's reference is into
    /// another document; §5 is unrelated; the appendix's A.1 names §2.2.
    fn fixture() -> (Store, tempfile::TempDir) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.db");
        let mut store = Store::open_read_write(&path).unwrap();
        let app = store
            .upsert_source(&SourceRecord {
                name: "app",
                kind: "local",
                url: ".",
                revision: HEAD,
                is_current: true,
                obsoleted_by: None,
                updated_by: None,
                role_globs: None,
            })
            .unwrap();
        let code = DocumentRecord {
            path: "src/lib.rs",
            language: Some("rust"),
            content_hash: b"lib",
            size_bytes: 1,
            dirty: false,
            text: Some("fn a() {}\n"),
            chunks: Vec::new(),
        };
        store.write_document(app, &code).unwrap();
        let logout = store
            .upsert_source(&SourceRecord {
                name: "logout-1_0",
                kind: "document",
                url: "https://example.com",
                revision: LOGOUT,
                is_current: true,
                obsoleted_by: None,
                updated_by: None,
                role_globs: None,
            })
            .unwrap();
        let chunks = vec![
            section(
                "2",
                "Logout",
                None,
                10,
                "2. Logout\n\nThe OP SHOULD log out. See Section 2.2 of [Core].",
            ),
            section(
                "2.1",
                "Logout Token",
                Some(0),
                20,
                "2.1. Logout Token\n\nexp\nREQUIRED. Expiration time.\nsub\nOPTIONAL. Subject.\n\nA token MUST be signed.",
            ),
            section(
                "2.2",
                "Logout Token Validation",
                Some(0),
                30,
                "2.2. Logout Token Validation\n\nThe RP MUST validate the token as follows:\n1. Decrypt it. The RP SHOULD reject it otherwise.\n2. Validate the\n   signature.\n\nThe RP SHOULD log failures. It MUST NOT accept tokens but per Section 3.",
            ),
            step(
                "1",
                2,
                33,
                "1. Decrypt it. The RP SHOULD reject it otherwise.",
            ),
            step("2", 2, 34, "2. Validate the\n   signature."),
            section(
                "2.2.1",
                "Errors",
                Some(2),
                40,
                "2.2.1. Errors\n\nThe RP MUST return 400.",
            ),
            section(
                "3",
                "Endpoints",
                None,
                50,
                "3. Endpoints\n\nThe endpoint MUST use TLS.\n1. Connect.\n2. You MUST check the certificate.",
            ),
            step("1", 6, 53, "1. Connect."),
            step("2", 6, 54, "2. You MUST check the certificate."),
            section(
                "4",
                "Other",
                None,
                60,
                "4. Other\n\nNothing here MAY apply.",
            ),
            section(
                "4.1",
                "Use",
                Some(9),
                70,
                "4.1. Use\n\nAn RP MUST validate tokens as in Section 2.2.",
            ),
            section(
                "5",
                "Unrelated",
                None,
                80,
                "5. Unrelated\n\nA server MUST NOT do X.",
            ),
            section(
                "A.1",
                "Appendix",
                None,
                90,
                "A.1. Appendix\n\nIt MUST zigzag per Section 2.2.",
            ),
            section(
                "A.2",
                "More",
                None,
                95,
                "A.2. More\n\nIt MUST wobble as in Appendix A.1.",
            ),
            section(
                "B",
                "Samples",
                None,
                100,
                "Appendix B. Samples\n\nA sample MUST match Section A.1.",
            ),
        ];
        let doc = DocumentRecord {
            path: "logout-1_0",
            language: None,
            content_hash: b"logout",
            size_bytes: 1,
            dirty: false,
            text: None,
            chunks,
        };
        store.write_document(logout, &doc).unwrap();
        let aliases: SpecAliases = [("Logout", "logout-1_0")].into_iter().collect();
        store.set_aliases(aliases.iter()).unwrap();
        store.set_indexed_at(30).unwrap();
        drop(store);
        (Store::open_read_only(&path).unwrap(), dir)
    }

    fn summary(r: &Requirements) -> Vec<(String, String, Vec<String>)> {
        r.sections
            .iter()
            .map(|s| {
                (
                    s.citation.trim_start_matches(PINNED).to_owned(),
                    s.relation.clone(),
                    s.statements.iter().map(|st| st.text.clone()).collect(),
                )
            })
            .collect()
    }

    fn owned(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|t| (*t).to_owned()).collect()
    }

    #[test]
    fn a_section_with_its_subsections_and_the_sections_linked_to_it() {
        let (store, _dir) = fixture();
        let options = RequirementsOptions {
            related: true,
            ..Default::default()
        };
        let r = requirements(&store, "Logout §2.2 step 1", &options).unwrap();
        assert_eq!(r.citation, format!("{PINNED}#section-2.2"));
        assert_eq!(r.title.as_deref(), Some("Logout Token Validation"));
        assert!(!r.truncated);
        assert_eq!(
            summary(&r),
            [
                (
                    "#section-2.2".into(),
                    "asked".into(),
                    owned(&[
                        "The RP MUST validate the token as follows:",
                        "It MUST NOT accept tokens but per Section 3.",
                        "1. Decrypt it. The RP SHOULD reject it otherwise.",
                        "2. Validate the signature.",
                        "The RP SHOULD log failures.",
                    ])
                ),
                (
                    "#section-2.2.1".into(),
                    "subsection".into(),
                    owned(&["The RP MUST return 400."])
                ),
                (
                    "#section-2.1".into(),
                    "referenced".into(),
                    owned(&["exp: REQUIRED. Expiration time.", "A token MUST be signed."])
                ),
                (
                    "#section-3".into(),
                    "referenced".into(),
                    owned(&[
                        "The endpoint MUST use TLS.",
                        "2. You MUST check the certificate."
                    ])
                ),
                ("#section-4".into(), "context".into(), Vec::new()),
                (
                    "#section-4.1".into(),
                    "referring".into(),
                    owned(&["An RP MUST validate tokens as in Section 2.2."])
                ),
                (
                    "#section-A.1".into(),
                    "referring".into(),
                    owned(&["It MUST zigzag per Section 2.2."])
                ),
            ]
        );
        let asked = &r.sections[0].statements;
        assert_eq!(asked[0].kind, "sentence");
        assert_eq!(asked[0].citation, format!("{PINNED}#section-2.2"));
        assert_eq!(asked[0].keywords, ["MUST"]);
        assert_eq!(asked[2].kind, "step");
        assert_eq!(asked[2].citation, format!("{PINNED}#section-2.2/step-1"));
        assert_eq!(asked[2].keywords, ["SHOULD"]);
        assert_eq!(asked[3].keywords, Vec::<String>::new());
        assert_eq!(r.sections[2].statements[0].kind, "row");

        // The canonical citation and a URL-free written one agree.
        let canonical = requirements(&store, &format!("{PINNED}#section-2.2"), &options).unwrap();
        assert_eq!(canonical, r);
        let human = r.to_string();
        assert!(
            human.starts_with(&format!("{PINNED}#section-2.2 · Logout Token Validation")),
            "{human}"
        );
        assert!(
            human.contains("#section-2.1 · Logout Token (referenced)"),
            "{human}"
        );
        assert!(
            human.contains("  [REQUIRED] exp: REQUIRED. Expiration time."),
            "{human}"
        );
        // A blank line follows the header line.
        assert_eq!(human.lines().nth(1), Some(""), "{human}");
    }

    /// Without `related`, a section linked by a reference keeps its place
    /// and its count and loses its statements; the asked section, its
    /// subsections and its enclosing sections keep theirs.
    #[test]
    fn a_related_section_is_one_line_unless_asked_for() {
        let (store, _dir) = fixture();
        let short = requirements(&store, "Logout §2.2", &RequirementsOptions::default()).unwrap();
        let options = RequirementsOptions {
            related: true,
            ..Default::default()
        };
        let full = requirements(&store, "Logout §2.2", &options).unwrap();

        let counts = |r: &Requirements| -> Vec<(String, usize, usize)> {
            r.sections
                .iter()
                .map(|s| (s.relation.clone(), s.statement_count, s.statements.len()))
                .collect()
        };
        assert_eq!(
            counts(&short),
            [
                ("asked".to_owned(), 5, 5),
                ("subsection".to_owned(), 1, 1),
                ("referenced".to_owned(), 2, 0),
                ("referenced".to_owned(), 2, 0),
                ("context".to_owned(), 0, 0),
                ("referring".to_owned(), 1, 0),
                ("referring".to_owned(), 1, 0),
            ]
        );
        for (section, (_, count, listed)) in full.sections.iter().zip(counts(&full)) {
            assert_eq!(count, listed, "{}", section.citation);
        }
        assert_eq!(short.sections[..2], full.sections[..2]);

        let human = short.to_string();
        let tail: Vec<&str> = human
            .lines()
            .skip_while(|l| !l.starts_with("Related"))
            .collect();
        assert_eq!(
            tail,
            [
                "Related sections (--related prints their rules):".to_owned(),
                format!("{PINNED}#section-2.1 · Logout Token (referenced) · 2 rules"),
                format!("{PINNED}#section-3 · Endpoints (referenced) · 2 rules"),
                format!("{PINNED}#section-4 · Other (context) · 0 rules"),
                format!("{PINNED}#section-4.1 · Use (referring) · 1 rule"),
                format!("{PINNED}#section-A.1 · Appendix (referring) · 1 rule"),
            ],
            "{human}"
        );
        assert!(
            human.contains("  [MUST] The RP MUST return 400."),
            "{human}"
        );
        assert!(!human.contains("exp: REQUIRED"), "{human}");
        // The JSON says how many statements a short section has.
        let json = serde_json::to_value(&short).unwrap();
        assert_eq!(json["sections"][2]["statement_count"], 2);
        assert_eq!(json["sections"][2]["statements"], serde_json::json!([]));
        assert!(json.get("related").is_none(), "{json}");

        // An enclosing section is not a related one: asked about its
        // subsection, §2.2 keeps its statements.
        let nested =
            requirements(&store, "Logout §2.2.1", &RequirementsOptions::default()).unwrap();
        let enclosing = &nested.sections[1];
        assert_eq!(enclosing.relation, "enclosing");
        assert!(!enclosing.statements.is_empty());
        assert_eq!(enclosing.statement_count, enclosing.statements.len());
        let human = nested.to_string();
        assert!(
            human.contains(&format!(
                "{PINNED}#section-2.2 · Logout Token Validation (enclosing)\n  [MUST] "
            )),
            "{human}"
        );
        let related = human.split("Related sections").nth(1).unwrap();
        assert!(!related.contains("(enclosing)"), "{human}");

        // With them asked for, the form is the one it always was.
        let human = full.to_string();
        assert!(!human.contains("Related sections"), "{human}");
        assert!(!human.contains(" rules"), "{human}");
    }

    #[test]
    fn a_subsection_takes_in_its_enclosing_sections_links() {
        let (store, _dir) = fixture();
        let r = requirements(&store, "Logout §2.2.1", &RequirementsOptions::default()).unwrap();
        let relations: Vec<(String, String)> = summary(&r)
            .into_iter()
            .map(|(citation, relation, _)| (citation, relation))
            .collect();
        let want = [
            ("#section-2.2.1", "asked"),
            ("#section-2.2", "enclosing"),
            ("#section-2.1", "referenced"),
            ("#section-3", "referenced"),
            ("#section-4", "context"),
            ("#section-4.1", "referring"),
            ("#section-A.1", "referring"),
        ];
        let want: Vec<(String, String)> = want
            .iter()
            .map(|(c, r)| ((*c).to_owned(), (*r).to_owned()))
            .collect();
        assert_eq!(relations, want);
        // An enclosing section lists only its steps with a keyword.
        let enclosing = &r.sections[1].statements;
        assert!(enclosing.iter().any(|s| s.citation.ends_with("/step-1")));
        assert!(!enclosing.iter().any(|s| s.citation.ends_with("/step-2")));
    }

    #[test]
    fn a_topic_in_a_document_picks_the_section() {
        let (store, dir) = fixture();
        let options = RequirementsOptions::default();
        let r = requirements_on(&store, "decrypt signature", "Logout", &options).unwrap();
        assert_eq!(r.citation, format!("{PINNED}#section-2.2"));
        // By the document's own name, in any ASCII case.
        for document in ["logout-1_0", "Logout-1_0"] {
            let r = requirements_on(&store, "decrypt signature", document, &options).unwrap();
            assert_eq!(r.citation, format!("{PINNED}#section-2.2"), "{document}");
        }
        let err = requirements_on(&store, "zebra", "logout-1_0", &options).unwrap_err();
        assert_eq!(err.kind(), "no_section_on_topic");
        assert!(err.to_string().contains(PINNED), "{err}");
        // A corpus whose `max_results` is under the ten hits the lookup
        // reads still answers: nobody asked for ten, and they are read
        // whatever the cap.
        Store::open_read_write(&dir.path().join("demo.db"))
            .unwrap()
            .set_max_results(3)
            .unwrap();
        assert_eq!(store.max_results().unwrap(), 3);
        let r = requirements_on(&store, "decrypt signature", "Logout", &options).unwrap();
        assert_eq!(r.citation, format!("{PINNED}#section-2.2"));
        let err = requirements_on(&store, "decrypt", "Nope", &options).unwrap_err();
        assert_eq!(err.kind(), "unknown_source");
    }

    #[test]
    fn references_into_other_documents_are_not_sections_of_this_one() {
        let text = "See Section 2.4 and Sections 3, 4.1 or 5. Not [RFC6749], Section 4.1, \
            RFC 7519 Section 6, Section 7.1 in [RFC7519], [RFC2617] (Section 8), \
            Section 9 of [JWT], [RFC3986] Section 10, Section 11 of RFC 7519 \
            or BCP 14 Section 12, Section 14 of OAuth 2.0 (Hardt, D., Ed., \
            “The OAuth 2.0 Authorization Framework,” October 2012.) [RFC6749], \
            Section 15 of OpenID Connect Core 1.0 [OpenID.Core], \
            but Section 13 of this specification.";
        assert_eq!(section_references(text), ["2.4", "3", "4.1", "5", "13"]);
    }

    #[test]
    fn a_reference_to_an_appendix_is_read_as_one_to_a_section_is() {
        let text = "See Appendix A, Appendix B.2 and Appendices C and D.1, or Section E.1 \
            and Sections 3, F.2 or 4. Not Appendix G of [RFC6749], [RFC7519] Appendix H, \
            RFC 7519 Appendix I, Appendix J in RFC 7519, Section K.1 of [JWT], \
            [RFC6749], Appendix N.1, Appendix About, a Section L, A token, Appendix a \
            or Appendix 5, but Appendix M of this specification and Appendix P.";
        assert_eq!(
            section_references(text),
            ["A", "B.2", "C", "D.1", "E.1", "3", "F.2", "4", "M", "P"]
        );
        // A capital that only starts a word or a sentence is no appendix.
        let prose = "Section 2 and A token MUST match. Appendix B and C are examples. \
            Sections 3 and A.1 apply.";
        assert_eq!(section_references(prose), ["2", "B", "3", "A.1"]);
    }

    #[test]
    fn an_appendix_and_the_sections_linked_to_it() {
        let (store, _dir) = fixture();
        let options = RequirementsOptions::default();
        let relations = |r: &Requirements| -> Vec<(String, String)> {
            summary(r).into_iter().map(|(c, rel, _)| (c, rel)).collect()
        };
        let pairs = |want: &[(&str, &str)]| -> Vec<(String, String)> {
            want.iter()
                .map(|(c, r)| ((*c).to_owned(), (*r).to_owned()))
                .collect()
        };
        // A.1 names §2.2; A.2 names it as `Appendix A.1`, and Appendix B
        // as `Section A.1`.
        let r = requirements(&store, "Logout §A.1", &options).unwrap();
        assert_eq!(
            relations(&r),
            pairs(&[
                ("#section-A.1", "asked"),
                ("#section-2.2", "referenced"),
                ("#section-A.2", "referring"),
                ("#section-B", "referring"),
            ])
        );
        // The other way: what an appendix names in another appendix.
        let r = requirements(&store, "Logout Appendix B", &options).unwrap();
        assert_eq!(
            relations(&r),
            pairs(&[("#section-B", "asked"), ("#section-A.1", "referenced")])
        );
    }

    #[test]
    fn a_topic_skips_hits_in_an_appendix() {
        let (store, dir) = fixture();
        let options = RequirementsOptions::default();
        // Only the appendix holds "zigzag".
        let err = requirements_on(&store, "zigzag", "Logout", &options).unwrap_err();
        assert_eq!(err.kind(), "no_section_on_topic", "{err}");
        // The appendix ranks first for "zigzag token"; sections with "token" follow.
        let r = requirements_on(&store, "zigzag token", "Logout", &options).unwrap();
        assert!(r.citation.starts_with(PINNED), "{}", r.citation);
        // On a corpus capped at 1, the one hit the cap would keep is that
        // appendix; the lookup still reads its ten and finds the section.
        Store::open_read_write(&dir.path().join("demo.db"))
            .unwrap()
            .set_max_results(1)
            .unwrap();
        assert_eq!(store.max_results().unwrap(), 1);
        let capped = requirements_on(&store, "zigzag token", "Logout", &options).unwrap();
        assert_eq!(capped.citation, r.citation);
    }

    #[test]
    fn what_is_not_a_spec_section_is_an_error() {
        let (store, _dir) = fixture();
        let options = RequirementsOptions::default();
        let code = format!("app@{HEAD}:src/lib.rs#L1");
        let err = requirements(&store, &code, &options).unwrap_err();
        assert_eq!(err.kind(), "not_a_spec_citation");
        assert!(err.to_string().contains("requirements"), "{err}");
        for (citation, kind) in [
            ("Logout §9", "no_such_section"),
            ("hello", "not_a_citation"),
            ("RFC 1 §1", "unknown_source"),
        ] {
            let err = requirements(&store, citation, &options).unwrap_err();
            assert_eq!(err.kind(), kind, "{citation}");
        }
    }

    #[test]
    fn a_stale_index_is_refused_unless_allowed() {
        let (store, _dir) = fixture();
        rusqlite::Connection::open(store.path())
            .unwrap()
            .execute(
                "UPDATE meta SET value = '2000-01-01T00:00:00Z' WHERE key = 'indexed_at'",
                [],
            )
            .unwrap();
        let err = requirements(&store, "Logout §2.2", &RequirementsOptions::default()).unwrap_err();
        assert_eq!(err.kind(), "stale_index");
        let err = requirements_on(&store, "decrypt", "Logout", &RequirementsOptions::default())
            .unwrap_err();
        assert_eq!(err.kind(), "stale_index");
        let allowed = RequirementsOptions {
            allow_stale: true,
            ..Default::default()
        };
        assert!(requirements(&store, "Logout §2.2", &allowed).is_ok());
    }

    #[test]
    fn a_huge_section_is_cut_at_the_byte_budget() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("big.db");
        let mut store = Store::open_read_write(&path).unwrap();
        let id = store
            .upsert_source(&SourceRecord {
                name: "big",
                kind: "document",
                url: "https://example.com",
                revision: LOGOUT,
                is_current: true,
                obsoleted_by: None,
                updated_by: None,
                role_globs: None,
            })
            .unwrap();
        let mut text = String::from("1. Big\n");
        for i in 0..2000 {
            text.push_str(&format!(
                "\nRule {i}: the server MUST do this one thing well."
            ));
        }
        let doc = DocumentRecord {
            path: "big",
            language: None,
            content_hash: b"big",
            size_bytes: 1,
            dirty: false,
            text: None,
            chunks: vec![section("1", "Big", None, 1, &text)],
        };
        store.write_document(id, &doc).unwrap();
        store.set_indexed_at(30).unwrap();
        let r = requirements(
            &store,
            "big@sha256:106000000000#section-1",
            &RequirementsOptions::default(),
        )
        .unwrap();
        assert!(r.truncated);
        // The budget counts what is serialized, not only the text.
        let bytes = serde_json::to_string(&r.sections).unwrap().len();
        assert!(bytes <= MAX_READ_BYTES, "{bytes}");
        assert!(r.sections[0].statements.len() > 100);
    }
}
