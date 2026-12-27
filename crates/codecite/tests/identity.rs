//! The identity corpus (`corpora/identity.toml`): identity-model and the
//! OAuth and OpenID specs it cites. These tests read the real manifest, not
//! a fixture. The lookup check downloads every pinned document and indexes
//! the identity-model checkout, so it is ignored by default:
//!
//! ```text
//! cargo test -p codecite --test identity -- --ignored --nocapture
//! ```
//!
//! Linux only, since other platforms ignore `XDG_DATA_HOME`.
#![cfg(target_os = "linux")]

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use codecite_index::{Manifest, Source};

/// The workspace root, where `corpora/` lives.
fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn manifest() -> Manifest {
    Manifest::load(&workspace().join("corpora/identity.toml")).unwrap()
}

#[test]
fn the_manifest_lists_identity_model_and_the_specs() {
    let manifest = manifest();
    assert_eq!(manifest.name, "identity");

    let Source::Local(local) = &manifest.sources[0] else {
        panic!("the first source is identity-model's checkout");
    };
    assert!(local.path.ends_with("repos/auth/identity-model"));

    let documents: Vec<_> = manifest
        .sources
        .iter()
        .filter_map(|source| match source {
            Source::Document(doc) => Some(doc),
            _ => None,
        })
        .collect();
    assert_eq!(documents.len() + 1, manifest.sources.len());

    // The final FAPI, CIBA, JARM and eKYC & IDA specs, one version each.
    for name in [
        "fapi-attacker-model-2_0",
        "openid-financial-api-part-1-1_0",
        "openid-financial-api-part-2-1_0",
        "openid-client-initiated-backchannel-authentication-core-1_0",
        "oauth-v2-jarm",
        "openid-connect-4-identity-assurance-1_0",
        "openid-ida-verified-claims-1_0",
        "openid-connect-4-ida-claims-1_0",
    ] {
        let versions: Vec<_> = documents.iter().filter(|doc| doc.name == name).collect();
        assert_eq!(versions.len(), 1, "{name}");
        assert!(versions[0].current, "{name}");
    }

    // The older versions identity-model has cited, kept beside the current ones.
    let older: Vec<&str> = documents
        .iter()
        .filter(|doc| !doc.current)
        .map(|doc| doc.url.as_str())
        .collect();
    assert_eq!(
        older,
        [
            "https://openid.net/specs/openid-connect-core-1_0-final.html",
            "https://openid.net/specs/openid-connect-backchannel-1_0-final.html",
            "https://openid.net/specs/openid-connect-basic-1_0-32.html",
        ]
    );

    // Every RFC the design lists, current.
    for number in [
        2119, 3986, 6749, 6750, 7009, 7515, 7516, 7517, 7518, 7519, 7521, 7523, 7591, 7592, 7636,
        7638, 7662, 7800, 8037, 8174, 8414, 8417, 8628, 8693, 8705, 8707, 8725, 9068, 9101, 9126,
        9207, 9396, 9449, 9700, 9701, 9864,
    ] {
        let name = format!("rfc{number}");
        assert!(
            documents.iter().any(|doc| doc.name == name && doc.current),
            "{name} is missing"
        );
    }
}

/// A citation, the citation `read` should resolve it to (its pinned hash
/// cut out), the section's title and words its text holds.
struct Lookup {
    citation: &'static str,
    resolves_to: (&'static str, &'static str),
    title: &'static str,
    holds: &'static str,
}

const LOOKUPS: &[Lookup] = &[
    Lookup {
        citation: "OIDC Core §3.1.3.7 step 13",
        resolves_to: (
            "openid-connect-core-1_0@sha256:",
            "#section-3.1.3.7/step-13",
        ),
        title: "ID Token Validation",
        holds: "the Client SHOULD check the auth_time Claim value",
    },
    Lookup {
        citation: "RFC 9449 §4.3",
        resolves_to: ("rfc9449@sha256:", "#section-4.3"),
        title: "Checking DPoP Proofs",
        holds: "To validate a DPoP proof, the receiving server MUST ensure",
    },
    Lookup {
        citation: "RFC 6749 §4.1.2.1",
        resolves_to: ("rfc6749@sha256:", "#section-4.1.2.1"),
        title: "Error Response",
        holds: "mismatching\n   redirection URI",
    },
    Lookup {
        citation: "RFC 7636 §4.6",
        resolves_to: ("rfc7636@sha256:", "#section-4.6"),
        title: "Server Verifies code_verifier before Returning the Tokens",
        holds: "calculating the code challenge from the received",
    },
    Lookup {
        citation: "Back-Channel Logout §2.6",
        resolves_to: ("openid-connect-backchannel-1_0@sha256:", "#section-2.6"),
        title: "Logout Token Validation",
        holds: "the RP MUST validate the Logout Token as follows",
    },
    Lookup {
        citation: "RFC 8414 §3",
        resolves_to: ("rfc8414@sha256:", "#section-3"),
        title: "Obtaining Authorization Server Metadata",
        holds: "Authorization servers supporting metadata MUST make a JSON document",
    },
    // A bare § resolves when exactly one current document has the step.
    Lookup {
        citation: "§3.1.3.7 step 12",
        resolves_to: (
            "openid-connect-core-1_0@sha256:",
            "#section-3.1.3.7/step-12",
        ),
        title: "ID Token Validation",
        holds: "If the acr Claim was requested",
    },
];

/// Runs the binary from the workspace root with its corpus file in `data`.
/// Fetched documents stay in the user's cache, where they are checked
/// against their pins, so a second run downloads nothing.
fn run(data: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_codecite"))
        .current_dir(workspace())
        .env("XDG_DATA_HOME", data)
        .args(args)
        .output()
        .unwrap()
}

#[test]
#[ignore = "downloads every pinned spec and indexes ~/repos/auth/identity-model; run with `cargo test -p codecite --test identity -- --ignored --nocapture`"]
fn the_identity_corpus_indexes_and_its_lookups_resolve() {
    let data = tempfile::tempdir().unwrap();
    let indexed = run(data.path(), &["index", "identity"]);
    let stdout = String::from_utf8_lossy(&indexed.stdout);
    assert!(
        indexed.status.success(),
        "{}",
        String::from_utf8_lossy(&indexed.stderr)
    );
    println!("$ codecite index identity");
    println!("{}", stdout.lines().skip(1).collect::<Vec<_>>().join("\n"));

    for lookup in LOOKUPS {
        let read = run(
            data.path(),
            &["read", "identity", lookup.citation, "--json"],
        );
        assert!(
            read.status.success(),
            "{}: {}",
            lookup.citation,
            String::from_utf8_lossy(&read.stderr)
        );
        let result: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
        let citation = result["citation"].as_str().unwrap();
        let text = result["text"].as_str().unwrap();
        println!("\n$ codecite read identity {:?}", lookup.citation);
        println!("{citation}  {}  {}", result["title"], result["strength"]);
        println!("{}", text.lines().next().unwrap_or_default());

        let (name, anchor) = lookup.resolves_to;
        assert!(
            citation.starts_with(name) && citation.ends_with(anchor),
            "{}: {citation}",
            lookup.citation
        );
        assert_eq!(result["title"], lookup.title, "{}", lookup.citation);
        assert!(text.contains(lookup.holds), "{}: {text}", lookup.citation);
    }

    // `cite` resolves the same step with no findings.
    let citation = "OIDC Core §3.1.3.7 step 13";
    let cited = run(data.path(), &["cite", "identity", citation, "--json"]);
    assert!(
        cited.status.success(),
        "{}",
        String::from_utf8_lossy(&cited.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&cited.stdout).unwrap();
    println!("\n$ codecite cite identity {citation:?} --json\n{result}");
    assert_eq!(result["resolved"], true, "{result}");
    assert_eq!(result["findings"], serde_json::json!([]), "{result}");
    let pinned = result["citation"].as_str().unwrap();
    assert!(
        pinned.starts_with("openid-connect-core-1_0@sha256:")
            && pinned.ends_with("#section-3.1.3.7/step-13"),
        "{pinned}"
    );

    // Three current documents have a §2.6, so a bare one is not guessed.
    let ambiguous = run(data.path(), &["read", "identity", "§2.6"]);
    let stderr = String::from_utf8_lossy(&ambiguous.stderr);
    println!("\n$ codecite read identity \"§2.6\"\n{}", stderr.trim_end());
    assert!(!ambiguous.status.success());
    for name in ["openid-connect-backchannel-1_0@", "rfc8725@", "rfc9700@"] {
        assert!(stderr.contains(name), "{stderr}");
    }
}

/// A spec section as the chunk table stores it: its document, its number
/// and its first and last line.
type SectionLines = (String, String, u32, u32);

/// The sections that are one line long, a heading and nothing else, and
/// are followed by lines no section holds: the body the heading should
/// have kept. `sections` is in document and line order.
///
/// A heading with only subsections under it is one line long too, but its
/// first subsection starts two lines on, after one blank line: the page's
/// text never has two blank lines in a row, so a wider gap holds text. A
/// document's last section can't be measured this way, and a heading with
/// nothing after it but the references is just as wrong, so it counts.
fn sections_without_their_body(sections: &[SectionLines]) -> Vec<String> {
    let mut lost = Vec::new();
    for (i, (document, number, start, end)) in sections.iter().enumerate() {
        if start != end {
            continue;
        }
        let next = sections
            .get(i + 1)
            .filter(|(next_document, ..)| next_document == document);
        match next {
            Some((_, _, next_start, _)) if *next_start <= end + 2 => {}
            Some((_, _, next_start, _)) => lost.push(format!(
                "{document} §{number}: line {start} only, and lines {}-{} are in no section",
                end + 1,
                next_start - 1
            )),
            None => lost.push(format!(
                "{document} §{number}: line {start} only, the document's last section"
            )),
        }
    }
    lost
}

#[test]
fn a_one_line_section_before_unowned_lines_is_reported() {
    let section = |document: &str, number: &str, start, end| -> SectionLines {
        (document.to_owned(), number.to_owned(), start, end)
    };
    let sections = [
        // A heading over its subsection, one blank line between: fine.
        section("rfc7636", "4", 10, 10),
        section("rfc7636", "4.4", 12, 30),
        // RFC 7636 §4.5 as #506 found it: the heading's first line, then
        // 14 lines in no section.
        section("rfc7636", "4.5", 32, 32),
        section("rfc7636", "4.6", 47, 60),
        // RFC 7523 §8.2 as it was: its document's last section.
        section("rfc7523", "8.1", 5, 20),
        section("rfc7523", "8.2", 22, 22),
        section("rfc8414", "1", 1, 9),
    ];
    assert_eq!(
        sections_without_their_body(&sections),
        [
            "rfc7636 §4.5: line 32 only, and lines 33-46 are in no section",
            "rfc7523 §8.2: line 22 only, the document's last section",
        ]
    );
}

#[test]
#[ignore = "downloads every pinned spec and indexes ~/repos/auth/identity-model; run with `cargo test -p codecite --test identity -- --ignored --nocapture`"]
fn no_section_of_the_identity_corpus_loses_its_body() {
    let data = tempfile::tempdir().unwrap();
    let indexed = run(data.path(), &["index", "identity"]);
    assert!(
        indexed.status.success(),
        "{}",
        String::from_utf8_lossy(&indexed.stderr)
    );

    let db = rusqlite::Connection::open(data.path().join("codecite/identity.db")).unwrap();
    let sections: Vec<SectionLines> = db
        .prepare(
            "SELECT s.name || '@' || s.revision, c.number, c.start_line, c.end_line
             FROM chunk c
             JOIN document d ON d.id = c.document_id
             JOIN source s ON s.id = d.source_id
             WHERE s.kind = 'document' AND c.kind = 'section'
             ORDER BY d.id, c.start_line",
        )
        .unwrap()
        .query_map([], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?))
        })
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    println!("{} spec sections", sections.len());
    assert!(sections.len() > 2000, "{}", sections.len());
    let lost = sections_without_their_body(&sections);
    assert!(lost.is_empty(), "{}", lost.join("\n"));

    // The sections #506 found cut down to their heading's first line.
    for (citation, title, holds) in [
        (
            "RFC 6749 §10.16",
            "Misuse of Access Token to Impersonate Resource Owner in Implicit Flow",
            "MUST NOT use the implicit flow",
        ),
        (
            "RFC 7515 §4.1.8",
            "\"x5t#S256\" (X.509 Certificate SHA-256 Thumbprint) Header Parameter",
            "base64url-encoded SHA-256 thumbprint",
        ),
        (
            "RFC 7516 §4.1.10",
            "\"x5t#S256\" (X.509 Certificate SHA-256 Thumbprint) Header Parameter",
            "same meaning, syntax, and processing rules",
        ),
        (
            "RFC 7519 §10.2",
            "Sub-Namespace Registration of urn:ietf:params:oauth:token-type:jwt",
            "urn:ietf:params:oauth:token-type:jwt",
        ),
        (
            "RFC 7523 §8.1",
            "Sub-Namespace Registration of urn:ietf:params:oauth:grant-type:jwt-bearer",
            "registers the value \"grant-type:jwt-bearer\"",
        ),
        (
            "RFC 7523 §8.2",
            "Sub-Namespace Registration of urn:ietf:params:oauth:client-assertion-type:jwt-bearer",
            "registers the value \"client-assertion-type:jwt-bearer\"",
        ),
        (
            "RFC 7636 §4.5",
            "Client Sends the Authorization Code and the Code Verifier to the Token Endpoint",
            "endpoint MUST use to verify the \"code_verifier\"",
        ),
    ] {
        let read = run(data.path(), &["read", "identity", citation, "--json"]);
        assert!(
            read.status.success(),
            "{citation}: {}",
            String::from_utf8_lossy(&read.stderr)
        );
        let result: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
        assert_eq!(result["title"], title, "{citation}");
        let text = result["text"].as_str().unwrap();
        assert!(text.contains(holds), "{citation}: {text}");
        println!("{citation}: {} lines", text.lines().count());
    }

    // `requirements` lists RFC 7636 §4.5's rules.
    let listed = run(
        data.path(),
        &["requirements", "identity", "RFC 7636 §4.5", "--json"],
    );
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let rules: Vec<&str> = result["sections"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|group| group["relation"] == "asked")
        .flat_map(|group| group["statements"].as_array().unwrap())
        .map(|statement| statement["text"].as_str().unwrap())
        .collect();
    println!("RFC 7636 §4.5 rules: {rules:#?}");
    for rule in ["REQUIRED. Code verifier", "endpoint MUST use to verify"] {
        assert!(rules.iter().any(|text| text.contains(rule)), "{rules:?}");
    }

    // A rule from a definition names its term: OpenID Connect Core §2's
    // `auth_time` says "this Claim is REQUIRED" and never its own name. A
    // link to a bibliography entry reads `[RFC3629]`, without the entry.
    let listed = run(
        data.path(),
        &["requirements", "identity", "OIDC Core §3.1.3.7", "--json"],
    );
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let groups = result["sections"].as_array().unwrap();
    let asked: Vec<&str> = groups
        .iter()
        .filter(|group| group["relation"] == "asked")
        .flat_map(|group| group["statements"].as_array().unwrap())
        .map(|statement| statement["text"].as_str().unwrap())
        .collect();
    assert_eq!(asked.len(), 14, "{asked:#?}");
    let utf8 = asked.iter().find(|text| text.starts_with("8. ")).unwrap();
    assert!(utf8.contains("UTF-8 [RFC3629] representation"), "{utf8}");
    assert!(
        asked.iter().all(|text| !text.contains("Yergeau")),
        "{asked:#?}"
    );
    // §2 is referenced: one line, with its count, until `--related`.
    let id_token = groups
        .iter()
        .find(|group| group["citation"].as_str().unwrap().ends_with("#section-2"))
        .unwrap();
    assert_eq!(id_token["relation"], "referenced");
    assert_eq!(id_token["statements"], serde_json::json!([]));
    assert!(
        id_token["statement_count"].as_u64().unwrap() > 10,
        "{id_token}"
    );

    let listed = run(
        data.path(),
        &["requirements", "identity", "OIDC Core §2", "--json"],
    );
    assert!(
        listed.status.success(),
        "{}",
        String::from_utf8_lossy(&listed.stderr)
    );
    let result: serde_json::Value = serde_json::from_slice(&listed.stdout).unwrap();
    let rules: Vec<&str> = result["sections"][0]["statements"]
        .as_array()
        .unwrap()
        .iter()
        .map(|statement| statement["text"].as_str().unwrap())
        .collect();
    println!("OIDC Core §2 rules: {rules:#?}");
    for rule in [
        "auth_time: When a max_age request is made or when auth_time is requested as an \
         Essential Claim, then this Claim is REQUIRED; otherwise, its inclusion is OPTIONAL.",
        "nonce: If present in the ID Token, Clients MUST verify that the nonce Claim Value is \
         equal to the value of the nonce parameter sent in the Authentication Request.",
    ] {
        assert!(rules.contains(&rule), "{rules:#?}");
    }
    assert!(
        rules.iter().any(|text| text.starts_with("acr: OPTIONAL.")),
        "{rules:#?}"
    );

    // An appendix anchored `section-appendix.a` is a section too, and a
    // written citation names it by its letter.
    for citation in ["RFC 8693 §A.1.1", "RFC 8693 Appendix A.1.1"] {
        let read = run(data.path(), &["read", "identity", citation, "--json"]);
        assert!(
            read.status.success(),
            "{citation}: {}",
            String::from_utf8_lossy(&read.stderr)
        );
        let result: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
        assert_eq!(result["title"], "Token Exchange Request", "{citation}");
        let cited = result["citation"].as_str().unwrap();
        assert!(cited.ends_with("#section-A.1.1"), "{citation}: {cited}");
    }
    let appendix: (String, String, u32, u32) = db
        .query_row(
            "SELECT c.title, c.anchor, c.start_line, c.end_line
             FROM chunk c
             JOIN document d ON d.id = c.document_id
             JOIN source s ON s.id = d.source_id
             WHERE s.name = 'rfc8693' AND c.kind = 'section' AND c.number = 'A.1.1'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )
        .unwrap();
    println!("RFC 8693 §A.1.1: {appendix:?}");
    assert_eq!(appendix.0, "Token Exchange Request");
    assert_eq!(appendix.1, "section-a.1.1");
    assert!(appendix.2 < appendix.3, "{appendix:?}");
}
