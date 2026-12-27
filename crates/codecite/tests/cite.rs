//! `codecite cite` end to end: the real binary checking citations against a
//! fixture corpus written through `Store` under a temporary
//! `XDG_DATA_HOME`. Linux only, since other platforms ignore
//! `XDG_DATA_HOME`.
#![cfg(target_os = "linux")]

use std::path::Path;
use std::process::{Command, Output};

use codecite_core::{ChunkRecord, CiteOptions, DocumentRecord, Keyword, SourceRecord, Store};
use codecite_spec::SpecAliases;
use serde_json::{Value, json};

const RFC9449: &str = "1a2b3c4d5e6f00000000000000000000000000000000000000000000000000ff";
const CORE: &str = "c0de00000000000000000000000000000000000000000000000000000000c0de";
const RFC2616: &str = "2616000000000000000000000000000000000000000000000000000000002616";
const PINNED: &str = "rfc9449@sha256:1a2b3c4d5e6f";
const CORE_PINNED: &str = "openid-connect-core-1_0@sha256:c0de00000000";
const HEAD: &str = "0123456789abcdef0123456789abcdef01234567";

fn document<'a>(name: &'a str, revision: &'a str) -> SourceRecord<'a> {
    SourceRecord {
        name,
        kind: "document",
        url: "https://example.com",
        revision,
        is_current: true,
        obsoleted_by: None,
        updated_by: None,
        role_globs: None,
    }
}

fn section<'a>(number: &'a str, anchor: &'a str, text: &'a str) -> ChunkRecord<'a> {
    ChunkRecord {
        kind: "section",
        start_line: 1,
        end_line: 1,
        text,
        number: Some(number),
        anchor: Some(anchor),
        title: Some(text),
        parent: None,
        strength: &[],
        symbol: None,
        test: false,
    }
}

fn step<'a>(number: &'a str, parent: usize, text: &'a str) -> ChunkRecord<'a> {
    ChunkRecord {
        kind: "step",
        anchor: None,
        title: None,
        parent: Some(parent),
        strength: &[Keyword::Must],
        ..section(number, "", text)
    }
}

fn heading<'a>(anchor: &'a str, title: &'a str, lines: (u32, u32)) -> ChunkRecord<'a> {
    ChunkRecord {
        start_line: lines.0,
        end_line: lines.1,
        number: None,
        ..section("", anchor, title)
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

/// A data home holding the corpus `demo`: a repository `app` with a
/// README, RFC 9449 at two versions, OIDC Core, and RFC 2616, obsoleted by
/// RFC 9110, which is not in it. RFC 9449 and Core both have a §4.3.
fn data_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("codecite");
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::open_read_write(&dir.join("demo.db")).unwrap();
    let app = store
        .upsert_source(&SourceRecord {
            kind: "local",
            ..document("app", HEAD)
        })
        .unwrap();
    let readme = DocumentRecord {
        language: Some("markdown"),
        text: Some("# App\nIntro.\n## Install\nRun it.\n"),
        ..spec(
            "README.md",
            vec![
                heading("app", "App", (1, 2)),
                heading("install", "Install", (3, 4)),
            ],
        )
    };
    store.write_document(app, &readme).unwrap();
    let rfc = store.upsert_source(&document("rfc9449", RFC9449)).unwrap();
    let chunks = vec![
        section("4.3", "section-4.3", "Checking DPoP Proofs"),
        step("1", 0, "1. There is not more than one DPoP header."),
        step("2", 0, "2. The DPoP header is a single well-formed JWT."),
    ];
    store.write_document(rfc, &spec("rfc9449", chunks)).unwrap();
    let old = "a".repeat(64);
    let older = store
        .upsert_source(&SourceRecord {
            is_current: false,
            ..document("rfc9449", &old)
        })
        .unwrap();
    let chunks = vec![section("4.3", "section-4.3", "Checking DPoP Proofs")];
    store
        .write_document(older, &spec("rfc9449", chunks))
        .unwrap();
    let core = store
        .upsert_source(&document("openid-connect-core-1_0", CORE))
        .unwrap();
    let chunks = vec![
        section("3.1.3.6", "CodeIDToken", "ID Token"),
        section("3.1.3.7", "IDTokenValidation", "ID Token Validation"),
        step("13", 1, "13. If the auth_time Claim was requested, ..."),
        section("4.3", "section-4.3", "Unrelated"),
        section("A", "appendix-A", "Authorization Examples"),
    ];
    store
        .write_document(core, &spec("openid-connect-core-1_0", chunks))
        .unwrap();
    let obsolete = store
        .upsert_source(&SourceRecord {
            obsoleted_by: Some("rfc9110"),
            ..document("rfc2616", RFC2616)
        })
        .unwrap();
    let chunks = vec![section("14.9", "section-14.9", "Cache-Control")];
    store
        .write_document(obsolete, &spec("rfc2616", chunks))
        .unwrap();
    let aliases: SpecAliases = [("OIDC Core", "openid-connect-core-1_0")]
        .into_iter()
        .collect();
    store.set_aliases(aliases.iter()).unwrap();
    store.set_indexed_at(30).unwrap();
    home
}

fn run(home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_codecite"))
        .env("HOME", home)
        .env("XDG_DATA_HOME", home)
        .args(args)
        .output()
        .unwrap()
}

/// Runs `codecite cite demo <citation> --json`, expects success, and checks
/// that it prints what `Store::cite` returns.
fn cite(home: &Path, citation: &str) -> Value {
    let output = run(home, &["cite", "demo", citation, "--json"]);
    assert!(output.status.success(), "{citation}: {}", stderr(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let store = Store::open_corpus(&home.join("codecite"), "demo").unwrap();
    let direct = codecite_spec::cite(&store, citation, &CiteOptions::default()).unwrap();
    let direct = serde_json::to_value(store.answer(direct).unwrap()).unwrap();
    // Compact, with sorted keys, as `read --json` prints.
    assert_eq!(stdout, format!("{direct}\n"), "{citation}");
    direct
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_clean_citation_resolves_with_no_findings() {
    let home = data_home();
    let r = cite(home.path(), "OIDC Core §3.1.3.7 step 13");
    assert_eq!(r["resolved"], true);
    assert_eq!(
        r["citation"],
        format!("{CORE_PINNED}#section-3.1.3.7/step-13")
    );
    assert_eq!(r["kind"], "step");
    assert_eq!(r["strength"], json!(["MUST"]));
    assert_eq!(r["text"], "13. If the auth_time Claim was requested, ...");
    assert_eq!(r["findings"], json!([]));
    assert!(r.get("candidates").is_none() && r.get("superseded_by").is_none());
}

#[test]
fn lines_with_no_commit_resolve_pinned_to_the_indexed_commit() {
    let home = data_home();
    let r = cite(home.path(), "app:README.md#L1-L2");
    assert_eq!(r["resolved"], true);
    assert_eq!(r["citation"], format!("app@{HEAD}:README.md#L1-L2"));
    assert_eq!(r["findings"], json!([]));
    assert_eq!(r, cite(home.path(), "app@0123456:README.md#L1-L2"));
}

#[test]
fn a_repository_file_resolves_by_lines_or_anchor() {
    let home = data_home();
    let r = cite(home.path(), "app@0123456:README.md#L2");
    assert_eq!(r["resolved"], true);
    assert_eq!(r["citation"], format!("app@{HEAD}:README.md#L2"));
    assert_eq!(r["kind"], "code");
    assert_eq!(r["text"], "Intro.");
    assert!(r.get("anchor").is_none() && r.get("title").is_none());
    let r = cite(home.path(), "app@0123456:README.md#install");
    assert_eq!(r["citation"], format!("app@{HEAD}:README.md#L3-L4"));
    assert_eq!(r["kind"], "section");
    assert_eq!(
        (&r["title"], &r["anchor"]),
        (&json!("Install"), &json!("install"))
    );
    assert_eq!(r["text"], "## Install\nRun it.");
    assert_eq!(r["findings"], json!([]));
}

#[test]
fn findings_are_a_successful_check() {
    let home = data_home();
    let url = "https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation";
    let mismatch = format!("[OIDC Core §3.1.3.6]({url})");
    for (citation, kind) in [
        ("RFC 9449 §4.9", "no_such_section"),
        ("RFC 9449 §4.3 step 9", "no_such_step"),
        ("§4.3", "ambiguous_document"),
        (mismatch.as_str(), "anchor_label_mismatch"),
    ] {
        let r = cite(home.path(), citation);
        assert_eq!(r["resolved"], false, "{citation}");
        assert!(r.get("citation").is_none(), "{citation}");
        assert_eq!(r["findings"][0]["type"], kind, "{citation}: {r}");
        assert!(!r["candidates"].as_array().unwrap().is_empty(), "{r}");
    }
    let r = cite(home.path(), &mismatch);
    assert_eq!(
        r["findings"][0],
        json!({
            "type": "anchor_label_mismatch",
            "label": "OIDC Core §3.1.3.6",
            "label_citation": format!("{CORE_PINNED}#section-3.1.3.6"),
            "url": url,
            "url_citation": format!("{CORE_PINNED}#section-3.1.3.7"),
        })
    );
    // A link whose text and anchor agree resolves.
    let r = cite(home.path(), &format!("[§3.1.3.7 step 13]({url})"));
    assert_eq!(r["resolved"], true);
    assert_eq!(r["findings"], json!([]));
}

#[test]
fn a_document_resolves_by_its_own_name() {
    let home = data_home();
    for (written, target) in [
        ("openid-connect-core-1_0 §3.1.3.7 step 13", "/step-13"),
        ("openid-connect-core-1_0 Section 3.1.3.7", ""),
        ("OpenID-Connect-Core-1_0 3.1.3.7(13)", "/step-13"),
    ] {
        let r = cite(home.path(), written);
        assert_eq!(r["resolved"], true, "{written}");
        assert_eq!(
            r["citation"],
            format!("{CORE_PINNED}#section-3.1.3.7{target}"),
            "{written}"
        );
        assert_eq!(r["findings"], json!([]), "{written}");
    }
    for written in [
        "openid-connect-core-1_0 Appendix A",
        "openid-connect-core-1_0 §A",
    ] {
        let r = cite(home.path(), written);
        assert_eq!(r["resolved"], true, "{written}");
        assert_eq!(
            r["citation"],
            format!("{CORE_PINNED}#section-A"),
            "{written}"
        );
        assert_eq!(r["findings"], json!([]), "{written}");
    }
}

#[test]
fn a_bare_section_in_one_document_resolves() {
    let home = data_home();
    let r = cite(home.path(), "§3.1.3.7 step 13");
    assert_eq!(
        r["citation"],
        format!("{CORE_PINNED}#section-3.1.3.7/step-13")
    );
}

#[test]
fn superseded_versions_and_documents_say_what_replaces_them() {
    let home = data_home();
    let r = cite(home.path(), "rfc9449@sha256:aaaaaaaaaaaa#section-4.3");
    assert_eq!(r["resolved"], true);
    assert_eq!(r["superseded_by"], PINNED);
    let r = cite(home.path(), "RFC 2616 §14.9");
    assert_eq!(r["superseded_by"], "rfc9110");
}

#[test]
fn the_human_form() {
    let home = data_home();
    let output = run(home.path(), &["cite", "demo", "RFC 9449 §4.3 step 9"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        format!(
            "unresolved
no_such_step: {PINNED}#section-4.3 has no step 9
candidates:
  {PINNED}#section-4.3/step-2
  {PINNED}#section-4.3/step-1
"
        )
    );
    let output = run(home.path(), &["cite", "demo", "RFC 2616 §14.9"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[0], "rfc2616@sha256:261600000000#section-14.9");
    assert!(lines[1].starts_with("section · Cache-Control · indexed "));
    assert_eq!(&lines[2..], ["superseded by rfc9110", "", "Cache-Control"]);
}

#[test]
fn errors_exit_non_zero() {
    let home = data_home();
    for (args, want) in [
        (
            vec!["cite", "demo", "app@0123456:README.md#instal"],
            "README.md has no heading #instal; nearest:",
        ),
        (vec!["cite", "demo", "hello world"], "is not a citation"),
        (
            vec!["cite", "demo", "RFC 9999 §1"],
            "no source or document `rfc9999`",
        ),
        (
            vec!["cite", "dmeo", "§4.3"],
            "unknown corpus `dmeo`; known corpora: demo",
        ),
    ] {
        let output = run(home.path(), &args);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr(&output).contains(want),
            "{args:?}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn a_stale_index_is_refused_unless_allowed() {
    let home = data_home();
    rusqlite::Connection::open(home.path().join("codecite/demo.db"))
        .unwrap()
        .execute(
            "UPDATE meta SET value = '2000-01-01T00:00:00Z' WHERE key = 'indexed_at'",
            [],
        )
        .unwrap();
    let output = run(home.path(), &["cite", "demo", "RFC 9449 §4.3"]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("re-run codecite index"),
        "{}",
        stderr(&output)
    );
    let output = run(
        home.path(),
        &["cite", "demo", "RFC 9449 §4.3", "--allow-stale", "--json"],
    );
    assert!(output.status.success(), "{}", stderr(&output));
}

/// Runs `codecite cite check demo <args>` in `dir`.
fn check(home: &Path, dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_codecite"))
        .env("HOME", home)
        .env("XDG_DATA_HOME", home)
        .current_dir(dir)
        .args(["cite", "check", "demo"])
        .args(args)
        .output()
        .unwrap()
}

fn write(dir: &Path, path: &str, contents: &[u8]) {
    let path = dir.join(path);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, contents).unwrap();
}

#[test]
fn check_passes_a_tree_whose_citations_resolve() {
    let home = data_home();
    let tree = tempfile::tempdir().unwrap();
    let url = "https://openid.net/specs/openid-connect-core-1_0.html#IDTokenValidation";
    write(
        tree.path(),
        "README.md",
        format!("Install: `app@0123456:README.md#install`.\nSee [OIDC Core §3.1.3.7]({url}).\n")
            .as_bytes(),
    );
    write(
        tree.path(),
        "src/lib.rs",
        b"// app@0123456:README.md#L2\nfn a() {}\n",
    );
    // Hidden entries, binary files and links are not read.
    write(tree.path(), ".git/notes.md", b"app@0123456:gone.rs#L1\n");
    std::os::unix::fs::symlink(
        tree.path().join(".git/notes.md"),
        tree.path().join("linked.md"),
    )
    .unwrap();
    // Files that are not text are skipped, and the summary counts them.
    write(tree.path(), "logo.png", b"\0app@0123456:gone.rs#L1\n");
    write(
        tree.path(),
        "latin1.md",
        b"caf\xe9 app@0123456:gone.rs#L1\n",
    );
    let mut big = b"app@0123456:gone.rs#L1\n".repeat(50_000);
    big.truncate(1024 * 1024 + 1);
    write(tree.path(), "big.md", &big);
    let output = check(home.path(), tree.path(), &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "3 citations in 2 files: 0 failed; 3 files skipped \
         (1 over 1 MiB, 1 not UTF-8, 1 holding a NUL byte)\n"
    );
    let output = check(home.path(), tree.path(), &["--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        report["skipped"],
        json!([
            {"path": "./big.md", "reason": "over_1_mib"},
            {"path": "./latin1.md", "reason": "not_utf8"},
            {"path": "./logo.png", "reason": "nul_byte"},
        ])
    );

    // A file named on the command line that can't be read as text is an
    // error: the check could not be made.
    let output = check(home.path(), tree.path(), &["README.md", "latin1.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("latin1.md is not UTF-8"),
        "{}",
        stderr(&output)
    );
    assert!(output.stdout.is_empty());
    // Named after a directory that holds it, it is still named.
    let output = check(home.path(), tree.path(), &[".", "latin1.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));

    // A control character in a path is escaped in an error, as on stdout.
    write(tree.path(), "x\n::error::x.md", b"caf\xe9\n");
    let output = check(home.path(), tree.path(), &["x\n::error::x.md"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    let err = stderr(&output);
    assert!(err.contains("x\\u{a}::error::x.md is not UTF-8"), "{err}");
    assert!(!err.lines().any(|l| l.starts_with("::")), "{err}");
}

/// Runs `codecite cite check demo --files0-from - <args>` in `dir` with
/// `input` on stdin.
fn check_stdin(home: &Path, dir: &Path, input: &[u8], args: &[&str]) -> Output {
    use std::io::Write as _;
    let mut child = Command::new(env!("CARGO_BIN_EXE_codecite"))
        .env("HOME", home)
        .env("XDG_DATA_HOME", home)
        .current_dir(dir)
        .args(["cite", "check", "demo", "--files0-from", "-"])
        .args(args)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn check_reads_nul_separated_paths_from_stdin() {
    let home = data_home();
    let tree = tempfile::tempdir().unwrap();
    write(tree.path(), "a.md", b"app@0123456:README.md#L2\n");
    write(tree.path(), "b c.md", b"app@0123456:gone.rs#L1\n");
    write(tree.path(), "unlisted.md", b"app@0123456:gone.rs#L1\n");
    let output = check_stdin(home.path(), tree.path(), b"a.md\0b c.md\0", &["--json"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        (&report["files"], &report["citations"], &report["failed"]),
        (&json!(2), &json!(2), &json!(1))
    );
    assert_eq!(report["problems"][0]["path"], "b c.md");

    // No paths is no files, not the whole tree.
    let output = check_stdin(home.path(), tree.path(), b"", &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert_eq!(
        String::from_utf8(output.stdout).unwrap(),
        "0 citations in 0 files: 0 failed\n"
    );

    // A missing listed file can't be checked.
    let output = check_stdin(home.path(), tree.path(), b"gone.md\0", &[]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
}

#[test]
fn check_fails_on_each_citation_that_does_not_hold_up() {
    let home = data_home();
    let tree = tempfile::tempdir().unwrap();
    write(
        tree.path(),
        "docs/a.md",
        format!(
            "Gone: app@0123456:src/gone.rs#L1\n\
             rfc2616@sha256:261600000000#section-14.9\n\
             {PINNED}#section-9.9 and {PINNED}#section-4.3\n"
        )
        .as_bytes(),
    );
    let output = check(home.path(), tree.path(), &["docs"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let stdout = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = stdout.lines().collect();
    assert!(
        lines[0].starts_with("docs/a.md:1:7: app@0123456:src/gone.rs#L1 · no_such_file: "),
        "{stdout}"
    );
    assert_eq!(
        lines[1],
        "docs/a.md:2:1: rfc2616@sha256:261600000000#section-14.9 · superseded by rfc9110"
    );
    assert_eq!(
        lines[2],
        format!(
            "docs/a.md:3:1: {PINNED}#section-9.9 · no_such_section: {PINNED} has no section 9.9"
        )
    );
    assert!(
        lines[3].starts_with(&format!("  {PINNED}#section-")),
        "{stdout}"
    );
    assert_eq!(*lines.last().unwrap(), "4 citations in 1 file: 3 failed");

    // A file named twice is read once.
    let output = check(home.path(), tree.path(), &["docs", "docs/a.md", "."]);
    let twice = String::from_utf8(output.stdout).unwrap();
    assert_eq!(twice, stdout);

    // A superseded version can be let through.
    let output = check(
        home.path(),
        tree.path(),
        &["docs/a.md", "--allow-superseded"],
    );
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(!stdout.contains("superseded"), "{stdout}");
    assert!(
        stdout.ends_with("4 citations in 1 file: 2 failed\n"),
        "{stdout}"
    );

    // The JSON holds the same.
    let output = check(home.path(), tree.path(), &["docs", "--json"]);
    assert_eq!(output.status.code(), Some(1));
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        (&report["files"], &report["citations"], &report["failed"]),
        (&json!(1), &json!(4), &json!(3))
    );
    assert_eq!(
        report["problems"][1],
        json!({
            "path": "docs/a.md",
            "line": 2,
            "column": 1,
            "citation": "rfc2616@sha256:261600000000#section-14.9",
            "problem": "superseded",
            "resolved": "rfc2616@sha256:261600000000#section-14.9",
            "superseded_by": "rfc9110",
        })
    );
    assert_eq!(report["problems"][0]["problem"], "refused");
    assert_eq!(report["problems"][0]["kind"], "no_such_file");
    assert_eq!(report["problems"][2]["problem"], "unresolved");
    assert_eq!(
        report["problems"][2]["findings"][0]["type"],
        "no_such_section"
    );

    // A path that starts with `::` is not read as a CI workflow command.
    write(tree.path(), "::error x.md", b"app@0123456:src/gone.rs#L1\n");
    let output = check(home.path(), tree.path(), &["::error x.md"]);
    assert_eq!(output.status.code(), Some(1));
    let stdout = String::from_utf8(output.stdout).unwrap();
    assert!(stdout.starts_with("./::error x.md:1:1: "), "{stdout}");
    // Nor is one that starts with whitespace before the `::`.
    for name in [" ::error x.md", "\t::error x.md"] {
        write(tree.path(), name, b"app@0123456:src/gone.rs#L1\n");
        let output = check(home.path(), tree.path(), &[name]);
        let stdout = String::from_utf8(output.stdout).unwrap();
        assert!(stdout.starts_with(&format!("./{name}:1:1: ")), "{stdout}");
    }
}

#[test]
fn check_refuses_a_stale_index_or_a_missing_path() {
    let home = data_home();
    let tree = tempfile::tempdir().unwrap();
    write(tree.path(), "a.md", b"app@0123456:README.md#L2\n");
    // Not being able to check exits 2, apart from a citation failing (1).
    let output = check(home.path(), tree.path(), &["nowhere"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(stderr(&output).contains("nowhere"), "{}", stderr(&output));
    let fifo = tree.path().join("fifo");
    assert!(
        Command::new("mkfifo")
            .arg(&fifo)
            .status()
            .unwrap()
            .success()
    );
    let output = check(home.path(), tree.path(), &["fifo"]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("fifo is not a file or directory"),
        "{}",
        stderr(&output)
    );
    std::fs::remove_file(&fifo).unwrap();

    rusqlite::Connection::open(home.path().join("codecite/demo.db"))
        .unwrap()
        .execute(
            "UPDATE meta SET value = '2000-01-01T00:00:00Z' WHERE key = 'indexed_at'",
            [],
        )
        .unwrap();
    let output = check(home.path(), tree.path(), &[]);
    assert_eq!(output.status.code(), Some(2), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("allow a stale index"),
        "{}",
        stderr(&output)
    );
    let output = check(home.path(), tree.path(), &["--allow-stale"]);
    assert!(output.status.success(), "{}", stderr(&output));
}

#[test]
fn cite_still_takes_one_citation() {
    let home = data_home();
    let output = run(home.path(), &["cite", "demo"]);
    assert_eq!(output.status.code(), Some(2));
    let r = cite(home.path(), "app@0123456:README.md#L2");
    assert_eq!(r["resolved"], true);
}
