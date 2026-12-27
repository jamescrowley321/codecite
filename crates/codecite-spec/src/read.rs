//! Reading a spec citation as people write it: `RFC 9449 §4.3`,
//! `OIDC Core §3.1.3.7 step 13`, a spec URL, or a bare `§4.3`. Core reads
//! the canonical citations; this resolves a written one to a document
//! version and reads it through core's [`Store::read_section`].

use codecite_core::{
    AnchorCitation, Citation, CitationError, DocumentVersion, Error, ReadOptions, ReadResult,
    Result, SectionNumber, SpecTarget, Store,
};

use crate::written::{SpecAliases, SpecReference};

/// Reads the text `citation` points at.
///
/// `citation` is anything [`Store::read`] reads, or a spec citation as
/// people write it (`RFC 9449 §4.3`, `OIDC Core §3.1.3.7 step 13`, a spec
/// URL), with the corpus's document aliases. A spec citation that names no
/// version reads the current one, and one that names no document reads the
/// one current document that has its section and step. The result's
/// citation always names the pinned version.
///
/// Anything that does not resolve to exactly one span is a typed error,
/// most of them with candidates: never a guess, and never an empty
/// success. An index older than its maximum age is [`Error::StaleIndex`]
/// unless `options.allow_stale` is set.
pub fn read(store: &Store, citation: &str, options: &ReadOptions) -> Result<ReadResult> {
    let text = citation.trim();
    // A canonical citation is read by core first: a code path may hold `§`
    // or the word "section", which the written forms would claim.
    if text.parse::<Citation>().is_ok() || text.parse::<AnchorCitation>().is_ok() {
        return store.read(text, options);
    }
    // Core checks the index's age, then refuses the text; that refusal is
    // the answer when no written form claims it either.
    let refused = match store.read(text, options) {
        Err(err @ (Error::NotACitation { .. } | Error::BadCitation { .. })) => err,
        other => return other,
    };
    match parse_reference(store, text)? {
        Some(reference) => read_reference(store, text, &reference, options),
        None => Err(refused),
    }
}

/// The names a written spec citation may give a document of the corpus:
/// the stored aliases and each document's own name, as canonical
/// citations print it (`openid-connect-core-1_0`).
pub(crate) fn spec_aliases(store: &Store) -> Result<SpecAliases> {
    let pairs = store.aliases()?;
    let mut aliases: SpecAliases = pairs
        .iter()
        .map(|(alias, name)| (alias.as_str(), name.as_str()))
        .collect();
    let names = store.document_names()?;
    aliases.insert_documents(names.iter().map(String::as_str));
    Ok(aliases)
}

/// `text` as a written spec citation, `None` when it is none. A document
/// the corpus doesn't know is [`Error::UnknownSource`].
fn parse_reference(store: &Store, text: &str) -> Result<Option<SpecReference>> {
    match SpecReference::parse(text, &spec_aliases(store)?) {
        Ok(reference) => Ok(reference),
        Err(CitationError::UnknownDocument { found }) => Err(Error::UnknownSource {
            name: found,
            known: store.document_names()?,
        }),
        Err(source) => Err(Error::BadCitation {
            text: text.into(),
            source,
        }),
    }
}

/// Reads a spec citation as people write it.
pub(crate) fn read_reference(
    store: &Store,
    text: &str,
    r: &SpecReference,
    options: &ReadOptions,
) -> Result<ReadResult> {
    let Some(doc) = r.doc() else {
        // Only the written forms with `§`, `Section` or `Appendix` omit
        // the document, and they always name a section.
        let SpecTarget::Section(section) = r.target() else {
            return Err(Error::NotACitation { text: text.into() });
        };
        let source = only_document_with(store, text, section, r.step())?;
        return store.read_section(&source, r.target(), r.step(), options);
    };
    let versions = store.document_versions(doc)?;
    if versions.is_empty() {
        return Err(Error::UnknownSource {
            name: doc.into(),
            known: store.document_names()?,
        });
    }
    let Some(source) = store.current_document(doc)? else {
        return Err(Error::UnknownVersion {
            name: doc.into(),
            version: "the current version".into(),
            known: versions.iter().map(DocumentVersion::pinned).collect(),
        });
    };
    store.read_section(&source, r.target(), r.step(), options)
}

/// The one current document that has `section`, and `step` in it when
/// one is given.
///
/// Several such documents are [`Error::AmbiguousDocument`] with each
/// one's citation, and so is none. When none has the step but exactly
/// one has the section, the error is [`Error::NoSuchStep`] in it.
fn only_document_with(
    store: &Store,
    text: &str,
    section: &SectionNumber,
    step: Option<u32>,
) -> Result<DocumentVersion> {
    let number = section.to_string();
    let cited = |s: &DocumentVersion| match step {
        Some(k) => format!("{}#section-{number}/step-{k}", s.pinned()),
        None => format!("{}#section-{number}", s.pinned()),
    };
    let mut with_step = store.current_documents_with_section(section, step)?;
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
        Some(_) => store.current_documents_with_section(section, None)?,
        None => Vec::new(),
    };
    // With one, `read_section` reports the missing step, with the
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

#[cfg(test)]
mod tests {
    use super::*;
    use codecite_core::{ChunkRecord, DocumentRecord, Keyword, MAX_READ_LINES, SourceRecord};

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
            read(&self.store, citation, &ReadOptions::default())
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
                "rfc9449@sha256:1a2b3c4d5e6f#section-A",
            ]),
            "{err:?}"
        );
        // A missing appendix section is the same error, nearest first.
        for written in ["RFC 9449 §A.1", "RFC 9449 Appendix B"] {
            let err = f.read(written).unwrap_err();
            assert!(
                matches!(&err, Error::NoSuchSection { document, candidates, .. }
                if document == "rfc9449@sha256:1a2b3c4d5e6f"
                && candidates[0] == "rfc9449@sha256:1a2b3c4d5e6f#section-A"),
                "{written}: {err:?}"
            );
        }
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
        assert!(read(&f.store, "RFC 9449 §4.3", &options).is_ok());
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
                "kind",
                "strength",
                "text",
                "title",
                "truncated"
            ]
        );
        let code = serde_json::to_value(f.ok("app@0123456:src/lib.rs#L1")).unwrap();
        assert_eq!(code["dirty"], true);
        assert!(code.get("strength").is_none());

        let mut r = f.ok("Core 3.1.3.7(13)");
        r.indexed_at = "2026-10-20T06:00:00Z".into();
        assert_eq!(
            r.to_string(),
            "openid-connect-core-1_0@sha256:c0de00000000#section-3.1.3.7/step-13
step · ID Token Validation · MUST · indexed 2026-10-20T06:00:00Z

13. If the auth_time Claim was requested, ...
"
        );
        let mut r = read(
            &f.store,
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
code · indexed 2026-10-20T06:00:00Z · dirty

1: pub fn validate() {{
… (truncated: 1 of 2 lines; --max-lines prints up to {MAX_READ_LINES})
"
            )
        );
    }

    #[test]
    fn max_lines_caps_the_text() {
        let f = fixture();
        let options = ReadOptions {
            max_lines: 2,
            ..ReadOptions::default()
        };
        let r = read(&f.store, "app@0123456:src/lib.rs#L1-L5", &options).unwrap();
        assert_eq!(r.text, "pub fn validate() {\n    check();");
        assert!(r.truncated);
        assert_eq!(r.citation, format!("app@{HEAD}:src/lib.rs#L1-L5"));
        let r = read(
            &f.store,
            "RFC 9449 §4.3",
            &ReadOptions {
                max_lines: 1,
                ..options
            },
        )
        .unwrap();
        assert_eq!(r.text, "4.3.  Checking DPoP Proofs");
        assert!(r.truncated);
        // A cut section says how much it printed; it has no line citation
        // to continue with.
        assert_eq!((r.lines, r.total_lines), (Some(1), Some(2)));
        assert_eq!(r.max_lines_ceiling, Some(MAX_READ_LINES));
        assert_eq!(r.next, None);
        assert!(
            r.to_string().contains(&format!(
                "\n… (truncated: 1 of 2 lines; --max-lines prints up to {MAX_READ_LINES})\n"
            )),
            "{r}"
        );
    }

    #[test]
    fn an_appendix_reads_by_its_letter_or_its_anchor() {
        let f = fixture();
        let pinned = "rfc9449@sha256:1a2b3c4d5e6f#section-A";
        // `§A` names no document, and only RFC 9449 has an Appendix A.
        for written in [
            "RFC 9449 §A",
            "RFC 9449 Appendix A",
            "rfc9449 appendix a",
            "RFC 9449 Section A",
            "§A",
            "Appendix A",
            "https://www.rfc-editor.org/rfc/rfc9449#appendix-A",
            "https://www.rfc-editor.org/rfc/rfc9449#section-A",
            // As an earlier xml2rfc v3 page anchors its appendices.
            "https://www.rfc-editor.org/rfc/rfc9449.html#section-appendix.a",
            "https://www.rfc-editor.org/rfc/rfc9449.html#section-a",
            pinned,
        ] {
            let r = f.ok(written);
            assert_eq!(r.citation, pinned, "{written}");
            assert_eq!(r.kind, "section", "{written}");
            assert_eq!(r.text, "Appendix A.  Acknowledgements", "{written}");
        }
        // A URL to an appendix section the page lacks is not found, as a
        // numbered one is.
        for (url, asked) in [
            (
                "https://www.rfc-editor.org/rfc/rfc9449.html#section-a.1",
                "A.1",
            ),
            (
                "https://www.rfc-editor.org/rfc/rfc9449.html#section-appendix.b",
                "B",
            ),
        ] {
            let err = f.read(url).unwrap_err();
            assert!(
                matches!(&err, Error::NoSuchSection { section, candidates, .. }
                if section == asked
                && candidates[0] == "rfc9449@sha256:1a2b3c4d5e6f#section-A"),
                "{url}: {err:?}"
            );
        }
        // `Appendix 4.3` names no appendix, so it is not §4.3.
        let err = f.read("RFC 9449 Appendix 4.3").unwrap_err();
        assert!(matches!(err, Error::BadCitation { .. }), "{err:?}");
    }

    /// A corpus whose one document, `openid-connect-core-1_0`, is indexed at
    /// two versions, the current one with a §2 and an Appendix A, with the
    /// aliases `OIDC Core` and `Core` or with none.
    fn corpus_of_core_at_two_versions(aliases: bool) -> Fixture {
        const NAME: &str = "openid-connect-core-1_0";
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("demo.db");
        let mut store = Store::open_read_write(&path).unwrap();
        let current = store
            .upsert_source(&source(NAME, "document", CORE, true))
            .unwrap();
        store
            .write_document(
                current,
                &spec(
                    NAME,
                    vec![
                        section("2", "IDToken", "ID Token", "2.  ID Token"),
                        step("1", 0, "1. The Client MUST validate the ID Token."),
                        section("A", "appendix-A", "Examples", "Appendix A.  Examples"),
                    ],
                ),
            )
            .unwrap();
        let old = "b".repeat(64);
        let older = store
            .upsert_source(&source(NAME, "document", &old, false))
            .unwrap();
        store
            .write_document(
                older,
                &spec(
                    NAME,
                    vec![section("2", "IDToken", "ID Token", "the old text")],
                ),
            )
            .unwrap();
        if aliases {
            store
                .set_aliases([("oidc core", NAME), ("core", NAME)])
                .unwrap();
        }
        store.set_indexed_at(30).unwrap();
        drop(store);
        Fixture {
            store: Store::open_read_only(&path).unwrap(),
            _dir: dir,
        }
    }

    #[test]
    fn a_document_reads_by_its_own_name_with_or_without_aliases() {
        let pinned = "openid-connect-core-1_0@sha256:c0de00000000";
        for aliases in [true, false] {
            let f = corpus_of_core_at_two_versions(aliases);
            for (written, target) in [
                ("openid-connect-core-1_0 §2", "#section-2"),
                ("openid-connect-core-1_0 § 2", "#section-2"),
                ("openid-connect-core-1_0 Section 2", "#section-2"),
                (
                    "openid-connect-core-1_0 section 2 step 1",
                    "#section-2/step-1",
                ),
                ("openid-connect-core-1_0 2(1)", "#section-2/step-1"),
                ("openid-connect-core-1_0 Appendix A", "#section-A"),
                ("openid-connect-core-1_0 §A", "#section-A"),
                // As aliases do, a name ignores ASCII case.
                ("OpenID-Connect-Core-1_0 §2", "#section-2"),
            ] {
                let r = f
                    .read(written)
                    .unwrap_or_else(|e| panic!("aliases {aliases}: {written}: {e}"));
                assert_eq!(r.citation, format!("{pinned}{target}"), "{written}");
            }
            // The current version, which names the older one.
            let r = f.ok("openid-connect-core-1_0 §2");
            assert_eq!(r.text, "2.  ID Token");
            assert_eq!(
                r.older_versions.as_deref(),
                Some(&["openid-connect-core-1_0@sha256:bbbbbbbbbbbb".to_owned()][..])
            );
            // A name the corpus lacks, however close, is still refused.
            for unknown in ["openid-connect-core-1_1 §2", "openid-connect-core §2"] {
                let err = f.read(unknown).unwrap_err();
                assert!(
                    matches!(&err, Error::UnknownSource { known, .. }
                        if known == &["openid-connect-core-1_0"]),
                    "aliases {aliases}: {unknown}: {err:?}"
                );
            }
            assert_eq!(
                f.read("openid-connect-core-1_1 §2")
                    .unwrap_err()
                    .to_string(),
                "the corpus has no source or document `openid-connect-core-1_1`; \
                 known: openid-connect-core-1_0"
            );
        }
        // An alias still names its document.
        let f = corpus_of_core_at_two_versions(true);
        assert_eq!(f.ok("OIDC Core §2").citation, format!("{pinned}#section-2"));
    }

    #[test]
    fn documents_named_alike_but_for_case_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = Store::open_read_write(&dir.path().join("demo.db")).unwrap();
        for (name, revision, text) in [
            ("Notes", RFC9449, "1.  Upper"),
            ("notes", CORE, "1.  Lower"),
            ("other", HEAD, "1.  Other"),
        ] {
            let id = store
                .upsert_source(&source(name, "document", revision, true))
                .unwrap();
            let chunks = vec![section("1", "section-1", "One", text)];
            store.write_document(id, &spec(name, chunks)).unwrap();
        }
        // `other` is both a document's name and an alias of `notes`.
        store
            .set_aliases([("lower", "notes"), ("other", "notes")])
            .unwrap();
        store.set_indexed_at(30).unwrap();
        let read = |written: &str| read(&store, written, &ReadOptions::default());
        assert_eq!(read("Notes §1").unwrap().text, "1.  Upper");
        assert_eq!(read("notes §1").unwrap().text, "1.  Lower");
        assert_eq!(read("Lower §1").unwrap().text, "1.  Lower");
        // The alias wins over the name it is spelled as.
        assert_eq!(read("other §1").unwrap().text, "1.  Lower");
        let err = read("NOTES §1").unwrap_err();
        assert!(
            matches!(&err, Error::UnknownSource { name, known }
                if name == "NOTES" && known == &["Notes", "notes", "other"]),
            "{err:?}"
        );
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

    #[test]
    fn a_canonical_code_citation_wins_over_written_forms() {
        // `§` and the word "section" in a path are not a written spec form.
        let r = fixture().ok("app@0123456:docs/§4 section.md#L1");
        assert_eq!(r.citation, format!("app@{HEAD}:docs/§4 section.md#L1"));
        assert_eq!(r.text, "# Four");
    }
}
