//! Finding the citations written in a file: the canonical forms codecite
//! prints, and the Markdown links to a spec section that `cite` takes.
//! What is found is only a candidate; whether it resolves is `cite`'s job.

use std::sync::OnceLock;

use regex::Regex;

/// A citation as written in some text, and where.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WrittenCitation<'a> {
    /// The line it starts on, from 1.
    pub line: usize,
    /// The character it starts at on that line, from 1.
    pub column: usize,
    /// The citation as written.
    pub text: &'a str,
}

/// A canonical citation: a name (a repo may hold `/`), `@`, a commit with a
/// `:path` or `sha256:` and a 12-digit hash with an optional `:path`, and a
/// `#` fragment (`L10-L42`, `section-4.3/step-2` or a heading's anchor,
/// which may hold any letter or digit, `-`, `_`, `.` and `:`). Only a
/// `sha256:` pin may leave out the path, so a pip VCS pin such as
/// `git+https://github.com/o/r@0123abc#egg=pkg` is not taken for one. A path
/// runs to the `#`, so it may hold brackets and commas
/// (`app/(auth)/[id]/page.tsx`), but stops at whitespace, backticks, quotes,
/// `<`, `>` and `|`; `find_citations` also rejects one that runs into a
/// Markdown link's `](`.
const CANONICAL: &str = r#"[A-Za-z0-9][A-Za-z0-9._/-]*@(?:sha256:[0-9a-f]{12}(?::[^\s#`'"<>|]+)?|[0-9a-f]{7,64}:[^\s#`'"<>|]+)#[\p{Alphabetic}\p{N}_][\p{Alphabetic}\p{N}._:/-]*"#;

/// A Markdown link whose text cites a section with `§` and whose target is
/// a web URL with an anchor, as `cite` takes it.
const SPEC_LINK: &str = r"\[[^\[\]\n]*§[^\[\]\n]*\]\(https?://[^\s()]+#[^\s()]+\)";

fn pattern() -> &'static Regex {
    static PATTERN: OnceLock<Regex> = OnceLock::new();
    PATTERN.get_or_init(|| {
        Regex::new(&format!("{SPEC_LINK}|{CANONICAL}")).expect("the citation pattern compiles")
    })
}

/// Every citation written in `text`, in order: each canonical citation
/// (`repo@sha:path#L10-L42`, `doc@sha256:<12 hex>#L3-L9`, an anchor such
/// as `repo@sha:README.md#install`, `doc@sha256:<12 hex>#section-4.3`), and
/// each Markdown link whose text holds `§` and whose target is a URL with an
/// anchor. A commit pin is found only with its `:path`, and a match whose
/// path runs into a Markdown link's `](` is dropped, the search going on
/// from the link's target. Trailing dots and colons, which end a sentence
/// rather than a citation, are left out. A leading byte-order mark is not counted in a
/// column. Written spec forms in running text, such as `RFC 9449 §4.3`,
/// are not found.
pub fn find_citations(text: &str) -> Vec<WrittenCitation<'_>> {
    let mut found = Vec::new();
    // A byte-order mark is no character of the first line.
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    for (index, line) in text.lines().enumerate() {
        let mut at = 0;
        while let Some(m) = pattern().find_at(line, at) {
            // A spec link starts with `[`; a canonical citation never does.
            // In a canonical one the name, pin and path end at the first
            // `#`. A path that runs into a link's `](` was a link's text,
            // not a citation: look again from the link's target, which may
            // hold one.
            if !m.as_str().starts_with('[') {
                let before_fragment = &m.as_str()[..m.as_str().find('#').unwrap_or(m.len())];
                if let Some(link) = before_fragment.find("](") {
                    at = m.start() + link + 2;
                    continue;
                }
            }
            let written = m.as_str().trim_end_matches(['.', ':']);
            found.push(WrittenCitation {
                line: index + 1,
                column: line[..m.start()].chars().count() + 1,
                text: written,
            });
            at = m.end();
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

    fn texts(text: &str) -> Vec<&str> {
        find_citations(text).into_iter().map(|c| c.text).collect()
    }

    #[test]
    fn finds_every_canonical_form() {
        let code = format!("github.com/panva/openid-client@{SHA}:lib/client.js#L412-L455");
        let lines = "notes@sha256:1a2b3c4d5e6f#L3-L9";
        let section = "rfc9449@sha256:2d8657f07291#section-4.3";
        let step = "openid-connect-core-1_0@sha256:4d016752a645#section-3.1.3.7/step-13";
        let anchor = "app@0123456:docs/setup.md#install";
        let doc_anchor = "notes@sha256:1a2b3c4d5e6f#getting-started";
        let text = format!("{code}\n{lines} and {section}\n{step}\n{anchor} {doc_anchor}\n");
        assert_eq!(
            texts(&text),
            [&*code, lines, section, step, anchor, doc_anchor]
        );
    }

    #[test]
    fn finds_spec_links_whose_text_cites_a_section() {
        let link = "[OIDC Core §3.1.3.7](https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation)";
        let text = format!(
            "See {link}, and [the docs](https://example.com/page#top) or [§2](https://x.org/a)."
        );
        assert_eq!(texts(&text), [link]);
    }

    #[test]
    fn delimiters_and_sentence_ends_are_left_out() {
        let c = "app@0123456:src/lib.rs#L10-L20";
        for text in [
            format!("`{c}`"),
            format!("({c})"),
            format!("[{c}]"),
            format!("\"{c}\","),
            format!("'{c}';"),
            format!("<{c}>"),
            format!("**{c}**"),
            format!("{c}:"),
            format!("see {c}."),
            format!("// {c}"),
            format!("# {c}"),
        ] {
            assert_eq!(texts(&text), [c], "{text}");
        }
        assert_eq!(
            texts("rfc9449@sha256:2d8657f07291#section-4.3."),
            ["rfc9449@sha256:2d8657f07291#section-4.3"]
        );
    }

    #[test]
    fn anchors_and_paths_take_what_citations_allow() {
        for c in [
            "app@0123456:README.md#fig:1",
            "app@0123456:README.md#install-über",
            "app@0123456:README.md#über-uns",
            "app@0123456:README.md#_top",
            "app@0123456:app/(auth)/[id]/page.tsx#L1-L4",
            "app@0123456:src/a,b;{c}.rs#L2",
        ] {
            assert_eq!(texts(&format!("see ({c}).")), [c], "{c}");
        }
    }

    #[test]
    fn lines_and_columns_count_from_one_in_characters() {
        let text = "first\n§ é app@0123456:a.rs#L1 and b@abcdef0:b.rs#L2\n";
        let found = find_citations(text);
        assert_eq!(
            found,
            [
                WrittenCitation {
                    line: 2,
                    column: 5,
                    text: "app@0123456:a.rs#L1",
                },
                WrittenCitation {
                    line: 2,
                    column: 29,
                    text: "b@abcdef0:b.rs#L2",
                },
            ]
        );
    }

    #[test]
    fn a_byte_order_mark_is_not_a_column() {
        let found = find_citations("\u{feff}app@0123456:a.rs#L1\n");
        assert_eq!(
            found,
            [WrittenCitation {
                line: 1,
                column: 1,
                text: "app@0123456:a.rs#L1",
            }]
        );
    }

    #[test]
    fn text_that_only_looks_close_is_not_found() {
        for text in [
            "mail me@example.com#top",
            "git@github.com:owner/repo.git",
            "app@0123456:src/lib.rs",
            "app@012345:src/lib.rs#L1",
            "app@0123456789ABCDEF:a.rs#L1",
            "rfc9449@sha256:2d86#section-4",
            "RFC 9449 §4.3",
            "@0123456:a.rs#L1",
            "pkg @ git+https://github.com/o/r@0123abc#egg=pkg",
            "github.com/o/r@0123abc#egg",
            "app@0123456#install",
            "[app@0123456:README.md](https://github.com/o/r/blob/main/README.md#install)",
        ] {
            assert_eq!(texts(text), Vec::<&str>::new(), "{text}");
        }
    }

    #[test]
    fn a_sha256_pin_may_leave_out_the_path() {
        assert_eq!(
            texts("notes@sha256:1a2b3c4d5e6f#L3-L9"),
            ["notes@sha256:1a2b3c4d5e6f#L3-L9"]
        );
        assert_eq!(texts("app@0123456#L1"), Vec::<&str>::new());
    }

    #[test]
    fn a_citation_in_a_link_target_is_found() {
        assert_eq!(
            find_citations("[app@0123456:README.md](b@abcdef0:b.rs#L2)"),
            [WrittenCitation {
                line: 1,
                column: 25,
                text: "b@abcdef0:b.rs#L2",
            }]
        );
        assert_eq!(
            texts("[app@0123456:a.rs#L1](https://x.org/a#top)"),
            ["app@0123456:a.rs#L1"]
        );
    }
}
