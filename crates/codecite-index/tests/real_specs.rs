//! The spec parser on real pages, fetched through the pinned document
//! cache. Every test here downloads its page, so they are ignored by
//! default: run them with `cargo test -p codecite-index -- --ignored`.
//! They live in `codecite-index`, not `codecite-spec`, because the fetcher
//! does.

use codecite_core::Keyword::*;
use codecite_index::{Adapter, DocumentSource, Fetcher, LicenseClass};
use codecite_spec::{SpecDocument, SpecFormat, SpecRelations, split_spec};

/// Every section's and step's text is its own line range of the
/// document text, and a step's lines are inside its section's.
fn assert_ranges_match(doc: &SpecDocument) {
    let lines: Vec<&str> = doc.text.lines().collect();
    for s in &doc.sections {
        let range = &lines[s.start_line as usize - 1..s.end_line as usize];
        assert_eq!(range.join("\n"), s.text, "§{}", s.number);
        for step in &s.steps {
            let range = &lines[step.start_line as usize - 1..step.end_line as usize];
            assert_eq!(
                range.join("\n"),
                step.text,
                "§{} step {}",
                s.number,
                step.number
            );
            assert!(s.start_line < step.start_line && step.end_line <= s.end_line);
        }
    }
}

/// A document source with no relations.
fn test_source(name: &str) -> DocumentSource {
    DocumentSource {
        name: name.into(),
        url: format!("https://www.rfc-editor.org/rfc/{name}.html"),
        sha256: "0".repeat(64),
        license: None,
        license_class: Some(LicenseClass::Quote),
        current: true,
        aliases: Vec::new(),
        obsoleted_by: None,
        updated_by: None,
        adapter: Some(Adapter::Spec),
    }
}

/// A real spec page, fetched through the pinned cache in the temp
/// directory, so only the first run downloads it.
fn fetch_real(name: &str, url: &str, sha256: &str) -> String {
    let doc = DocumentSource {
        url: url.into(),
        sha256: sha256.into(),
        ..test_source(name)
    };
    let fetcher = Fetcher::new(std::env::temp_dir().join("codecite-documents"));
    String::from_utf8(fetcher.fetch_pinned(&doc).unwrap().bytes).unwrap()
}

#[test]
#[ignore = "downloads RFC 9449; run with `cargo test -- --ignored`"]
fn real_rfc9449() {
    let html = fetch_real(
        "rfc9449",
        "https://www.rfc-editor.org/rfc/rfc9449.html",
        "2d8657f072913d55627dc25c02d3ad305bd62bed7f06c78c7d0621768b234784",
    );
    let doc = split_spec(&html).unwrap();
    assert_eq!(doc.format, SpecFormat::RfcV3);
    assert_ranges_match(&doc);
    let s = doc.section("4.3").unwrap();
    assert_eq!(
        (s.title.as_str(), s.anchor.as_str()),
        ("Checking DPoP Proofs", "section-4.3")
    );
    assert_eq!(doc.sections[s.parent.unwrap()].number, "4");
    assert!(
        s.text.contains("12. If presented to a protected resource"),
        "{}",
        s.text
    );
    assert!(doc.section("13").is_none(), "References");
    assert!(doc.sections.iter().all(|s| s.number != "13.1"));
    assert_eq!(s.steps.len(), 12);
    assert!(s.step(12).unwrap().text.starts_with("12. If presented"));
    assert_eq!(s.strength, [Must, Should]);
    assert_eq!(doc.relations, SpecRelations::default());
    report("RFC 9449", &doc);
}

#[test]
#[ignore = "downloads RFC 6749; run with `cargo test -- --ignored`"]
fn real_rfc6749() {
    let html = fetch_real(
        "rfc6749",
        "https://www.rfc-editor.org/rfc/rfc6749.html",
        "535362fa3b4ca668d4734c244c6ed8c811f2ccd7ea1612a4201e5d8922a74b4e",
    );
    let doc = split_spec(&html).unwrap();
    assert_eq!(doc.format, SpecFormat::RfcText);
    assert_ranges_match(&doc);
    let s = doc.section("4.1.2.1").unwrap();
    assert_eq!(
        (s.title.as_str(), s.anchor.as_str()),
        ("Error Response", "section-4.1.2.1")
    );
    assert_eq!(doc.sections[s.parent.unwrap()].number, "4.1.2");
    assert!(!doc.text.contains("[Page "), "page footers are dropped");
    assert!(doc.section("12").is_none(), "References");
    assert!(!doc.sections.last().unwrap().text.contains("Hardt (editor)"));
    assert_eq!(
        doc.relations,
        SpecRelations {
            obsoletes: vec!["rfc5849".into()],
            ..SpecRelations::default()
        }
    );
    report("RFC 6749", &doc);
}

#[test]
#[ignore = "downloads OpenID Connect Core 1.0; run with `cargo test -- --ignored`"]
fn real_openid_connect_core() {
    let html = fetch_real(
        "openid-connect-core-1_0",
        "https://openid.net/specs/openid-connect-core-1_0.html",
        "4d016752a645e8a3c259baa4173b5a90cb6c82898ce868fc8444adde262a5aed",
    );
    let doc = split_spec(&html).unwrap();
    assert_eq!(doc.format, SpecFormat::OpenId);
    assert_ranges_match(&doc);
    let s = doc.section("3.1.3.7").unwrap();
    assert_eq!(
        (s.title.as_str(), s.anchor.as_str()),
        ("ID Token Validation", "IDTokenValidation")
    );
    assert_eq!(doc.sections[s.parent.unwrap()].number, "3.1.3");
    assert!(
        s.text.contains("13. If the auth_time Claim was requested,"),
        "{}",
        s.text
    );
    assert!(!doc.text.contains("TOC"), "the TOC link boxes are dropped");
    assert!(doc.section("19").is_none(), "References");
    assert_eq!(s.steps.len(), 13);
    let step = s.step(13).unwrap();
    assert!(step.text.contains("auth_time"), "{}", step.text);
    assert_eq!(step.strength, [Should]);
    assert!(s.steps[..12].iter().all(|s| !s.text.contains("auth_time")));
    assert_eq!(doc.relations, SpecRelations::default());
    report("Core", &doc);
}

#[test]
#[ignore = "downloads OpenID Connect Back-Channel Logout 1.0; run with `cargo test -- --ignored`"]
fn real_openid_connect_backchannel_logout() {
    let html = fetch_real(
        "openid-connect-backchannel-1_0",
        "https://openid.net/specs/openid-connect-backchannel-1_0.html",
        "3b5c933d5269047b39a65166d5c4d8ff6852b06451f54ed2531b8f97299fdc50",
    );
    let doc = split_spec(&html).unwrap();
    assert_eq!(doc.format, SpecFormat::OpenId);
    assert_ranges_match(&doc);
    let s = doc.section("2.6").unwrap();
    assert_eq!(s.title, "Logout Token Validation");
    // Validation steps 1 to 11, the last three optional checks.
    assert_eq!(s.steps.len(), 11);
    assert!(
        s.step(7)
            .unwrap()
            .text
            .contains("does not contain a nonce Claim")
    );
    assert!(s.step(11).unwrap().text.contains("sid"));
    assert_eq!(s.step(3).unwrap().strength, [MustNot, Should]);
    report("Back-Channel Logout", &doc);
}

#[test]
#[ignore = "downloads RFC 8252; run with `cargo test -- --ignored`"]
fn real_rfc8252() {
    let html = fetch_real(
        "rfc8252",
        "https://www.rfc-editor.org/rfc/rfc8252.html",
        "fdda8f9e27f3bb4bb119742f4752df5bdfa9f8d9d3a6595ea0c3f581e13bfc79",
    );
    let doc = split_spec(&html).unwrap();
    assert_eq!(doc.format, SpecFormat::RfcText);
    assert_ranges_match(&doc);
    // Appendix A, "Server Support Checklist", numbers its paragraphs.
    let s = doc.section("A").unwrap();
    assert_eq!(s.steps.len(), 5);
    assert!(s.step(5).unwrap().text.contains("Support PKCE [RFC7636]."));
    assert!(s.step(5).unwrap().text.ends_with("See Section 8.1"));
    assert_eq!(
        doc.relations,
        SpecRelations {
            updates: vec!["rfc6749".into()],
            ..SpecRelations::default()
        }
    );
    report("RFC 8252", &doc);
}

#[test]
#[ignore = "downloads RFC 9700; run with `cargo test -- --ignored`"]
fn real_rfc9700() {
    let html = fetch_real(
        "rfc9700",
        "https://www.rfc-editor.org/rfc/rfc9700.html",
        "c00e2234fcd79581bc29669c60d693afaa42f67d9205bddee848f757ae975419",
    );
    let doc = split_spec(&html).unwrap();
    assert_eq!(doc.format, SpecFormat::RfcV3);
    assert_ranges_match(&doc);
    assert_eq!(
        doc.relations,
        SpecRelations {
            updates: vec!["rfc6749".into(), "rfc6750".into(), "rfc6819".into()],
            ..SpecRelations::default()
        }
    );
    report("RFC 9700", &doc);
}

/// Prints how many sections and steps a real document has, and the
/// sections with the most steps, for the PR description.
fn report(name: &str, doc: &SpecDocument) {
    let steps: usize = doc.sections.iter().map(|s| s.steps.len()).sum();
    let mut most: Vec<_> = doc
        .sections
        .iter()
        .filter(|s| !s.steps.is_empty())
        .map(|s| (s.steps.len(), s.number.as_str()))
        .collect();
    most.sort_by(|a, b| b.cmp(a));
    most.truncate(5);
    println!(
        "{name}: {} sections, {steps} steps; most steps: {most:?}; relations: {:?}",
        doc.sections.len(),
        doc.relations
    );
}
