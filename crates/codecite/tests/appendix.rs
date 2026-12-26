//! An appendix is cited like a section, by its letter: `RFC 9449 §A.1`,
//! `RFC 9449 Appendix A`, `rfc9449@sha256:…#section-A.1`. The binary
//! indexes an xml2rfc v3 page and an older plain-text RFC page from a
//! seeded download cache, then reads, searches and greps their appendices.
//! Linux only, since other platforms ignore `XDG_DATA_HOME`.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use serde_json::Value;

/// A document's name, the sha256 of its page, and the page: an xml2rfc v3
/// page whose Appendix A holds A.1, and a plain-text page, in one `<pre>`,
/// with the same shape.
const DOCUMENTS: [(&str, &str, &str); 2] = [
    (
        "rfc9449",
        "136e1666b4530605eb2b576ca2671ac30d50b7b593320e7f0b6f468dbab50af6",
        "../codecite-index/tests/fixtures/spec/rfc-v3.html",
    ),
    (
        "rfc6749",
        "8423f0cc4e3605c4dff903cec7cebafadaf7920359fe3d47bbf3a2ff1cfd0d3c",
        "../codecite-spec/tests/fixtures/spec/rfc-text.html",
    ),
];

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

/// A home with the corpus `specs` indexed: both pages, put in the download
/// cache under their hashes, which the indexer checks.
fn indexed() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let cache = home.path().join("cache/codecite/documents");
    fs::create_dir_all(&cache).unwrap();
    fs::create_dir_all(home.path().join("work/corpora")).unwrap();
    let mut manifest = String::from("name = \"specs\"\n");
    for (name, sha256, page) in DOCUMENTS {
        let page: PathBuf = Path::new(env!("CARGO_MANIFEST_DIR")).join(page);
        fs::copy(page, cache.join(sha256)).unwrap();
        manifest.push_str(&format!(
            "\n[[source]]\nkind = \"document\"\nname = \"{name}\"\n\
             url = \"https://example.invalid/{name}.html\"\nsha256 = \"{sha256}\"\n\
             adapter = \"spec\"\ncurrent = true\n"
        ));
    }
    fs::write(home.path().join("work/corpora/specs.toml"), manifest).unwrap();
    stdout(&codecite(home.path(), &["index", "specs"]));
    home
}

/// `<name>@sha256:<12 hex>#section-<number>` for one of [`DOCUMENTS`].
fn canonical(name: &str, number: &str) -> String {
    let (_, sha256, _) = DOCUMENTS.iter().find(|d| d.0 == name).unwrap();
    format!("{name}@sha256:{}#section-{number}", &sha256[..12])
}

fn read(home: &Path, citation: &str) -> Value {
    let out = codecite(home, &["read", "specs", citation, "--json"]);
    serde_json::from_str(&stdout(&out)).unwrap_or_else(|e| panic!("{citation}: {e}"))
}

#[test]
fn the_forms_a_reader_types_read_an_appendix() {
    let home = indexed();
    // A top-level appendix and one nested in it, on an xml2rfc v3 page.
    for (written, number, holds) in [
        ("RFC 9449 §A", "A", "Document History"),
        ("RFC 9449 Appendix A", "A", "Document History"),
        ("RFC 9449 appendix A", "A", "Document History"),
        ("RFC 9449 §A.1", "A.1", "Added nonces."),
        ("RFC 9449 Appendix A.1", "A.1", "Added nonces."),
        ("RFC 9449 appendix A.1", "A.1", "Added nonces."),
        ("RFC9449 Section A.1", "A.1", "Added nonces."),
        ("RFC 9449 § Appendix a.1", "A.1", "Added nonces."),
        // A URL, with the page's own anchor and with the anchors an
        // earlier xml2rfc v3 page has.
        (
            "https://www.rfc-editor.org/rfc/rfc9449.html#appendix-A.1",
            "A.1",
            "Added nonces.",
        ),
        (
            "https://www.rfc-editor.org/rfc/rfc9449.html#section-a.1",
            "A.1",
            "Added nonces.",
        ),
        (
            "https://www.rfc-editor.org/rfc/rfc9449.html#section-appendix.a",
            "A",
            "Document History",
        ),
    ] {
        let result = read(home.path(), written);
        assert_eq!(
            result["citation"],
            canonical("rfc9449", number),
            "{written}"
        );
        assert_eq!(result["kind"], "section", "{written}");
        let text = result["text"].as_str().unwrap();
        assert!(text.contains(holds), "{written}: {text}");
    }
    // The same on a plain-text page.
    for (written, number, holds) in [
        ("RFC 6749 Appendix A", "A", "Augmented Backus-Naur Form"),
        ("RFC 6749 §A.1", "A.1", "client-id     = *VSCHAR"),
    ] {
        let result = read(home.path(), written);
        assert_eq!(
            result["citation"],
            canonical("rfc6749", number),
            "{written}"
        );
        let text = result["text"].as_str().unwrap();
        assert!(text.contains(holds), "{written}: {text}");
    }
    // The canonical citation reads back as itself, and so does the page's
    // own anchor.
    let pinned = canonical("rfc9449", "A.1");
    assert_eq!(read(home.path(), &pinned)["citation"], pinned);
    let by_anchor = pinned.replace("#section-A.1", "#appendix-A.1");
    assert_eq!(read(home.path(), &by_anchor)["citation"], pinned);
}

#[test]
fn a_citation_search_or_grep_prints_for_an_appendix_reads_back() {
    let home = indexed();
    let found: Value = serde_json::from_str(&stdout(&codecite(
        home.path(),
        &["search", "specs", "Added nonces", "--json"],
    )))
    .unwrap();
    let wanted = canonical("rfc9449", "A.1");
    let citations: Vec<&str> = found["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["citation"].as_str().unwrap())
        .collect();
    assert!(citations.contains(&wanted.as_str()), "{citations:?}");
    for citation in citations.iter().filter(|c| c.contains("#section-A")) {
        assert_eq!(read(home.path(), citation)["citation"], **citation);
    }

    for (pattern, wanted) in [
        ("Added nonces", canonical("rfc9449", "A.1")),
        ("client-id +=", canonical("rfc6749", "A.1")),
    ] {
        let found: Value = serde_json::from_str(&stdout(&codecite(
            home.path(),
            &["grep", "specs", pattern, "--json"],
        )))
        .unwrap();
        let matches = found["matches"].as_array().unwrap();
        assert_eq!(matches.len(), 1, "{pattern}: {found}");
        assert_eq!(matches[0]["citation"], wanted, "{pattern}");
        let back = read(home.path(), &wanted);
        assert_eq!(back["citation"], wanted);
    }
}

#[test]
fn an_appendix_that_is_not_indexed_is_not_found_like_a_section() {
    let home = indexed();
    let refused = |command: &str, citation: &str| {
        let out = codecite(home.path(), &[command, "specs", citation]);
        assert!(!out.status.success(), "{command} {citation}");
        String::from_utf8(out.stderr).unwrap()
    };
    let pinned = canonical("rfc9449", "");
    let document = pinned.strip_suffix("#section-").unwrap();
    for command in ["read", "requirements"] {
        // A missing numbered section, then a missing appendix section:
        // the same error, each with the nearest sections first.
        let section = refused(command, "RFC 9449 §4.9");
        let nearest = format!("{document} has no section 4.9; nearest: {pinned}4, ");
        assert!(section.contains(&nearest), "{command}: {section}");
        let appendix = refused(command, "RFC 9449 §A.9");
        let nearest = format!("{document} has no section A.9; nearest: {pinned}A, {pinned}A.1, ");
        assert!(appendix.contains(&nearest), "{command}: {appendix}");
        // An appendix the page doesn't have at all.
        let none = refused(command, "RFC 9449 Appendix Z");
        let missing = format!("{document} has no section Z; nearest: ");
        assert!(none.contains(&missing), "{command}: {none}");
    }
}

#[test]
fn a_link_to_an_appendix_by_its_earlier_v3_anchor_is_checked() {
    let home = indexed();
    let cite = |link: &str| -> Value {
        let out = codecite(home.path(), &["cite", "specs", link, "--json"]);
        serde_json::from_str(&stdout(&out)).unwrap_or_else(|e| panic!("{link}: {e}"))
    };
    let page = "https://www.rfc-editor.org/rfc/rfc9449.html";
    for (link, number) in [
        (format!("[RFC 9449 §A.1]({page}#section-a.1)"), "A.1"),
        (format!("[§A]({page}#section-appendix.a)"), "A"),
    ] {
        let result = cite(&link);
        assert_eq!(result["resolved"], true, "{link}: {result}");
        assert_eq!(result["citation"], canonical("rfc9449", number), "{link}");
    }
    // The text and the anchor disagree, and an appendix the page lacks.
    for (link, code) in [
        (
            format!("[RFC 9449 §A]({page}#section-a.1)"),
            "anchor_label_mismatch",
        ),
        (
            format!("[RFC 9449 §A.9]({page}#section-a.9)"),
            "no_such_section",
        ),
    ] {
        let result = cite(&link);
        assert_eq!(result["resolved"], false, "{link}: {result}");
        assert!(result.to_string().contains(code), "{link}: {result}");
    }
    // `read` reports the missing one as it does a missing section.
    let out = codecite(
        home.path(),
        &["read", "specs", &format!("{page}#section-a.9")],
    );
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("has no section A.9; nearest: "), "{stderr}");
}

#[test]
fn requirements_takes_an_appendix_citation() {
    let home = indexed();
    for written in [
        "RFC 9449 §A.1",
        "RFC 9449 Appendix A",
        "RFC 6749 appendix A.1",
    ] {
        let out = codecite(home.path(), &["requirements", "specs", written, "--json"]);
        let result: Value = serde_json::from_str(&stdout(&out)).unwrap();
        let asked: Vec<&str> = result["sections"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|g| g["relation"] == "asked")
            .map(|g| g["citation"].as_str().unwrap())
            .collect();
        let (doc, number) = match written {
            "RFC 9449 §A.1" => ("rfc9449", "A.1"),
            "RFC 9449 Appendix A" => ("rfc9449", "A"),
            _ => ("rfc6749", "A.1"),
        };
        assert_eq!(asked, [canonical(doc, number)], "{written}: {result}");
    }
}
