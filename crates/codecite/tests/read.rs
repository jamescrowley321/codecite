//! `codecite read` end to end: a corpus indexed from a real git checkout
//! under a temporary `XDG_DATA_HOME`, searched, and its citations read
//! back. Linux only, since other platforms ignore `XDG_DATA_HOME`.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use codecite_core::{
    DEFAULT_MAX_LINES, DEFAULT_MAX_RESULTS, MAX_READ_BYTES, MAX_READ_LINES, MAX_SNIPPET_BYTES,
};

/// The one indexed file: five lines, the third a lone `}` that no chunk
/// holds.
const LIB: &str =
    "pub fn validate(token: &str) -> bool {\n    !token.is_empty()\n}\n\npub fn check() {}\n";

fn git(dir: &Path, args: &[&str]) {
    let status = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args([
            "-c",
            "user.name=codecite",
            "-c",
            "user.email=codecite@example.com",
        ])
        .args(["-c", "commit.gpgsign=false"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

/// A corpus `demo` indexed from a checkout.
struct Demo {
    tmp: tempfile::TempDir,
}

impl Demo {
    /// A corpus of one file, `src/lib.rs`.
    fn new() -> Self {
        Self::with(&[("src/lib.rs", LIB)])
    }

    /// A corpus of `files`, each a path and its text.
    fn with(files: &[(&str, &str)]) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("app");
        fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        for (path, text) in files {
            let path = repo.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "init"]);

        let work = tmp.path().join("work");
        fs::create_dir_all(work.join("corpora")).unwrap();
        fs::write(
            work.join("corpora/demo.toml"),
            format!(
                "name = \"demo\"\n\n[[source]]\nkind = \"local\"\npath = {:?}\n",
                repo.to_str().unwrap()
            ),
        )
        .unwrap();
        let demo = Demo { tmp };
        let indexed = demo.run(&["index", "demo"]);
        assert!(indexed.status.success(), "{}", stderr(&indexed));
        demo
    }

    /// Runs the binary with its data directory in the scratch directory.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_codecite"))
            .current_dir(self.tmp.path().join("work"))
            .env("HOME", self.tmp.path())
            .env("XDG_DATA_HOME", self.tmp.path().join("data"))
            .env("XDG_CACHE_HOME", self.tmp.path().join("cache"))
            .args(args)
            .output()
            .unwrap()
    }

    /// Runs the binary, expects success and parses its JSON output.
    fn json(&self, args: &[&str]) -> serde_json::Value {
        let output = self.run(args);
        assert!(output.status.success(), "{}", stderr(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn read_returns_what_a_search_result_cites() {
    let demo = Demo::new();
    let results = demo.json(&["search", "demo", "validate", "--json"]);
    let citation = results["results"][0]["citation"].as_str().unwrap();
    assert!(citation.ends_with(":src/lib.rs#L1-L3"), "{citation}");
    let read = demo.json(&["read", "demo", citation, "--json"]);
    assert_eq!(read["citation"], citation);
    assert_eq!(read["kind"], "code");
    assert_eq!(read["dirty"], false);
    assert_eq!(read["truncated"], false);
    assert_eq!(
        read["text"],
        "pub fn validate(token: &str) -> bool {\n    !token.is_empty()\n}"
    );
}

#[test]
fn a_citation_from_the_human_search_form_reads_back() {
    let demo = Demo::new();
    let output = demo.run(&["search", "demo", "validate"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    let line = text
        .lines()
        .find(|l| l.starts_with("app@"))
        .unwrap_or_else(|| panic!("{text}"));
    let citation = line.split(" · ").next().unwrap();
    assert!(citation.ends_with(":src/lib.rs#L1-L3"), "{text}");
    let read = demo.json(&["read", "demo", citation, "--json"]);
    assert_eq!(read["kind"], "code");
    assert!(
        read["citation"]
            .as_str()
            .unwrap()
            .starts_with(&citation[..citation.find(':').unwrap()]),
        "{read}"
    );
    assert_eq!(
        read["text"],
        "pub fn validate(token: &str) -> bool {\n    !token.is_empty()\n}"
    );
}

#[test]
fn the_human_form_and_the_line_cap() {
    let demo = Demo::new();
    let results = demo.json(&["search", "demo", "validate", "--json"]);
    let citation = results["results"][0]["citation"].as_str().unwrap();
    // Lines 1 to 5, as an abbreviated commit cites them.
    let (repo, rest) = citation.split_once('@').unwrap();
    let short = format!("{repo}@{}:src/lib.rs#L1-L5", &rest[..7]);
    let output = demo.run(&["read", "demo", &short, "--max-lines", "3"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert!(
        lines[0].starts_with("app@") && lines[0].ends_with("#L1-L5"),
        "{text}"
    );
    assert!(lines[1].starts_with("code · indexed "), "{text}");
    assert_eq!(
        &lines[2..],
        [
            "",
            "1: pub fn validate(token: &str) -> bool {",
            "2:     !token.is_empty()",
            "3: }",
            format!("… (truncated: 3 of 5 lines; --max-lines prints up to {MAX_READ_LINES})")
                .as_str()
        ]
    );
    // JSON carries the same numbers, the first line's among them, and
    // the text without any.
    let read = demo.json(&["read", "demo", &short, "--max-lines", "3", "--json"]);
    assert_eq!(read["start_line"], 1);
    assert_eq!(
        read["text"],
        "pub fn validate(token: &str) -> bool {\n    !token.is_empty()\n}"
    );
    assert_eq!(read["truncated"], true);
    assert_eq!(read["lines"], 3);
    assert_eq!(read["total_lines"], 5);
    assert_eq!(read["max_lines_ceiling"], MAX_READ_LINES);
    assert!(read.get("next").is_none(), "{read}");
    assert!(read.get("numbered").is_none(), "{read}");
    // `--numbered` puts the human form's lines in the JSON's text and says
    // so; the cut is where it was.
    let bare = read;
    let args = ["read", "demo", &short, "--max-lines", "3", "--json"];
    let read = demo.json(&[&args[..], &["--numbered"]].concat());
    assert_eq!(
        read["text"],
        "1: pub fn validate(token: &str) -> bool {\n2:     !token.is_empty()\n3: }"
    );
    assert_eq!(read["numbered"], true);
    for key in [
        "citation",
        "start_line",
        "truncated",
        "lines",
        "total_lines",
    ] {
        assert_eq!(read[key], bare[key], "{key}");
    }
    // The human form is numbered once, with the option or without.
    let numbered = demo.run(&["read", "demo", &short, "--max-lines", "3", "--numbered"]);
    assert_eq!(String::from_utf8(numbered.stdout).unwrap(), text);
    // An uncut read has none of them.
    let read = demo.json(&["read", "demo", &short, "--json"]);
    assert_eq!(read["truncated"], false);
    for key in ["lines", "total_lines", "max_lines_ceiling", "next"] {
        assert!(read.get(key).is_none(), "{key}: {read}");
    }
}

#[test]
fn a_citation_with_no_commit_reads_the_indexed_commit() {
    let demo = Demo::new();
    let results = demo.json(&["search", "demo", "validate", "--json"]);
    let pinned = results["results"][0]["citation"].as_str().unwrap();
    let file = pinned.split_once('#').unwrap().0;

    let output = demo.run(&["read", "demo", "app:src/lib.rs#L4-L5"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    // The header pins the answer to the commit that was read.
    assert_eq!(lines[0], format!("{file}#L4-L5"));
    assert_eq!(&lines[2..], ["", "4:", "5: pub fn check() {}"]);
    let read = demo.json(&["read", "demo", "app:src/lib.rs#L5", "--json"]);
    assert_eq!(read["citation"], format!("{file}#L5"));
    assert_eq!(read["start_line"], 5);
    assert_eq!(read["text"], "pub fn check() {}");

    // A source the corpus lacks is refused as it was.
    let output = demo.run(&["read", "demo", "other:src/lib.rs#L4-L5"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    let pinned_form = demo.run(&["read", "demo", "src/lib.rs#L4-L5"]);
    assert_eq!(
        stderr(&output).replace("other:src/lib.rs", "src/lib.rs"),
        stderr(&pinned_form)
    );
    // A file the source lacks is the pinned citation's error.
    let output = demo.run(&["read", "demo", "app:src/nope.rs#L1"]);
    assert_eq!(output.status.code(), Some(1), "{}", stderr(&output));
    assert!(
        stderr(&output).contains("src/nope.rs"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn a_range_past_the_hard_cap_cites_its_next_part() {
    let total = MAX_READ_LINES + 99;
    let most = MAX_READ_LINES.to_string();
    let long: String = (1..=total).map(|n| format!("// line {n}\n")).collect();
    let demo = Demo::with(&[("src/long.rs", &long)]);
    let found = demo.json(&["grep", "demo", &format!("line {total}"), "--json"]);
    let citation = found["matches"][0]["citation"].as_str().unwrap();
    let file = citation.split_once('#').unwrap().0;
    let all = format!("{file}#L1-L{total}");

    let output = demo.run(&["read", "demo", &all]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        text.lines().last().unwrap(),
        format!(
            "… (truncated: {DEFAULT_MAX_LINES} of {total} lines; --max-lines prints up to {MAX_READ_LINES}; next: {file}#L{}-L{total})",
            DEFAULT_MAX_LINES + 1
        )
    );
    let read = demo.json(&["read", "demo", &all, "--max-lines", &most, "--json"]);
    assert_eq!(read["lines"], MAX_READ_LINES);
    assert_eq!(read["total_lines"], total);
    assert!(read.get("max_lines_ceiling").is_none(), "{read}");
    let next = read["next"].as_str().unwrap();
    assert_eq!(next, format!("{file}#L{}-L{total}", MAX_READ_LINES + 1));
    // The next citation reads the rest, uncut.
    let rest = demo.json(&["read", "demo", next, "--max-lines", &most, "--json"]);
    assert_eq!(rest["truncated"], false);
    let text = rest["text"].as_str().unwrap();
    assert!(
        text.starts_with(&format!("// line {}\n", MAX_READ_LINES + 1)),
        "{text}"
    );
    assert!(text.ends_with(&format!("\n// line {total}")), "{text}");
}

#[test]
fn errors_name_the_problem() {
    let demo = Demo::new();
    let results = demo.json(&["search", "demo", "validate", "--json"]);
    let citation = results["results"][0]["citation"].as_str().unwrap();
    let past_end = citation.replace("#L1-L3", "#L4-L9");
    let cases = [
        (
            vec!["read", "demo", past_end.as_str()],
            "runs past the end of its text, which has 5 lines".to_owned(),
        ),
        (
            vec!["read", "demo", "hello world"],
            "\"hello world\" is not a citation".to_owned(),
        ),
        (
            vec!["read", "demo", "RFC 9449 §4.3"],
            "the corpus has no source or document `rfc9449`; no candidates".to_owned(),
        ),
        (
            vec!["read", "demo", "RFC 9449 §04.3"],
            "section \"04.3\" is not dot-separated numbers".to_owned(),
        ),
        (
            vec!["read", "dmeo", "§4.3"],
            "unknown corpus `dmeo`; known corpora: demo".to_owned(),
        ),
    ];
    for (args, want) in cases {
        let output = demo.run(&args);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr(&output).contains(&want),
            "{args:?}: {}",
            stderr(&output)
        );
    }
}

/// A file whose only line is 1 MiB, as a minified bundle's can be: the
/// largest file the index takes.
fn mebibyte_line() -> String {
    let mut line = "token ".repeat(1024 * 1024 / 6 + 1);
    line.truncate(1024 * 1024);
    line
}

/// A line of two-byte characters after five one-byte ones, so both byte
/// budgets, which are even, fall inside a character.
fn wide_line() -> String {
    format!("wide {}", "é".repeat(MAX_READ_BYTES))
}

#[test]
fn a_mebibyte_line_is_cut_to_the_byte_budgets() {
    let line = mebibyte_line();
    let demo = Demo::with(&[("dist/bundle.txt", &line)]);
    let limit = DEFAULT_MAX_RESULTS.to_string();
    let results = demo.json(&["search", "demo", "token", "--json", "--limit", &limit]);
    let results = results["results"].as_array().unwrap();
    assert!(!results.is_empty());
    for r in results {
        let snippet = r["snippet"].as_str().unwrap();
        assert!(snippet.len() <= MAX_SNIPPET_BYTES, "{}", snippet.len());
        assert!(line.starts_with(snippet));
        assert_eq!(r["snippet_truncated"], true, "{}", r["citation"]);
    }
    let citation = results[0]["citation"].as_str().unwrap();
    assert!(citation.ends_with(":dist/bundle.txt#L1"), "{citation}");

    let read = demo.json(&["read", "demo", citation, "--max-lines", "1", "--json"]);
    let text = read["text"].as_str().unwrap();
    assert!(text.len() <= MAX_READ_BYTES, "{}", text.len());
    assert!(line.starts_with(text));
    assert_eq!(read["truncated"], true);
    // The citation still names the whole line, and reads back the same.
    assert_eq!(read["citation"], citation);
    assert_eq!(
        demo.json(&["read", "demo", citation, "--max-lines", "1", "--json"]),
        read
    );

    // A grep match's line is held to the snippet budget, and cites the
    // same line.
    let grep = demo.json(&["grep", "demo", "^token", "--json"]);
    let m = &grep["matches"][0];
    let matched = m["text"].as_str().unwrap();
    assert!(matched.len() <= MAX_SNIPPET_BYTES, "{}", matched.len());
    assert!(line.starts_with(matched));
    assert_eq!(m["truncated"], true);
    assert_eq!(m["citation"], citation);
}

#[test]
fn a_cut_falls_on_a_character_boundary() {
    let line = wide_line();
    let demo = Demo::with(&[("dist/wide.txt", &line)]);
    let results = demo.json(&["search", "demo", "wide", "--json"]);
    let top = &results["results"][0];
    let snippet = top["snippet"].as_str().unwrap();
    // `wide ` and the `é`s that fit whole: one byte short of the budget.
    assert_eq!(snippet.len(), MAX_SNIPPET_BYTES - 1);
    assert!(line.starts_with(snippet));
    assert_eq!(top["snippet_truncated"], true);

    let citation = top["citation"].as_str().unwrap();
    let read = demo.json(&["read", "demo", citation, "--json"]);
    let text = read["text"].as_str().unwrap();
    assert_eq!(text.len(), MAX_READ_BYTES - 1);
    assert!(line.starts_with(text));
    assert_eq!(read["truncated"], true);

    let grep = demo.json(&["grep", "demo", "wide", "--fixed", "--json"]);
    let matched = grep["matches"][0]["text"].as_str().unwrap();
    assert_eq!(matched.len(), MAX_SNIPPET_BYTES - 1);
    assert!(line.starts_with(matched));
}

#[test]
fn a_heading_reads_by_its_anchor() {
    let readme = "# App\n\nIntro.\n\n## Getting started\n\nRun it.\n";
    let demo = Demo::with(&[("README.md", readme)]);
    let results = demo.json(&["search", "demo", "Run it", "--json"]);
    let citation = results["results"][0]["citation"].as_str().unwrap();
    let (file, _) = citation.split_once('#').unwrap();
    assert!(file.ends_with(":README.md"), "{citation}");

    let read = demo.json(&["read", "demo", &format!("{file}#getting-started"), "--json"]);
    assert_eq!(read["citation"], format!("{file}#L5-L7"));
    assert_eq!(read["kind"], "section");
    assert_eq!(read["title"], "Getting started");
    assert_eq!(read["anchor"], "getting-started");
    assert_eq!(read["text"], "## Getting started\n\nRun it.");
    // The lines it names read back the same.
    assert_eq!(
        demo.json(&["read", "demo", &format!("{file}#L5-L7"), "--json"]),
        read
    );

    let output = demo.run(&["read", "demo", &format!("{file}#getting-startd")]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains(&format!(
            "has no heading #getting-startd; nearest: {file}#getting-started"
        )),
        "{}",
        stderr(&output)
    );
}
