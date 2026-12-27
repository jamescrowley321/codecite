//! Normative statements: the sentences and claim or parameter table rows
//! of a spec section that require something, found in its stored text.

use crate::requirement_keywords;
use codecite_core::Keyword;

/// How strongly a statement requires something.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    /// `MUST`, `MUST NOT`, `REQUIRED`, `SHALL`, `SHALL NOT`, or a
    /// `PROHIBITED` table row.
    Must,
    /// `SHOULD`, `SHOULD NOT`, `RECOMMENDED` or `NOT RECOMMENDED`, which
    /// BCP 14 defines as `SHOULD` and `SHOULD NOT`.
    Should,
}

/// The strongest level among `keywords`, or `None` when they only permit
/// (`MAY`, `OPTIONAL`) or there are none.
pub fn normative_level(keywords: &[Keyword]) -> Option<Level> {
    use Keyword::*;
    let must = |k: &Keyword| matches!(k, Must | MustNot | Required | Shall | ShallNot);
    let should = |k: &Keyword| matches!(k, Should | ShouldNot | Recommended | NotRecommended);
    if keywords.iter().any(must) {
        Some(Level::Must)
    } else if keywords.iter().any(should) {
        Some(Level::Should)
    } else {
        None
    }
}

/// What a statement is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StatementKind {
    /// A sentence of running text.
    Sentence,
    /// A row of a claim or parameter list: a term and the value that says
    /// whether it is `REQUIRED`, `OPTIONAL` or `PROHIBITED`, or a term and
    /// one sentence of its definition or table row.
    Row,
}

/// One normative statement of a spec section's text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormativeStatement {
    /// A sentence or a table row.
    pub kind: StatementKind,
    /// The line of the text, counting from 0, where the statement's
    /// paragraph or row starts.
    pub line: usize,
    /// Its requirement keywords, in [`Keyword`] order.
    pub keywords: Vec<Keyword>,
    /// Whether it is a row whose value starts `PROHIBITED`, a word BCP 14
    /// doesn't define but claim lists use for `MUST NOT be present`.
    pub prohibited: bool,
    /// The statement, with each run of whitespace one space. A row is
    /// `term: value`, as in `exp: REQUIRED. Expiration time, …` (a term's
    /// own closing `:` is not doubled), or
    /// `term: sentence` for a sentence of a longer definition or of a
    /// table row.
    pub text: String,
}

impl NormativeStatement {
    /// How strongly it requires: always `Some` for a statement
    /// [`normative_statements`] returns.
    pub fn level(&self) -> Level {
        if self.prohibited {
            return Level::Must;
        }
        normative_level(&self.keywords).unwrap_or(Level::Should)
    }
}

/// The normative statements of a spec section's stored text, in order:
/// every sentence with a `MUST`-level or `SHOULD`-level keyword (see
/// [`Level`]), and every claim or parameter row whose value starts
/// `REQUIRED` or `PROHIBITED` or holds such a keyword.
///
/// The text is split into paragraphs at blank lines, but for a page break
/// inside a sentence in the older RFC layout (the same indent either side,
/// no sentence end before and a lowercase word after). Consecutive indented
/// lines are one wrapped paragraph, as in the older RFC layout; an
/// unindented line is a paragraph of its own, as in the OpenID and xml2rfc
/// v3 layouts, which render a paragraph per line; so is each of two list
/// items (`- `, `3. `, `a. ` then `b. `) at one indent. A row is a one-word term
/// line followed by a line starting `REQUIRED.`, `OPTIONAL.`,
/// `RECOMMENDED.`, `NOT RECOMMENDED.` or `PROHIBITED.`, indented at least
/// as deep; the value runs on over lines indented as deep as it and deeper
/// than the term. A definition whose value starts with none of those is
/// a name-like term line followed by a deeper line that starts no
/// definition of its own and no list: each normative
/// sentence of the value, over its paragraphs up to the next term or
/// list (an item at the value's indent after a blank line or a sentence's
/// end), is a
/// row `term: sentence`. So is each of a table row (`term | cell | cell`),
/// or the whole row when a cell starts with one of those words. A
/// sentence ends at `.`, `?` or `!` before whitespace and
/// an uppercase letter, digit, quote or bracket, but not after an initial
/// (`C.`) or `e.g.`, `i.e.`, `etc.`, `cf.`, `Ed.` or `vs.`.
///
/// It needs only the text, so a caller can blank lines it handles itself,
/// such as a section's steps, and keep the line numbers.
pub fn normative_statements(text: &str) -> Vec<NormativeStatement> {
    let lines: Vec<&str> = text.lines().collect();
    let blank = |i: usize| lines[i].trim().is_empty();
    let indent = |i: usize| lines[i].len() - lines[i].trim_start().len();
    let starts_row = |i: usize| {
        i + 1 < lines.len()
            && is_term(lines[i])
            && row_lead(lines[i + 1]).is_some()
            && indent(i + 1) >= indent(i)
    };
    let hangs_a_value = |i: usize| {
        i + 1 < lines.len() && is_name(lines[i]) && !blank(i + 1) && indent(i + 1) > indent(i)
    };
    // A term whose value opens with a term of its own is a heading over
    // nested definitions: each of those carries its own term.
    // So is one whose value opens with a list: the term names the list,
    // and no item of it.
    let starts_definition = |i: usize| {
        hangs_a_value(i)
            && !starts_row(i + 1)
            && !hangs_a_value(i + 1)
            && !starts_a_list(lines[i + 1])
    };
    let starts_entry = |i: usize| starts_row(i) || starts_definition(i);
    let mut found = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        if blank(i) {
            i += 1;
            continue;
        }
        let start = i;
        if !starts_row(i) && starts_definition(i) {
            let term = term_of(lines[i]);
            let value_indent = indent(i + 1);
            let mut paragraphs = vec![vec![lines[i + 1]]];
            i += 2;
            loop {
                // A list under the definition ends it: an item at the
                // value's indent, after a blank line or a sentence's end.
                // A wrapped line that starts `7. ` or `- ` goes on.
                let starts_list = |i: usize| {
                    indent(i) == value_indent
                        && starts_a_list(lines[i])
                        && (blank(i - 1) || lines[i - 1].trim_end().ends_with(['.', ':', '?', '!']))
                };
                let inside = |i: usize| {
                    i < lines.len()
                        && !blank(i)
                        && indent(i) >= value_indent
                        && !starts_entry(i)
                        && !starts_list(i)
                };
                if inside(i) {
                    paragraphs
                        .last_mut()
                        .expect("the value's first paragraph")
                        .push(lines[i]);
                    i += 1;
                } else if i < lines.len() && blank(i) && inside(i + 1) {
                    if !page_break(&lines, i - 1, i + 1) {
                        paragraphs.push(Vec::new());
                    }
                    i += 1;
                } else {
                    break;
                }
            }
            for paragraph in paragraphs {
                for sentence in sentences(&collapse(&paragraph.join(" "))) {
                    let keywords = requirement_keywords(sentence);
                    if normative_level(&keywords).is_some() {
                        found.push(NormativeStatement {
                            kind: StatementKind::Row,
                            line: start,
                            keywords,
                            prohibited: false,
                            text: format!("{term}: {sentence}"),
                        });
                    }
                }
            }
            continue;
        }
        if let Some((term, cells)) = table_row(lines[i]) {
            i += 1;
            let lead = cells.iter().find_map(|cell| row_lead(cell));
            let texts: Vec<String> = if lead.is_some() {
                vec![collapse(&cells.join(" | "))]
            } else {
                cells
                    .iter()
                    .flat_map(|cell| {
                        sentences(&collapse(cell))
                            .into_iter()
                            .map(str::to_owned)
                            .collect::<Vec<_>>()
                    })
                    .collect()
            };
            for text in texts {
                let keywords = requirement_keywords(&text);
                let prohibited = lead == Some("PROHIBITED");
                if prohibited || lead == Some("REQUIRED") || normative_level(&keywords).is_some() {
                    found.push(NormativeStatement {
                        kind: StatementKind::Row,
                        line: start,
                        keywords,
                        prohibited,
                        text: format!("{term}: {text}"),
                    });
                }
            }
            continue;
        }
        if starts_row(i) {
            let term = term_of(lines[i]);
            let value_indent = indent(i + 1);
            let lead = row_lead(lines[i + 1]);
            let mut value = vec![lines[i + 1]];
            i += 2;
            while i < lines.len()
                && !blank(i)
                && indent(i) >= value_indent
                && indent(i) > indent(start)
                && !starts_entry(i)
            {
                value.push(lines[i]);
                i += 1;
            }
            let text = format!("{term}: {}", collapse(&value.join(" ")));
            let keywords = requirement_keywords(&text);
            let prohibited = lead == Some("PROHIBITED");
            if prohibited || lead == Some("REQUIRED") || normative_level(&keywords).is_some() {
                found.push(NormativeStatement {
                    kind: StatementKind::Row,
                    line: start,
                    keywords,
                    prohibited,
                    text,
                });
            }
            continue;
        }
        let mut paragraph = vec![lines[i]];
        i += 1;
        if indent(start) > 0 {
            loop {
                if i < lines.len()
                    && !blank(i)
                    && indent(i) > 0
                    && !starts_entry(i)
                    && table_row(lines[i]).is_none()
                    && !next_item(lines[start], lines[i])
                {
                    paragraph.push(lines[i]);
                    i += 1;
                } else if i + 1 < lines.len() && blank(i) && page_break(&lines, i - 1, i + 1) {
                    i += 1;
                } else {
                    break;
                }
            }
        }
        for sentence in sentences(&collapse(&paragraph.join(" "))) {
            let keywords = requirement_keywords(sentence);
            if normative_level(&keywords).is_some() {
                found.push(NormativeStatement {
                    kind: StatementKind::Sentence,
                    line: start,
                    keywords,
                    prohibited: false,
                    text: sentence.to_owned(),
                });
            }
        }
    }
    found
}

/// Whether the blank line between `lines[before]` and `lines[after]` is a
/// page break inside a sentence, which the older RFC layout leaves where a
/// page's footer and the next one's header were: the same indent on both
/// sides, no sentence end before it and a lowercase word after.
fn page_break(lines: &[&str], before: usize, after: usize) -> bool {
    let indent = |l: &str| l.len() - l.trim_start().len();
    let (prev, next) = (lines[before], lines[after]);
    indent(prev) > 0
        && indent(prev) == indent(next)
        && !prev.trim_end().ends_with(['.', ':', '?', '!'])
        && next.trim_start().starts_with(char::is_lowercase)
}

/// The words a row's value starts with, longest first.
const ROW_LEADS: [&str; 5] = [
    "NOT RECOMMENDED",
    "RECOMMENDED",
    "REQUIRED",
    "OPTIONAL",
    "PROHIBITED",
];

/// Which of [`ROW_LEADS`] `line` starts with, followed by `.`, `,`, `;`
/// or nothing.
fn row_lead(line: &str) -> Option<&'static str> {
    let line = line.trim();
    ROW_LEADS.into_iter().find(|lead| {
        line.strip_prefix(lead)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(['.', ',', ';']))
    })
}

/// Whether `line` can be a row's term: one word of at most 80 bytes.
fn is_term(line: &str) -> bool {
    let term = line.trim();
    !term.is_empty() && term.len() <= 80 && !term.contains(char::is_whitespace)
}

/// A list item's label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Label {
    /// `- `.
    Dash,
    /// `3. `.
    Number,
    /// `a. ` or `A. `, as an `<ol type="a">` numbers its items.
    Letter(u8),
}

/// The label `line` starts with, if any.
fn label(line: &str) -> Option<Label> {
    let line = line.trim_start();
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if line.starts_with("- ") {
        Some(Label::Dash)
    } else if digits > 0 && line[digits..].starts_with(". ") {
        Some(Label::Number)
    } else {
        match line.as_bytes() {
            [letter, b'.', b' ', ..] if letter.is_ascii_alphabetic() => {
                Some(Label::Letter(*letter))
            }
            _ => None,
        }
    }
}

/// Whether `line` is the list item after the one `first` starts: both
/// start with a label, `- `, `3. ` or `b. `, at one indent. A wrapped
/// item's other lines are indented past its label. A lettered item
/// follows the letter before it, so an initial that starts a line (`J.
/// Smith`) is no item.
fn next_item(first: &str, line: &str) -> bool {
    let indent = |l: &str| l.len() - l.trim_start().len();
    let follows = match (label(first), label(line)) {
        (Some(Label::Dash), Some(Label::Dash)) | (Some(Label::Number), Some(Label::Number)) => true,
        (Some(Label::Letter(a)), Some(Label::Letter(b))) => a + 1 == b,
        _ => false,
    };
    indent(first) == indent(line) && follows
}

/// Whether `line` can be a list's first item: `- `, a number, or the
/// letter a list starts at, `a. ` or `A. `.
fn starts_a_list(line: &str) -> bool {
    matches!(
        label(line),
        Some(Label::Dash | Label::Number | Label::Letter(b'a' | b'A'))
    )
}

/// Whether `line` can be the term of a definition whose value doesn't
/// start with one of [`ROW_LEADS`]: one word that starts and ends like a
/// name (`auth_time`, `"alg"`, or `alg:` as an xml2rfc v3 page writes a
/// term), so a brace of an example is none.
fn is_name(line: &str) -> bool {
    let term = term_of(line);
    let edge = |c: char| c.is_alphanumeric() || matches!(c, '_' | '"' | '\'');
    is_term(line) && term.starts_with(edge) && term.ends_with(edge)
}

/// A term line's term: without the `:` an xml2rfc v3 page ends it with.
fn term_of(line: &str) -> &str {
    let term = line.trim();
    term.strip_suffix(':').unwrap_or(term)
}

/// The term and the other cells of a table row as a spec page's text
/// writes it, `sub | string | Subject Identifier`: cells apart by ` | `,
/// the first a name. A line of an older RFC's drawn table starts with `|`
/// or `+` and is none.
fn table_row(line: &str) -> Option<(&str, Vec<&str>)> {
    let line = line.trim();
    if line.starts_with(['|', '+']) {
        return None;
    }
    let line = line.strip_suffix(" |").unwrap_or(line);
    let mut cells = line.split(" | ");
    let term = cells.next()?;
    let rest: Vec<&str> = cells.collect();
    (is_name(term) && !rest.is_empty()).then_some((term_of(term), rest))
}

/// `text` with each run of whitespace one space, and none at the ends.
pub(crate) fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Words that end in `.` without ending a sentence.
const ABBREVIATIONS: [&str; 6] = ["e.g", "i.e", "etc", "cf", "Ed", "vs"];

/// The sentences of one paragraph, whitespace already collapsed.
fn sentences(text: &str) -> Vec<&str> {
    let mut found = Vec::new();
    let mut start = 0;
    let bytes = text.as_bytes();
    for (i, c) in text.char_indices() {
        if !matches!(c, '.' | '?' | '!') || bytes.get(i + 1) != Some(&b' ') {
            continue;
        }
        let next = text[i + 2..].chars().next();
        let opens = next.is_some_and(|n| {
            n.is_uppercase()
                || n.is_ascii_digit()
                || matches!(n, '"' | '\'' | '“' | '‘' | '[' | '(')
        });
        if !opens || (c == '.' && !ends_sentence(&text[start..i])) {
            continue;
        }
        found.push(&text[start..=i]);
        start = i + 2;
    }
    if start < text.len() {
        found.push(&text[start..]);
    }
    found
}

/// Whether a `.` after `before` ends a sentence: not after an initial or
/// one of [`ABBREVIATIONS`].
fn ends_sentence(before: &str) -> bool {
    let word = before
        .rsplit(' ')
        .next()
        .unwrap_or_default()
        .trim_start_matches(|c: char| !c.is_alphanumeric());
    let initial = word.chars().count() == 1 && word.chars().all(char::is_uppercase);
    !initial && !ABBREVIATIONS.contains(&word)
}

#[cfg(test)]
mod tests {
    use super::*;
    use codecite_core::Keyword;

    /// Back-Channel Logout 1.0 §2.4 as the OpenID layout renders it,
    /// abridged: one line per paragraph and per definition term and value.
    const LOGOUT_TOKEN: &str = "2.4. Logout Token

OPs send a JWT similar to an ID Token to RPs called a Logout Token to request that they log out. ID Tokens are defined in Section 2 of [OpenID.Core] (Sakimura, N., Bradley, J., Jones, M., de Medeiros, B., and C. Mortimore, “OpenID Connect Core 1.0,” December 2023.).

The following Claims are used within the Logout Token:

sub
OPTIONAL. Subject Identifier, as specified in Section 2 of [OpenID.Core].
exp
REQUIRED. Expiration time, as specified in Section 2 of [OpenID.Core] (Sakimura, N., Bradley, J., Jones, M., de Medeiros, B., and C. Mortimore, “OpenID Connect Core 1.0,” December 2023.).
events
REQUIRED. Claim whose value is a JSON object containing the member name http://schemas.openid.net/event/backchannel-logout. This declares that the JWT is a Logout Token. The corresponding member value MUST be a JSON object and SHOULD be the empty JSON object {}.

A Logout Token MUST contain either a sub or a sid Claim, and MAY contain both. If a sid Claim is not present, the intent is that all sessions at the RP for the End-User identified by the iss and sub Claims be logged out.

The following Claim MUST NOT be used within the Logout Token:

nonce
PROHIBITED. A nonce Claim MUST NOT be present. Its use is prohibited to make a Logout Token syntactically invalid.

Logout Tokens MAY contain other Claims.";

    /// RFC 6749 §2.3 and §2.3.1 as the older RFC layout renders them:
    /// wrapped, indented text.
    const CLIENT_AUTH: &str = "2.3.1.  Client Password

   The authorization server MAY establish a client authentication method
   with public clients.  However, the authorization server MUST NOT rely
   on public client authentication for the purpose of identifying the
   client.

   client_id
         REQUIRED.  The client identifier issued to the client during
         the registration process described by Section 2.2.

   client_secret
         REQUIRED.  The client secret.  The client MAY omit the
         parameter if the client secret is an empty string.

   The client MUST NOT use more than one authentication method in each
   request.  The parameters can only be transmitted in the request-body
   and MUST NOT be included in the request URI (e.g., in a query string).";

    fn texts(statements: &[NormativeStatement]) -> Vec<&str> {
        statements.iter().map(|s| s.text.as_str()).collect()
    }

    #[test]
    fn the_rows_of_a_claim_list_that_require_or_prohibit() {
        let found = normative_statements(LOGOUT_TOKEN);
        let rows: Vec<&NormativeStatement> = found
            .iter()
            .filter(|s| s.kind == StatementKind::Row)
            .collect();
        assert_eq!(rows.len(), 3, "{:#?}", texts(&found));
        assert!(rows[0].text.starts_with("exp: REQUIRED. Expiration time"));
        assert!(
            rows[0].text.ends_with("December 2023.)."),
            "{}",
            rows[0].text
        );
        assert_eq!(rows[0].line, 8);
        assert_eq!(rows[0].keywords, [Keyword::Required]);
        assert_eq!(rows[0].level(), Level::Must);
        assert!(
            rows[1]
                .text
                .starts_with("events: REQUIRED. Claim whose value")
        );
        assert!(rows[1].text.contains("MUST be a JSON object"));
        assert_eq!(
            rows[1].keywords,
            [Keyword::Must, Keyword::Required, Keyword::Should]
        );
        assert!(
            rows[2]
                .text
                .starts_with("nonce: PROHIBITED. A nonce Claim MUST NOT")
        );
        assert!(rows[2].prohibited);
        assert!(!texts(&found).iter().any(|t| t.starts_with("sub:")));
    }

    #[test]
    fn the_sentences_that_require_but_not_those_that_permit() {
        let found = normative_statements(LOGOUT_TOKEN);
        let sentences: Vec<&str> = found
            .iter()
            .filter(|s| s.kind == StatementKind::Sentence)
            .map(|s| s.text.as_str())
            .collect();
        assert_eq!(
            sentences,
            [
                "A Logout Token MUST contain either a sub or a sid Claim, and MAY contain both.",
                "The following Claim MUST NOT be used within the Logout Token:",
            ]
        );
    }

    #[test]
    fn wrapped_text_is_one_sentence_and_indented_rows_continue() {
        let found = normative_statements(CLIENT_AUTH);
        assert_eq!(
            texts(&found),
            [
                "However, the authorization server MUST NOT rely on public client authentication for the purpose of identifying the client.",
                "client_id: REQUIRED. The client identifier issued to the client during the registration process described by Section 2.2.",
                "client_secret: REQUIRED. The client secret. The client MAY omit the parameter if the client secret is an empty string.",
                "The client MUST NOT use more than one authentication method in each request.",
                "The parameters can only be transmitted in the request-body and MUST NOT be included in the request URI (e.g., in a query string).",
            ]
        );
        assert_eq!(found[0].line, 2);
        assert_eq!(found[1].line, 7);
        assert_eq!(found[2].line, 11);
        assert_eq!(found[3].line, 15);
        assert_eq!(found[4].line, 15);
    }

    fn rows(text: &str) -> Vec<(StatementKind, String)> {
        normative_statements(text)
            .into_iter()
            .map(|s| (s.kind, s.text))
            .collect()
    }

    /// OpenID Connect Core 1.0 §2 as the OpenID layout renders it,
    /// abridged: each definition indented under its term.
    #[test]
    fn a_definition_that_starts_with_no_keyword_keeps_its_term() {
        let text = "2. ID Token\n\n\
            iat\n    REQUIRED. Time at which the JWT was issued.\n\
            auth_time\n    Time when the End-User authentication occurred. When a max_age \
            request is made, then this Claim is REQUIRED; otherwise, its inclusion is OPTIONAL.\n\
            nonce\n    String value. Clients MUST verify the nonce Claim Value.\n\n    \
            Authorization Servers SHOULD perform no other processing.\n\
            prompt\n    OPTIONAL. How to prompt. The values are:\n\n    \
            none\n        The Authorization Server MUST NOT display any pages.\n\
            Authentication Context\n    Text that MUST stay a sentence.\n\n\
            ID Tokens MUST be signed.\n\n  {\n   \"iss\": \"MUST\"\n  }\n";
        assert_eq!(
            rows(text),
            [
                (
                    StatementKind::Row,
                    "iat: REQUIRED. Time at which the JWT was issued.".to_owned()
                ),
                (
                    StatementKind::Row,
                    "auth_time: When a max_age request is made, then this Claim is REQUIRED; \
                     otherwise, its inclusion is OPTIONAL."
                        .to_owned()
                ),
                (
                    StatementKind::Row,
                    "nonce: Clients MUST verify the nonce Claim Value.".to_owned()
                ),
                (
                    StatementKind::Row,
                    "nonce: Authorization Servers SHOULD perform no other processing.".to_owned()
                ),
                (
                    StatementKind::Row,
                    "none: The Authorization Server MUST NOT display any pages.".to_owned()
                ),
                (
                    StatementKind::Sentence,
                    "Text that MUST stay a sentence.".to_owned()
                ),
                (
                    StatementKind::Sentence,
                    "ID Tokens MUST be signed.".to_owned()
                ),
                (StatementKind::Sentence, "{ \"iss\": \"MUST\" }".to_owned()),
            ]
        );
        let found = normative_statements(text);
        assert_eq!(found[1].line, 4);
        assert_eq!(found[1].keywords, [Keyword::Required, Keyword::Optional]);
    }

    /// A definition whose value is a nested definition list, as
    /// `<dt>prompt</dt><dd><dl><dt>none</dt><dd>…` renders: each nested
    /// term has its own rule, and the outer term is in none of them.
    #[test]
    fn a_term_over_nested_definitions_is_not_their_term() {
        let text = "prompt\n    none\n        The Authorization Server MUST NOT display any \
            pages.\n    login\n        The Authorization Server SHOULD prompt.\n\
            display\n    page\n        REQUIRED. A full page.\n\n   \
            outer\n      inner\n         The server MUST answer.\n";
        assert_eq!(
            rows(text),
            [
                (
                    StatementKind::Row,
                    "none: The Authorization Server MUST NOT display any pages.".to_owned()
                ),
                (
                    StatementKind::Row,
                    "login: The Authorization Server SHOULD prompt.".to_owned()
                ),
                (
                    StatementKind::Row,
                    "page: REQUIRED. A full page.".to_owned()
                ),
                (
                    StatementKind::Row,
                    "inner: The server MUST answer.".to_owned()
                ),
            ]
        );
    }

    /// A definition whose value is a list, as `<dt>checks</dt><dd><ul>`
    /// renders: the term names the list, so no item carries it, the
    /// first no more than the others.
    #[test]
    fn a_term_over_a_list_is_no_items_term() {
        for label in [
            ["- ", "- ", "- "],
            ["1. ", "2. ", "3. "],
            ["a. ", "b. ", "c. "],
        ] {
            let text = format!(
                "checks\n    {}The RP MUST verify the issuer.\n    \
                 {}The RP MUST verify the audience.\n    {}The RP SHOULD log.\n",
                label[0], label[1], label[2]
            );
            let found = rows(&text);
            let kinds: Vec<StatementKind> = found.iter().map(|(kind, _)| *kind).collect();
            assert_eq!(kinds, [StatementKind::Sentence; 3], "{found:?}");
            assert!(
                found.iter().all(|(_, t)| !t.contains("checks")),
                "{found:?}"
            );
            assert!(
                found[1].1.ends_with("The RP MUST verify the audience."),
                "{found:?}"
            );
        }
    }

    /// RFC 7591 §2 and RFC 6750 §3.1 as the older RFC layout hangs a
    /// definition under its term, the first across a page break, and RFC
    /// 9449 §4.2 as an xml2rfc v3 page ends a term with a colon.
    #[test]
    fn a_hanging_definition_of_an_older_rfc_keeps_its_term() {
        let text = "   software_id\n      A unique identifier string.  The \"software_id\" SHOULD \
            remain the same across\n\n      multiple updates.\n\n   \
            invalid_request\n         The request is missing a required parameter.  The \
            resource server SHOULD\n         respond with the HTTP 400 status code.\n\n   \
            alg:\n      An identifier.  It MUST NOT be none.\n   \
            htm:\n      REQUIRED.  The method.\n\n   \
            {\n      This MUST stay a sentence.\n";
        assert_eq!(
            rows(text),
            [
                (
                    StatementKind::Row,
                    "software_id: The \"software_id\" SHOULD remain the same across multiple \
                     updates."
                        .to_owned()
                ),
                (
                    StatementKind::Row,
                    "invalid_request: The resource server SHOULD respond with the HTTP 400 \
                     status code."
                        .to_owned()
                ),
                (StatementKind::Row, "alg: It MUST NOT be none.".to_owned()),
                (StatementKind::Row, "htm: REQUIRED. The method.".to_owned()),
                (
                    StatementKind::Sentence,
                    "{ This MUST stay a sentence.".to_owned()
                ),
            ]
        );
    }

    /// OpenID Connect Core 1.0 §5.1's table as a spec page's text writes
    /// a row, and a table an older RFC draws.
    #[test]
    fn a_table_row_keeps_its_term() {
        let text = "Member | Type | Description\n\
            profile | string | URL of the End-User's profile page. The contents of this Web \
            page SHOULD be about the End-User.\n\
            client_id | REQUIRED | The client identifier.\n\
            alg: | It MUST NOT be none. |\n\
            | string | It MUST stay a sentence too.\n\
            Two words | string | It MUST stay a sentence.\n\n   \
            | drawn | MUST |\n";
        assert_eq!(
            rows(text),
            [
                (
                    StatementKind::Row,
                    "profile: The contents of this Web page SHOULD be about the End-User."
                        .to_owned()
                ),
                (
                    StatementKind::Row,
                    "client_id: REQUIRED | The client identifier.".to_owned()
                ),
                (StatementKind::Row, "alg: It MUST NOT be none.".to_owned()),
                (
                    StatementKind::Sentence,
                    "| string | It MUST stay a sentence too.".to_owned()
                ),
                (
                    StatementKind::Sentence,
                    "Two words | string | It MUST stay a sentence.".to_owned()
                ),
                (StatementKind::Sentence, "| drawn | MUST |".to_owned()),
            ]
        );
    }

    /// The items of a list inside a definition are indented with it, and
    /// each is still a paragraph of its own.
    #[test]
    fn list_items_at_one_indent_are_not_one_paragraph() {
        let text = "Metadata\n    The parameters MUST be:\n\n    \
            - mode: REQUIRED. One of poll, ping, or push.\n    \
            - endpoint: REQUIRED if the mode is ping.\n    \
            - alg: OPTIONAL. The algorithm.\n";
        assert_eq!(
            texts(&normative_statements(text)),
            [
                "Metadata: The parameters MUST be:",
                "- mode: REQUIRED.",
                "- endpoint: REQUIRED if the mode is ping."
            ]
        );
    }

    /// An `<ol type=\"a\">` inside a definition, and a lettered list of
    /// an older RFC: each item is a paragraph, and the definition ends
    /// at the list. A label is a sentence of its own with no keyword, so
    /// the statements start after it.
    #[test]
    fn lettered_items_are_not_one_paragraph() {
        let text = "Checks\n    The server MUST check:\n\n    \
            a. The proof MUST be signed.\n    \
            b. The key SHOULD be fresh.\n    \
            c. The nonce MUST match.\n\n   \
            a.  The client MUST send it, per\n       \
            J. Smith SHOULD agree.\n   \
            b.  The server MUST answer.\n";
        assert_eq!(
            texts(&normative_statements(text)),
            [
                "Checks: The server MUST check:",
                "The proof MUST be signed.",
                "The key SHOULD be fresh.",
                "The nonce MUST match.",
                "The client MUST send it, per J. Smith SHOULD agree.",
                "The server MUST answer.",
            ]
        );
        // An initial at a line's start is no item after `a.`'s.
        assert!(!next_item("   a.  One", "   J. Smith"));
        assert!(next_item("   A. One", "   B. Two"));
    }

    /// A hanging definition of an older RFC whose wrapped lines start
    /// like list items: they go on with the sentence, and the term with
    /// them. A list after the sentence's end does end the definition.
    #[test]
    fn a_wrapped_line_that_starts_like_an_item_stays_in_its_definition() {
        let text = "   max_age\n      The age allowed, as described in Section\n      \
            7.  The client MUST NOT send a value below\n      \
            - 1 here.  It SHOULD send one.\n      \
            1.  The first step MUST come.\n";
        assert_eq!(
            texts(&normative_statements(text)),
            [
                "max_age: The client MUST NOT send a value below - 1 here.",
                "max_age: It SHOULD send one.",
                "The first step MUST come.",
            ]
        );
    }

    #[test]
    fn initials_and_abbreviations_do_not_end_a_sentence() {
        let text = "See Jones, M., and C. Mortimore, e.g. Section 2. The RP MUST check it.";
        assert_eq!(
            texts(&normative_statements(text)),
            ["The RP MUST check it."]
        );
        let one = "A client, i.e. Ed. Smith, MUST send etc. More text.";
        assert_eq!(
            texts(&normative_statements(one)),
            ["A client, i.e. Ed. Smith, MUST send etc. More text."]
        );
    }

    #[test]
    fn a_page_break_inside_a_sentence_does_not_split_it() {
        // The older RFC layout leaves one blank line where a page ended.
        let text = "   The token denotes an identifier that MUST be\n\n   sent to the server.\n\n   Next paragraph MUST stand alone.\n\n   lowercase start, but SHOULD too.";
        assert_eq!(
            texts(&normative_statements(text)),
            [
                "The token denotes an identifier that MUST be sent to the server.",
                "Next paragraph MUST stand alone.",
                "lowercase start, but SHOULD too.",
            ]
        );
    }

    #[test]
    fn levels() {
        assert_eq!(normative_level(&[Keyword::May]), None);
        assert_eq!(normative_level(&[Keyword::Optional]), None);
        assert_eq!(
            normative_level(&[Keyword::Recommended]),
            Some(Level::Should)
        );
        assert_eq!(
            normative_level(&[Keyword::ShallNot, Keyword::Should]),
            Some(Level::Must)
        );
        assert!(normative_statements("").is_empty());
        assert!(normative_statements("\n\n").is_empty());
    }
}
