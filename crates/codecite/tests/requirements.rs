//! `codecite requirements` end to end, on the real pinned pages of
//! Back-Channel Logout 1.0 and RFC 6749: the binary indexes them from a
//! seeded download cache, so no network is needed, then lists the rules
//! governing a section. Linux only, since other platforms ignore
//! `XDG_DATA_HOME`.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// The pages as `corpora/identity.toml` pins them, unmodified.
const DOCUMENTS: [(&str, &str, &str); 2] = [
    (
        "openid-connect-backchannel-1_0",
        "3b5c933d5269047b39a65166d5c4d8ff6852b06451f54ed2531b8f97299fdc50",
        "Back-Channel Logout",
    ),
    (
        "rfc6749",
        "535362fa3b4ca668d4734c244c6ed8c811f2ccd7ea1612a4201e5d8922a74b4e",
        "OAuth 2.0",
    ),
];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../codecite-index/tests/fixtures/spec")
}

fn codecite(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_codecite"))
        .current_dir(home.join("work"))
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .args(args)
        .output()
        .unwrap()
}

fn stdout(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// A home with the corpus `specs` indexed: both pages, put in the
/// download cache under their hashes, which the indexer checks.
fn indexed() -> tempfile::TempDir {
    let pages = DOCUMENTS.map(|(name, sha256, alias)| {
        let page = fixtures().join(format!("{name}.html"));
        (name, sha256, alias, page)
    });
    indexed_pages(&pages)
}

/// A home with the corpus `specs` indexed from `pages`: each a document's
/// name, the sha256 of its file, an alias and the file.
fn indexed_pages(pages: &[(&str, &str, &str, PathBuf)]) -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let cache = home.path().join("cache/codecite/documents");
    fs::create_dir_all(&cache).unwrap();
    fs::create_dir_all(home.path().join("work/corpora")).unwrap();
    let mut manifest = String::from("name = \"specs\"\n");
    for (name, sha256, alias, page) in pages {
        fs::copy(page, cache.join(sha256)).unwrap();
        manifest.push_str(&format!(
            "\n[[source]]\nkind = \"document\"\nname = \"{name}\"\n\
             url = \"https://example.invalid/{name}.html\"\nsha256 = \"{sha256}\"\n\
             adapter = \"spec\"\ncurrent = true\naliases = [\"{alias}\"]\n"
        ));
    }
    fs::write(home.path().join("work/corpora/specs.toml"), manifest).unwrap();
    let out = stdout(&codecite(home.path(), &["index", "specs"]));
    let from_cache = format!("{} from the cache", pages.len());
    assert!(out.contains(&from_cache), "{out}");
    home
}

/// Runs `requirements --json` and returns the result.
fn requirements(home: &Path, args: &[&str]) -> Value {
    let mut all = vec!["requirements", "specs"];
    all.extend_from_slice(args);
    all.push("--json");
    serde_json::from_str(&stdout(&codecite(home, &all))).unwrap()
}

/// The group for `#section-<number>`.
fn group<'a>(result: &'a Value, number: &str) -> &'a Value {
    let anchor = format!("#section-{number}");
    result["sections"]
        .as_array()
        .unwrap()
        .iter()
        .find(|g| g["citation"].as_str().unwrap().ends_with(&anchor))
        .unwrap_or_else(|| panic!("no group for §{number}: {:?}", sections(result)))
}

/// The citations of the groups, for a failure message. The statements
/// themselves stay out of it: RFC 6749's hold example credentials.
fn sections(result: &Value) -> Vec<&str> {
    result["sections"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["citation"].as_str().unwrap())
        .collect()
}

/// Whether a statement of the group holds `words`.
fn holds(group: &Value, words: &str) -> bool {
    group["statements"]
        .as_array()
        .unwrap()
        .iter()
        .any(|s| s["text"].as_str().unwrap().contains(words))
}

/// A document's own name, as citations print it, asks as its alias does.
#[test]
fn a_document_is_asked_about_by_its_own_name() {
    let home = indexed();
    let by_alias = requirements(home.path(), &["Back-Channel Logout §2.6"]);
    for written in [
        "openid-connect-backchannel-1_0 §2.6",
        "openid-connect-backchannel-1_0 Section 2.6",
    ] {
        assert_eq!(requirements(home.path(), &[written]), by_alias, "{written}");
    }
    assert_eq!(
        by_alias["citation"],
        "openid-connect-backchannel-1_0@sha256:3b5c933d5269#section-2.6"
    );
}

#[test]
fn back_channel_logout_2_6_lays_out_its_rules() {
    let home = indexed();
    let result = requirements(home.path(), &["Back-Channel Logout §2.6", "--related"]);
    let pinned = "openid-connect-backchannel-1_0@sha256:3b5c933d5269";
    assert_eq!(result["citation"], format!("{pinned}#section-2.6"));
    assert_eq!(result["truncated"], false);

    let asked = group(&result, "2.6");
    assert_eq!(asked["relation"], "asked");
    let steps: Vec<&str> = asked["statements"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["kind"] == "step")
        .map(|s| s["citation"].as_str().unwrap())
        .collect();
    for k in 2..=8 {
        let step = format!("{pinned}#section-2.6/step-{k}");
        assert!(steps.contains(&step.as_str()), "{step}: {steps:?}");
    }
    assert!(holds(
        asked,
        "the RP MUST validate the Logout Token as follows"
    ));

    // §2.4, through its title in §2.6's: the claim list.
    let token = group(&result, "2.4");
    assert_eq!(token["relation"], "referenced");
    assert!(holds(token, "exp: REQUIRED. Expiration time"), "{token:#}");
    assert!(holds(
        token,
        "The corresponding member value MUST be a JSON object"
    ));
    assert!(holds(
        token,
        "nonce: PROHIBITED. A nonce Claim MUST NOT be present"
    ));
    assert!(!holds(token, "sub: OPTIONAL"), "{token:#}");

    // The human form names each section and its statements.
    let human = stdout(&codecite(
        home.path(),
        &[
            "requirements",
            "specs",
            "Back-Channel Logout §2.6",
            "--related",
        ],
    ));
    assert!(
        human.contains("#section-2.4 · Logout Token (referenced)\n  ["),
        "{human}"
    );
    assert!(human.contains("[REQUIRED] exp: REQUIRED."), "{human}");
    assert!(!human.contains("Related sections"), "{human}");
}

/// Without `--related` the asked section is in full and a related one is
/// a line: its citation, title, relation and how many rules it has.
#[test]
fn a_related_section_is_one_line_until_asked_for() {
    let home = indexed();
    let full = requirements(home.path(), &["Back-Channel Logout §2.6", "--related"]);
    let short = requirements(home.path(), &["Back-Channel Logout §2.6"]);
    assert_eq!(group(&short, "2.6"), group(&full, "2.6"));
    let count = group(&full, "2.4")["statements"].as_array().unwrap().len();
    assert!(count > 5, "{count}");
    let token = group(&short, "2.4");
    assert_eq!(token["relation"], "referenced");
    assert_eq!(token["statement_count"], count);
    assert_eq!(token["statements"], serde_json::json!([]));
    assert_eq!(group(&full, "2.4")["statement_count"], count);

    let human = stdout(&codecite(
        home.path(),
        &["requirements", "specs", "Back-Channel Logout §2.6"],
    ));
    let pinned = "openid-connect-backchannel-1_0@sha256:3b5c933d5269";
    let tail = format!(
        "\n\nRelated sections (--related prints their rules):\n\
         {pinned}#section-2.4 · Logout Token (referenced) · {count} rules\n"
    );
    assert!(human.ends_with(&tail), "{human}");
    assert!(human.contains("  [MUST] Upon receiving"), "{human}");
    assert!(!human.contains("exp: REQUIRED."), "{human}");

    // RFC 6749 §2.3: the subsection in full, the token endpoint a line.
    let human = stdout(&codecite(
        home.path(),
        &["requirements", "specs", "RFC 6749 §2.3"],
    ));
    assert!(human.contains("client_id: REQUIRED."), "{human}");
    let related: Vec<&str> = human
        .lines()
        .skip_while(|line| !line.starts_with("Related sections"))
        .skip(1)
        .collect();
    assert!(!related.is_empty(), "{human}");
    for line in &related {
        assert!(line.starts_with("rfc6749@sha256:"), "{line}");
        assert!(
            line.ends_with(" rules") || line.ends_with(" 1 rule"),
            "{line}"
        );
    }
    assert!(
        related
            .iter()
            .any(|l| l.contains("#section-3.2 · Token Endpoint (context) · ")),
        "{human}"
    );
}

/// An enclosing section is in full without `--related`: RFC 6749 §2.3's
/// rule on authentication methods governs §2.3.1.
#[test]
fn an_enclosing_section_is_in_full_by_default() {
    let home = indexed();
    let result = requirements(home.path(), &["RFC 6749 §2.3.1"]);
    let enclosing = group(&result, "2.3");
    assert_eq!(enclosing["relation"], "enclosing");
    assert!(holds(
        enclosing,
        "MUST NOT use more than one authentication method"
    ));
    assert_eq!(
        enclosing["statement_count"],
        enclosing["statements"].as_array().unwrap().len()
    );
    // The token endpoint, context, is a counted line.
    let context = group(&result, "3.2");
    assert_eq!(context["statements"], serde_json::json!([]));
    assert!(context["statement_count"].as_u64().unwrap() > 0);
}

/// A rule from a definition whose text starts with no keyword names its
/// term, as a `REQUIRED.` row always has: RFC 6749 §5.2's error codes.
#[test]
fn a_rule_from_a_definition_names_its_term() {
    let home = indexed();
    let result = requirements(home.path(), &["RFC 6749 §5.2"]);
    let asked = group(&result, "5.2");
    let rule = asked["statements"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["text"].as_str().unwrap().starts_with("invalid_client: "))
        .unwrap_or_else(|| panic!("{asked:#}"));
    assert_eq!(rule["kind"], "row");
    assert!(
        rule["text"]
            .as_str()
            .unwrap()
            .starts_with("invalid_client: If the client attempted to authenticate via"),
        "{rule:#}"
    );
    // A row with its keyword first is as it was.
    let result = requirements(home.path(), &["RFC 6749 §4.1.3"]);
    assert!(holds(
        group(&result, "4.1.3"),
        "code: REQUIRED. The authorization code"
    ));
}

#[test]
fn rfc_6749_2_3_lays_out_its_rules() {
    let home = indexed();
    let result = requirements(home.path(), &["RFC 6749 §2.3", "--related"]);
    assert!(
        holds(
            group(&result, "2.3"),
            "MUST NOT use more than one authentication method"
        ),
        "{:?}",
        sections(&result)
    );
    let password = group(&result, "2.3.1");
    assert_eq!(password["relation"], "subsection");
    assert!(holds(password, "MUST NOT be included in the request URI"));
    assert!(holds(password, "client_id: REQUIRED."));
    // §3.2.1 names §2.3 (and shares its title, which is no reference);
    // its enclosing §3.2, the token endpoint, holds the rule on repeated
    // parameters.
    assert_eq!(group(&result, "3.2.1")["relation"], "referring");
    let endpoint = group(&result, "3.2");
    assert_eq!(endpoint["relation"], "context");
    assert!(holds(endpoint, "MUST NOT be included more than once"));
    // Statements cite their own section, MUSTs first.
    let first = &group(&result, "2.3")["statements"][0];
    assert!(
        first["citation"]
            .as_str()
            .unwrap()
            .ends_with("#section-2.3")
    );
    assert!(
        first["keywords"]
            .as_array()
            .unwrap()
            .iter()
            .any(|k| k.as_str().unwrap().starts_with("MUST"))
    );
}

/// RFC 7636 §4.5 and RFC 6749 §10.16 have headings that wrap onto a second
/// line. Each keeps its body, so its rules are listed (#506).
#[test]
fn a_section_whose_heading_wraps_lists_its_rules() {
    // §4.5 and §4.6 cut from RFC 7636's page, pinned by the cut's own hash.
    let page = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../codecite-spec/tests/fixtures/spec/rfc7636-wrapped-heading.html");
    let home = indexed_pages(&[(
        "rfc7636",
        "1a72d704ed7f6282081decd2fb435f1a3fcd44cf963cfd0cbbc97aa217141280",
        "PKCE",
        page,
    )]);
    let result = requirements(home.path(), &["RFC 7636 §4.5"]);
    assert!(
        result["citation"]
            .as_str()
            .unwrap()
            .ends_with("#section-4.5"),
        "{result:#}"
    );
    assert_eq!(
        result["title"],
        "Client Sends the Authorization Code and the Code Verifier to the Token Endpoint"
    );
    let asked = group(&result, "4.5");
    assert_eq!(asked["relation"], "asked");
    assert!(holds(asked, "REQUIRED. Code verifier"), "{asked:#}");
    assert!(
        holds(asked, "endpoint MUST use to verify the \"code_verifier\""),
        "{asked:#}"
    );

    // The whole page of RFC 6749.
    let home = indexed();
    let result = requirements(home.path(), &["RFC 6749 §10.16"]);
    assert_eq!(
        result["title"],
        "Misuse of Access Token to Impersonate Resource Owner in Implicit Flow"
    );
    assert!(
        holds(
            group(&result, "10.16"),
            "MUST NOT use the implicit flow without"
        ),
        "{:?}",
        sections(&result)
    );
}

#[test]
fn a_subsection_takes_in_what_governs_its_enclosing_sections() {
    let home = indexed();
    // Agents ask for the subsection; the token endpoint's rule hangs off
    // §2.3, which §3.2.1 names.
    let result = requirements(home.path(), &["RFC 6749 §2.3.1", "--related"]);
    let order: Vec<&str> = sections(&result);
    assert!(order[0].ends_with("#section-2.3.1"), "{order:?}");
    assert_eq!(group(&result, "2.3.1")["relation"], "asked");
    assert_eq!(group(&result, "2.3")["relation"], "enclosing");
    assert!(holds(
        group(&result, "2.3"),
        "MUST NOT use more than one authentication method"
    ));
    assert_eq!(group(&result, "3.2")["relation"], "context");
    assert!(holds(
        group(&result, "3.2"),
        "MUST NOT be included more than once"
    ));
    // A sibling of the subsection is not taken in, nor the top-level §2.
    for number in ["2.3.2", "2"] {
        let anchor = format!("#section-{number}");
        assert!(!order.iter().any(|c| c.ends_with(&anchor)), "{order:?}");
    }
}

#[test]
fn a_shared_title_is_not_a_reference() {
    // §4.1.3, §4.3.2 and §4.4.2 are each "Access Token Request", for three
    // grants: the other grants' rules don't govern §4.1.3.
    let home = indexed();
    let result = requirements(home.path(), &["RFC 6749 §4.1.3"]);
    let order = sections(&result);
    for number in ["4.3.2", "4.4.2"] {
        let anchor = format!("#section-{number}");
        assert!(!order.iter().any(|c| c.ends_with(&anchor)), "{order:?}");
    }
}

#[test]
fn a_section_under_a_top_level_one_does_not_balloon() {
    // §2.6's only ancestor is the top-level §2, whose links are the whole
    // chapter's: they are not taken in.
    let home = indexed();
    let result = requirements(home.path(), &["Back-Channel Logout §2.6"]);
    let order = sections(&result);
    assert_eq!(order.len(), 2, "{order:?}");
    assert!(order[1].ends_with("#section-2.4"), "{order:?}");
}

#[test]
fn a_topic_and_a_document_pick_the_section() {
    let home = indexed();
    let result = requirements(
        home.path(),
        &[
            "--topic",
            "logout token validation",
            "--document",
            "Back-Channel Logout",
        ],
    );
    assert!(
        result["citation"]
            .as_str()
            .unwrap()
            .ends_with("#section-2.6"),
        "{result:#}"
    );
    // A document as citations write it, not only by name or alias.
    let result = requirements(
        home.path(),
        &["--topic", "client password", "--document", "RFC 6749"],
    );
    assert!(
        result["citation"].as_str().unwrap().starts_with("rfc6749@"),
        "{}",
        result["citation"]
    );
    // A citation and a topic together are refused, and so is neither.
    let both = codecite(
        home.path(),
        &[
            "requirements",
            "specs",
            "RFC 6749 §2.3",
            "--topic",
            "x",
            "--document",
            "rfc6749",
        ],
    );
    assert!(!both.status.success());
    let neither = codecite(home.path(), &["requirements", "specs"]);
    assert!(!neither.status.success());
}
