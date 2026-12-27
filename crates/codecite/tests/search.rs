//! `codecite search` and `codecite grep` end to end: a corpus indexed from a real git checkout
//! under a temporary `XDG_DATA_HOME`, then searched. Linux only, since other
//! platforms ignore `XDG_DATA_HOME`.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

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

/// A corpus `demo` indexed from a two-file checkout, one file dirty.
struct Demo {
    tmp: tempfile::TempDir,
}

impl Demo {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("app");
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::create_dir_all(repo.join("web")).unwrap();
        git(&repo, &["init", "-q"]);
        fs::write(
            repo.join("src/lib.rs"),
            "pub fn validate(token: &str) -> bool {\n    !token.is_empty()\n}\n",
        )
        .unwrap();
        fs::write(
            repo.join("web/check.ts"),
            "export function checkToken(token) {\n  return validate(token);\n}\n",
        )
        .unwrap();
        fs::write(
            repo.join("README.md"),
            "# Widget\n\nA small widget.\n\n## Install\n\nRun cargo install widget.\n",
        )
        .unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "init"]);
        // An uncommitted edit: results from this file carry `dirty`.
        fs::write(
            repo.join("src/lib.rs"),
            "pub fn validate(token: &str) -> bool {\n    token.len() > 8\n}\n",
        )
        .unwrap();

        Self::indexed(tmp, &repo)
    }

    /// A corpus `demo` of 40 files that each say `gizmo` a different
    /// number of times, half of them tests: more matches than a search's
    /// pre-cut keeps for a few results.
    fn many_matches() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("app");
        fs::create_dir_all(repo.join("src")).unwrap();
        fs::create_dir_all(repo.join("tests")).unwrap();
        git(&repo, &["init", "-q"]);
        for i in 0..40 {
            let dir = if i % 2 == 0 { "src" } else { "tests" };
            let body = format!(
                "pub fn part{i}() {{\n    {}\n    {}\n}}\n",
                "gizmo();".repeat(1 + i % 7),
                "spacer();".repeat(i % 5)
            );
            fs::write(repo.join(format!("{dir}/part{i}.rs")), body).unwrap();
        }
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "init"]);
        Self::indexed(tmp, &repo)
    }

    /// Indexes the checkout `repo` as the corpus `demo`.
    fn indexed(tmp: tempfile::TempDir, repo: &Path) -> Self {
        let work = tmp.path().join("work");
        fs::create_dir_all(work.join("corpora")).unwrap();
        fs::write(
            work.join("corpora/demo.toml"),
            format!(
                "name = \"demo\"\nmax_age_days = 7\n\n[[source]]\nkind = \"local\"\npath = {:?}\n",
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
        self.run_with(&[], args)
    }

    /// [`Demo::run`] with these environment variables set too.
    fn run_with(&self, vars: &[(&str, &str)], args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_codecite"))
            .current_dir(self.tmp.path().join("work"))
            .env("HOME", self.tmp.path())
            .env("XDG_DATA_HOME", self.tmp.path().join("data"))
            .env("XDG_CACHE_HOME", self.tmp.path().join("cache"))
            .envs(vars.iter().copied())
            .args(args)
            .output()
            .unwrap()
    }

    /// Runs `codecite search demo <args> --json` and returns the results it
    /// prints, `{"results": [...]}`.
    fn json(&self, args: &[&str]) -> Vec<serde_json::Value> {
        let mut all = vec!["search", "demo"];
        all.extend(args);
        all.push("--json");
        let output = self.run(&all);
        assert!(output.status.success(), "{}", stderr(&output));
        let mut printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        serde_json::from_value(printed["results"].take()).unwrap()
    }

    fn db(&self) -> PathBuf {
        self.tmp.path().join("data/codecite/demo.db")
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn citations(results: &[serde_json::Value]) -> Vec<&str> {
    results
        .iter()
        .map(|r| r["citation"].as_str().unwrap())
        .collect()
}

#[test]
fn search_prints_cited_results_as_json() {
    let demo = Demo::new();
    let results = demo.json(&["validate"]);
    assert_eq!(results.len(), 2, "{results:#?}");
    let top = &results[0];
    assert_eq!(top["symbol"], "validate");
    assert_eq!(top["kind"], "function");
    assert_eq!(top["dirty"], true);
    assert!(top["indexed_at"].as_str().unwrap().ends_with('Z'));
    assert!(top["snippet"].as_str().unwrap().contains("token.len() > 8"));
    let citation = top["citation"].as_str().unwrap();
    assert!(citation.starts_with("app@"), "{citation}");
    assert!(citation.ends_with(":src/lib.rs#L1-L3"), "{citation}");
    assert_eq!(results[1]["dirty"], false);
}

#[test]
fn a_short_search_ranks_as_a_long_one() {
    // A search reads the chunk rows of only its best matches by BM25 when
    // it can prove no other match ranks; with 40 matches and a limit of 1,
    // 2 or 3 most are left out, and the results must still be the first
    // rows of a 50-result search.
    let demo = Demo::many_matches();
    let all = demo.json(&["gizmo", "--limit", "50"]);
    assert_eq!(all.len(), 40, "{all:#?}");
    for limit in ["1", "2", "3", "5"] {
        let some = demo.json(&["gizmo", "--limit", limit]);
        let n: usize = limit.parse().unwrap();
        assert_eq!(some, all[..n], "--limit {limit}");
    }
    let named = demo.json(&["part3", "--limit", "1"]);
    assert_eq!(named[0]["symbol"], "part3", "{named:#?}");
}

#[test]
fn a_heading_hit_carries_its_title_and_anchor() {
    let demo = Demo::new();
    let results = demo.json(&["cargo install"]);
    let top = &results[0];
    assert!(
        top["citation"]
            .as_str()
            .unwrap()
            .ends_with(":README.md#L5-L7"),
        "{results:#?}"
    );
    assert_eq!(top["kind"], "section");
    assert_eq!(top["title"], "Install");
    assert_eq!(top["anchor"], "install");
    assert_eq!(top["role"], "docs");
    let output = demo.run(&["search", "demo", "cargo install"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    let line = text.lines().nth(1).unwrap();
    assert!(
        line.ends_with(":README.md#L5-L7 · section Install · ## Install"),
        "{text}"
    );
}

#[test]
fn filters_narrow_the_results() {
    let demo = Demo::new();
    let ts = demo.json(&["validate", "--language", "typescript"]);
    assert_eq!(citations(&ts).len(), 1);
    assert!(citations(&ts)[0].contains(":web/check.ts#"));
    let src = demo.json(&["validate", "--path", "src/*"]);
    assert_eq!(citations(&src).len(), 1);
    assert!(citations(&src)[0].contains(":src/lib.rs#"));
    assert_eq!(demo.json(&["validate", "--limit", "1"]).len(), 1);
    assert!(demo.json(&["nothing-matches-this"]).is_empty());
}

#[test]
fn the_human_form_is_short() {
    let demo = Demo::new();
    let output = demo.run(&["search", "demo", "check token"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    // One header, since every result shares its license and index time.
    assert!(lines[0].contains(" · indexed "), "{text}");
    assert!(lines[0].contains(" result"), "{text}");
    // The commit is abbreviated to 12 characters, and a hit is one line.
    let (citation, rest) = lines[1].split_once(" · ").unwrap();
    assert!(citation.starts_with("app@"), "{text}");
    assert!(citation.ends_with(":web/check.ts#L1-L3"), "{text}");
    let commit = &citation["app@".len()..citation.find(':').unwrap()];
    assert_eq!(commit.len(), 12, "{text}");
    assert!(lines[1].contains("function checkToken · "), "{text}");
    assert!(!rest.contains("indexed"), "{text}");
    assert!(
        lines[1].ends_with("export function checkToken(token) {"),
        "{text}"
    );
    let json = demo.json(&["check token"]);
    assert_eq!(lines.len(), 1 + json.len(), "{text}");
    assert!(lines.iter().all(|l| l.chars().count() <= 300), "{text}");
}

#[test]
fn the_human_form_counts_hits_whose_provenance_differs() {
    let demo = Demo::new();
    // A second source indexed at another time, so no header can carry one
    // `indexed_at` for every hit.
    let notes = demo.tmp.path().join("notes");
    fs::create_dir_all(&notes).unwrap();
    git(&notes, &["init", "-q"]);
    fs::write(
        notes.join("token.md"),
        "# Check token\n\nCheck the token.\n",
    )
    .unwrap();
    git(&notes, &["add", "."]);
    git(&notes, &["commit", "-q", "-m", "init"]);
    let manifest = demo.tmp.path().join("work/corpora/demo.toml");
    let mut text = fs::read_to_string(&manifest).unwrap();
    text.push_str(&format!(
        "\n[[source]]\nkind = \"local\"\npath = {:?}\n",
        notes.to_str().unwrap()
    ));
    fs::write(&manifest, text).unwrap();
    let indexed = demo.run(&["index", "demo"]);
    assert!(indexed.status.success(), "{}", stderr(&indexed));
    rusqlite::Connection::open(demo.db())
        .unwrap()
        .execute(
            "UPDATE source SET indexed_at = '2026-10-01T00:00:00Z' WHERE name = 'notes'",
            [],
        )
        .unwrap();

    let json = demo.json(&["check token", "--limit", "2"]);
    let times: Vec<&str> = json
        .iter()
        .map(|r| r["indexed_at"].as_str().unwrap())
        .collect();
    assert_eq!(times.len(), 2, "{json:#?}");
    assert_ne!(times[0], times[1], "{json:#?}");
    let output = demo.run(&["search", "demo", "check token", "--limit", "2"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    // No shared index time to give; the limit of 2 did cut the list.
    assert_eq!(
        lines[0], "2 results · more left out; --limit prints up to 50",
        "{text}"
    );
    assert_eq!(lines.len(), 1 + json.len(), "{text}");
    assert!(
        lines[1..].iter().all(|l| l.contains(" · indexed ")),
        "{text}"
    );
}

#[test]
fn search_says_when_the_limit_cut_the_list() {
    let demo = Demo::many_matches();
    let printed = |args: &[&str]| {
        let output = demo.run(args);
        assert!(output.status.success(), "{}", stderr(&output));
        String::from_utf8(output.stdout).unwrap()
    };
    let json =
        |args: &[&str]| -> serde_json::Value { serde_json::from_str(&printed(args)).unwrap() };
    // 40 files say `gizmo`. The default limit of 5 cuts the list, and the
    // header says so without a total.
    let text = printed(&["search", "demo", "gizmo"]);
    let (header, rest) = text.split_once('\n').unwrap();
    assert!(header.starts_with("5 results · indexed "), "{text}");
    assert!(
        header.ends_with(" · more left out; --limit prints up to 50"),
        "{text}"
    );
    assert_eq!(rest.lines().count(), 5, "{text}");
    let cut = json(&["search", "demo", "gizmo", "--json"]);
    assert_eq!(cut["more"], true);
    // A limit that holds every result: no signal, and the cut list was
    // the start of this one.
    let whole = json(&["search", "demo", "gizmo", "--limit", "40", "--json"]);
    assert_eq!(whole["results"].as_array().unwrap().len(), 40);
    assert_eq!(whole["more"], false);
    assert_eq!(
        cut["results"].as_array().unwrap(),
        &whole["results"].as_array().unwrap()[..5]
    );
    let text = printed(&["search", "demo", "gizmo", "--limit", "40"]);
    let header = text.lines().next().unwrap();
    assert!(header.starts_with("40 results · indexed "), "{text}");
    assert!(!header.contains("more"), "{text}");
    // One short of them all is still cut.
    let short = json(&["search", "demo", "gizmo", "--limit", "39", "--json"]);
    assert_eq!(short["more"], true);
    // A filter's results are what the limit cuts: 20 of the files are in
    // `src/`.
    let src = ["search", "demo", "gizmo", "--path", "src/*", "--json"];
    let twenty = json(&[&src[..], &["--limit", "20"]].concat());
    assert_eq!(twenty["results"].as_array().unwrap().len(), 20);
    assert_eq!(twenty["more"], false);
    assert_eq!(json(&[&src[..], &["--limit", "19"]].concat())["more"], true);
    // Nothing found, nothing more.
    assert_eq!(printed(&["search", "demo", "zzzz"]), "no results\n");
    let none = json(&["search", "demo", "zzzz", "--json"]);
    assert_eq!(none["more"], false);

    // At the corpus's cap no limit prints more, and the header says that.
    let indexed = index_with_max_results(&demo, "3");
    assert!(indexed.status.success(), "{}", stderr(&indexed));
    let text = printed(&["search", "demo", "gizmo"]);
    let header = text.lines().next().unwrap();
    assert!(header.starts_with("3 results · indexed "), "{text}");
    assert!(
        header.ends_with(" · more left out; one call prints at most 3"),
        "{text}"
    );
    let text = printed(&["search", "demo", "gizmo", "--limit", "2"]);
    let header = text.lines().next().unwrap();
    assert!(
        header.ends_with(" · more left out; --limit prints up to 3"),
        "{text}"
    );
}

#[test]
fn a_stale_index_is_refused_unless_allowed() {
    let demo = Demo::new();
    // Age refuses only a corpus with a git (or document) source.
    rusqlite::Connection::open(demo.db())
        .unwrap()
        .execute_batch(
            "UPDATE meta SET value = '2026-01-01T00:00:00Z' WHERE key = 'indexed_at';
             UPDATE source SET kind = 'git';",
        )
        .unwrap();
    let output = demo.run(&["search", "demo", "validate"]);
    assert!(!output.status.success());
    let err = stderr(&output);
    assert!(
        err.contains("corpus `demo` was indexed at 2026-01-01T00:00:00Z, more than 7 days ago"),
        "{err}"
    );
    assert_eq!(demo.json(&["validate", "--allow-stale"]).len(), 2);
}

#[test]
fn errors_name_the_problem() {
    let demo = Demo::new();
    let cases = [
        (
            vec!["search", "dmeo", "validate"],
            "`dmeo` is not a corpus (known corpora: demo), and no corpus indexes",
        ),
        // Outside every corpus, a first word that isn't one is reported
        // with the corpora that exist (#337).
        (
            vec!["search", "../demo", "x"],
            "`../demo` is not a corpus (known corpora: demo)",
        ),
        (
            vec!["search", "demo", "  !! "],
            "the query has no words to search for",
        ),
    ];
    for (args, want) in cases {
        let output = demo.run(&args);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr(&output).contains(want),
            "{args:?}: {}",
            stderr(&output)
        );
    }
}

/// Rewrites the demo manifest with `max_results = <value>` and returns the
/// `codecite index demo` run.
fn index_with_max_results(demo: &Demo, value: &str) -> Output {
    let path = demo.tmp.path().join("work/corpora/demo.toml");
    let text = fs::read_to_string(&path).unwrap();
    let rest: String = text
        .lines()
        .filter(|line| !line.starts_with("max_results"))
        .map(|line| format!("{line}\n"))
        .collect();
    fs::write(
        &path,
        rest.replacen('\n', &format!("\nmax_results = {value}\n"), 1),
    )
    .unwrap();
    demo.run(&["index", "demo"])
}

/// The corpus's `max_results`, as `codecite corpora` reports it.
fn reported_max_results(demo: &Demo) -> serde_json::Value {
    let output = demo.run(&["corpora"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    printed["corpora"][0]["max_results"].clone()
}

#[test]
fn the_manifests_max_results_caps_a_call() {
    let demo = Demo::many_matches();
    // What a command prints: all of it as JSON, and its header.
    let json = |args: &[&str]| -> serde_json::Value {
        let output = demo.run(&[args, &["--json"]].concat());
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        serde_json::from_slice(&output.stdout).unwrap()
    };
    let header = |args: &[&str]| {
        let output = demo.run(args);
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        let text = String::from_utf8(output.stdout).unwrap();
        text.lines().next().unwrap().to_owned()
    };
    // Left out of the manifest, the cap is 50.
    assert_eq!(reported_max_results(&demo), 50);
    assert_eq!(demo.json(&["gizmo", "--limit", "50"]).len(), 40);
    let at_cap = json(&["search", "demo", "gizmo", "--limit", "50"]);
    assert!(at_cap.get("limit_lowered_to").is_none(), "{at_cap}");
    // A limit over the cap is served at the cap, and says so: all 40
    // lines fit under 50, so nothing else is left to say.
    for limit in ["51", "501", "4000000000"] {
        let over = json(&["search", "demo", "gizmo", "--limit", limit]);
        assert_eq!(over["limit_lowered_to"], 50, "{limit}");
        assert_eq!(over["results"], at_cap["results"], "{limit}");
        let over = json(&["grep", "demo", "gizmo", "--limit", limit]);
        assert_eq!(over["limit_lowered_to"], 50, "{limit}");
        assert_eq!(over["matches"].as_array().unwrap().len(), 40, "{limit}");
    }
    let lowered = header(&["grep", "demo", "gizmo", "--limit", "60"]);
    assert!(lowered.starts_with("40 matches · indexed "), "{lowered}");
    assert!(
        lowered.ends_with(" · --limit lowered to 50, the most one call prints"),
        "{lowered}"
    );
    let lowered = header(&["search", "demo", "gizmo", "--limit", "60"]);
    assert!(lowered.starts_with("40 results · indexed "), "{lowered}");
    assert!(
        lowered.ends_with(" · --limit lowered to 50, the most one call prints"),
        "{lowered}"
    );

    // Lowered, it cuts what the default took: the cap's worth is printed.
    let indexed = index_with_max_results(&demo, "3");
    assert!(indexed.status.success(), "{}", stderr(&indexed));
    assert_eq!(reported_max_results(&demo), 3);
    assert_eq!(demo.json(&["gizmo", "--limit", "3"]).len(), 3);
    assert_eq!(grep(&demo, &["gizmo", "--limit", "3"]).len(), 3);
    let three = json(&["grep", "demo", "gizmo", "--limit", "3"]);
    assert!(three.get("limit_lowered_to").is_none(), "{three}");
    let over = json(&["grep", "demo", "gizmo", "--limit", "4"]);
    assert_eq!(over["limit_lowered_to"], 3);
    assert_eq!(over["matches"], three["matches"]);
    assert_eq!(over["total"], 40);
    let lowered = header(&["grep", "demo", "gizmo", "--limit", "4"]);
    assert!(
        lowered.starts_with("3 matches of 40 · indexed "),
        "{lowered}"
    );
    assert!(
        lowered.ends_with(
            " · --limit lowered to 3, the most one call prints \
             · 37 left out; run rg in the checkout for every match"
        ),
        "{lowered}"
    );
    let three = json(&["search", "demo", "gizmo", "--limit", "3"]);
    let over = json(&["search", "demo", "gizmo", "--limit", "4"]);
    assert_eq!(over["limit_lowered_to"], 3);
    assert_eq!(over["results"], three["results"]);
    assert_eq!(over["more"], true);
    let lowered = header(&["search", "demo", "gizmo", "--limit", "4"]);
    assert!(lowered.starts_with("3 results · indexed "), "{lowered}");
    assert!(
        lowered.ends_with(" · --limit lowered to 3, the most one call prints · more left out"),
        "{lowered}"
    );
    // With no `--limit`, the default of 5 comes down to the cap: only a
    // limit the caller set is reported as lowered.
    assert_eq!(demo.json(&["gizmo"]).len(), 3);
    assert_eq!(grep(&demo, &["gizmo"]).len(), 3);
    let default = json(&["grep", "demo", "gizmo"]);
    assert!(default.get("limit_lowered_to").is_none(), "{default}");
    // A limit of 0, or one that is no number, is still an error.
    for limit in ["0", "-1", "many"] {
        for command in ["search", "grep"] {
            let output = demo.run(&[command, "demo", "gizmo", "--limit", limit]);
            assert!(!output.status.success(), "{command} --limit {limit}");
        }
    }

    // Raised, it takes more than the default did: a new file's 70 lines
    // and the 40 there were.
    fs::write(
        demo.tmp.path().join("app/src/many.rs"),
        "gizmo();\n".repeat(70),
    )
    .unwrap();
    let indexed = index_with_max_results(&demo, "120");
    assert!(indexed.status.success(), "{}", stderr(&indexed));
    assert_eq!(reported_max_results(&demo), 120);
    assert!(demo.json(&["gizmo", "--limit", "120"]).len() > 40);
    assert_eq!(grep(&demo, &["gizmo", "--limit", "120"]).len(), 110);
    let over = json(&["search", "demo", "gizmo", "--limit", "121"]);
    assert_eq!(over["limit_lowered_to"], 120);

    // Out of range, the manifest is refused and the corpus keeps its cap.
    for value in ["0", "501"] {
        let indexed = index_with_max_results(&demo, value);
        assert!(!indexed.status.success(), "{value}");
        let want = format!("`max_results` must be from 1 to 500, got {value}");
        assert!(stderr(&indexed).contains(&want), "{}", stderr(&indexed));
        assert_eq!(reported_max_results(&demo), 120);
    }
}

#[test]
fn a_path_that_keeps_no_file_is_told_from_no_match() {
    let demo = Demo::many_matches();
    let printed = |args: &[&str]| {
        let output = demo.run(args);
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        String::from_utf8(output.stdout).unwrap()
    };
    let json = |args: &[&str]| -> serde_json::Value {
        serde_json::from_str(&printed(&[args, &["--json"]].concat())).unwrap()
    };
    // No indexed file is under the glob: nothing was searched.
    let wrong = ["grep", "demo", "gizmo", "--path", "python/src/*"];
    assert_eq!(
        printed(&wrong),
        "no matches · --path matches no indexed file, so nothing was searched\n"
    );
    assert_eq!(
        json(&wrong),
        serde_json::json!({
            "matches": [], "total": 0, "total_is_lower_bound": false,
            "path_keeps_no_file": true,
        })
    );
    // So does a --path whose every file an --exclude leaves out.
    let pair = [&wrong[..3], &["--path", "src/*", "--exclude", "*.rs"]].concat();
    assert!(printed(&pair).starts_with("no matches · --path and --exclude keep no indexed file"));
    assert_eq!(json(&pair)["path_keeps_no_file"], true);
    // Files are under the glob and none holds the pattern: no match.
    let absent = ["grep", "demo", "zzzz", "--path", "src/*"];
    assert_eq!(printed(&absent), "no matches\n");
    assert!(json(&absent).get("path_keeps_no_file").is_none());

    let wrong = ["search", "demo", "gizmo", "--path", "python/src/*"];
    assert_eq!(
        printed(&wrong),
        "no results · --path matches no indexed file, so nothing was searched\n"
    );
    assert_eq!(
        json(&wrong),
        serde_json::json!({"results": [], "more": false, "path_keeps_no_file": true})
    );
    let absent = ["search", "demo", "zzzz", "--path", "src/*"];
    assert_eq!(printed(&absent), "no results\n");
    assert!(json(&absent).get("path_keeps_no_file").is_none());
}

/// Runs `codecite grep demo <args> --json` and returns the matches it
/// prints, `{"matches": [...]}`.
fn grep(demo: &Demo, args: &[&str]) -> Vec<serde_json::Value> {
    let mut all = vec!["grep", "demo"];
    all.extend(args);
    all.push("--json");
    let output = demo.run(&all);
    assert!(output.status.success(), "{}", stderr(&output));
    let mut printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    serde_json::from_value(printed["matches"].take()).unwrap()
}

#[test]
fn grep_prints_cited_lines() {
    let demo = Demo::new();
    let matches = grep(&demo, &[r"token\.\w+\(\)"]);
    assert_eq!(matches.len(), 1, "{matches:#?}");
    let m = &matches[0];
    // The working tree's text, as indexed, on its own line number.
    assert_eq!(m["text"], "    token.len() > 8");
    assert_eq!(m["kind"], "code");
    assert_eq!(m["dirty"], true);
    let citation = m["citation"].as_str().unwrap();
    assert!(citation.ends_with(":src/lib.rs#L2"), "{citation}");
    // The citation reads back the same line.
    let read = demo.run(&["read", "demo", citation, "--json"]);
    let read: serde_json::Value = serde_json::from_slice(&read.stdout).unwrap();
    assert_eq!(read["text"], m["text"]);

    let fixed = grep(&demo, &["validate(token", "--fixed"]);
    assert_eq!(citations(&fixed).len(), 2, "{fixed:#?}");
    assert!(grep(&demo, &["VALIDATE(", "-F"]).is_empty());
    assert_eq!(grep(&demo, &["VALIDATE(", "-F", "-i"]).len(), 2);
    let ts = grep(
        &demo,
        &["token", "--language", "typescript", "--limit", "1"],
    );
    assert_eq!(ts.len(), 1, "{ts:#?}");
    assert!(citations(&ts)[0].ends_with(":web/check.ts#L1"), "{ts:#?}");

    let output = demo.run(&["grep", "demo", "validate"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.starts_with("2 matches · indexed "), "{text}");
    assert!(
        text.contains(":src/lib.rs#L1 · dirty: pub fn validate("),
        "{text}"
    );
    let all = grep(&demo, &["validate"]);
    assert_eq!(text.lines().count(), 1 + all.len(), "{text}");
}

#[test]
fn grep_says_when_matches_were_left_out() {
    let demo = Demo::new();
    let printed = |args: &[&str]| {
        let output = demo.run(args);
        assert!(output.status.success(), "{}", stderr(&output));
        String::from_utf8(output.stdout).unwrap()
    };
    // Every match: no total in the header, and the JSON's total is the
    // list's length.
    let whole: serde_json::Value =
        serde_json::from_str(&printed(&["grep", "demo", "validate", "--json"])).unwrap();
    assert_eq!(whole["matches"].as_array().unwrap().len(), 2);
    assert_eq!(whole["total"], 2);
    assert_eq!(whole["total_is_lower_bound"], false);

    let text = printed(&["grep", "demo", "validate", "--limit", "1"]);
    let (header, rest) = text.split_once('\n').unwrap();
    assert!(header.starts_with("1 match of 2 · indexed "), "{text}");
    assert!(
        header.ends_with(" · 1 left out; --limit 2 prints them all"),
        "{text}"
    );
    assert_eq!(rest.lines().count(), 1, "{text}");
    let cut: serde_json::Value = serde_json::from_str(&printed(&[
        "grep", "demo", "validate", "--limit", "1", "--json",
    ]))
    .unwrap();
    assert_eq!(cut["matches"][0], whole["matches"][0]);
    assert_eq!(cut["matches"].as_array().unwrap().len(), 1);
    assert_eq!(cut["total"], 2);
    assert_eq!(cut["total_is_lower_bound"], false);
}

#[test]
fn grep_exclude_leaves_paths_out_of_the_list_and_the_count() {
    let demo = Demo::many_matches();
    let printed = |args: &[&str]| {
        let output = demo.run(args);
        assert!(output.status.success(), "{}", stderr(&output));
        String::from_utf8(output.stdout).unwrap()
    };
    let header = |args: &[&str]| printed(args).lines().next().unwrap().to_owned();
    // One matching line in each of 20 files under src/ and 20 under tests/.
    let all = header(&["grep", "demo", "gizmo", "--limit", "3"]);
    assert!(all.starts_with("3 matches of 40 · indexed "), "{all}");
    let text = printed(&[
        "grep",
        "demo",
        "gizmo",
        "--exclude",
        "tests/*",
        "--limit",
        "3",
    ]);
    let (first, rest) = text.split_once('\n').unwrap();
    assert!(first.starts_with("3 matches of 20 · indexed "), "{text}");
    assert!(
        first.ends_with(" · 17 left out; --limit 20 prints them all"),
        "{text}"
    );
    assert!(rest.lines().all(|line| line.contains(":src/")), "{text}");
    // The JSON's total is the same count, and the limit it names holds
    // every match that passes the filter.
    let kept = grep(&demo, &["gizmo", "--exclude", "tests/*", "--limit", "20"]);
    assert_eq!(kept.len(), 20);
    assert!(
        citations(&kept).iter().all(|c| c.contains(":src/")),
        "{kept:#?}"
    );
    // Repeated, the excludes add up; with --path a file passes both.
    let both = header(&[
        "grep",
        "demo",
        "gizmo",
        "--path",
        "*.rs",
        "--exclude",
        "tests/*",
        "--exclude",
        "src/part1*",
        "--limit",
        "1",
    ]);
    // src/part10, 12, 14, 16 and 18 are left out too.
    assert!(both.starts_with("1 match of 15 · indexed "), "{both}");
    // Everything left out is no match, said to be for want of a file, and
    // exits 0.
    let none = [
        "grep",
        "demo",
        "gizmo",
        "--exclude",
        "src/*",
        "--exclude",
        "tests/*",
    ];
    assert_eq!(
        printed(&none),
        "no matches · --exclude leaves out every indexed file, so nothing was searched\n"
    );
    assert!(grep(&demo, &none[2..]).is_empty());
}

#[test]
fn several_paths_and_search_excludes_narrow_the_files() {
    let demo = Demo::many_matches();
    let found = |args: &[&str]| demo.json(&[&["gizmo", "--limit", "50"], args].concat());
    // 20 files under src/ and 20 under tests/, one result each.
    assert_eq!(found(&[]).len(), 40);
    let two = found(&["--path", "src/part2.rs", "--path", "tests/part3.rs"]);
    let mut cited = citations(&two)
        .iter()
        .map(|c| c.split_once(':').unwrap().1.split_once('#').unwrap().0)
        .collect::<Vec<_>>();
    cited.sort_unstable();
    assert_eq!(cited, ["src/part2.rs", "tests/part3.rs"]);
    // One --path is the list it always was, in the same order.
    let src = found(&["--path", "src/*"]);
    assert_eq!(src.len(), 20);
    let all = found(&[]);
    let in_src: Vec<&str> = citations(&all)
        .into_iter()
        .filter(|c| c.contains(":src/"))
        .collect();
    assert_eq!(citations(&src), in_src);
    // --exclude leaves files out of search as it does out of grep, and
    // repeats; with --path a file passes both.
    let kept = found(&["--exclude", "tests/*", "--exclude", "src/part1*"]);
    assert_eq!(kept.len(), 15);
    assert!(citations(&kept).iter().all(|c| c.contains(":src/")));
    let kept = found(&[
        "--path",
        "src/*",
        "--path",
        "tests/*",
        "--exclude",
        "*part1*",
    ]);
    assert_eq!(kept.len(), 29);
    // grep takes several paths too, and its total counts only their files.
    let output = demo.run(&[
        "grep",
        "demo",
        "gizmo",
        "--path",
        "src/part2.rs",
        "--path",
        "tests/part3.rs",
        "--limit",
        "1",
    ]);
    let text = String::from_utf8(output.stdout).unwrap();
    assert!(text.starts_with("1 match of 2 · indexed "), "{text}");

    // The header names only the options that were given.
    let header = |args: &[&str]| {
        let output = demo.run(args);
        assert!(output.status.success(), "{args:?}: {}", stderr(&output));
        String::from_utf8(output.stdout).unwrap()
    };
    let nothing = ", so nothing was searched\n";
    for command in ["search", "grep"] {
        let none = if command == "search" {
            "no results"
        } else {
            "no matches"
        };
        let at = |args: &[&str]| header(&[&[command, "demo", "gizmo"], args].concat());
        assert_eq!(
            at(&["--path", "python/*", "--path", "go/*"]),
            format!("{none} · --path matches no indexed file{nothing}")
        );
        assert_eq!(
            at(&["--exclude", "src/*", "--exclude", "tests/*"]),
            format!("{none} · --exclude leaves out every indexed file{nothing}")
        );
        assert_eq!(
            at(&["--path", "src/*", "--path", "tests/*", "--exclude", "*.rs"]),
            format!("{none} · --path and --exclude keep no indexed file{nothing}")
        );
    }
    let json = header(&["search", "demo", "gizmo", "--exclude", "*", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["path_keeps_no_file"], true);
}

#[test]
fn too_many_paths_and_search_excludes_are_refused() {
    let demo = Demo::new();
    let globs: Vec<String> = (0..33).map(|i| format!("gen{i}/*")).collect();
    for (command, option, what) in [
        ("search", "--path", "paths"),
        ("grep", "--path", "paths"),
        ("search", "--exclude", "excludes"),
    ] {
        let args = |n: usize| {
            let mut args = vec![command, "demo", "validate"];
            for glob in &globs[..n] {
                args.extend([option, glob.as_str()]);
            }
            args
        };
        let at_cap = demo.run(&args(32));
        assert!(at_cap.status.success(), "{}", stderr(&at_cap));
        let output = demo.run(&args(33));
        assert!(!output.status.success(), "{command} {option}");
        assert!(output.stdout.is_empty());
        let err = stderr(&output);
        let want = format!(
            "invalid path glob \"gen32/*\": it is one of 33 {what}, and a call takes at most 32"
        );
        assert!(err.contains(&want), "{command} {option}: {err}");
    }
    let output = demo.run(&["search", "demo", "validate", "--exclude", "{src,web}/*"]);
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("give the exclude once per path"),
        "{}",
        stderr(&output)
    );
}

#[test]
fn no_tests_leaves_out_test_files_and_tests_inside_source_files() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("app");
    fs::create_dir_all(repo.join("src")).unwrap();
    fs::create_dir_all(repo.join("tests")).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(
        repo.join("src/lib.rs"),
        "pub fn sprocket_count() -> u32 {\n    7\n}\n\n#[cfg(test)]\nmod tests {\n    use super::*;\n\n    \
         #[test]\n    fn sprocket_count_is_seven() {\n        assert_eq!(sprocket_count(), 7);\n    }\n}\n",
    )
    .unwrap();
    fs::write(
        repo.join("tests/sprockets.rs"),
        "#[test]\nfn sprocket_count_from_outside() {\n    assert_eq!(app::sprocket_count(), 7);\n}\n",
    )
    .unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let demo = Demo::indexed(tmp, &repo);

    let roles = |results: &[serde_json::Value]| -> Vec<String> {
        results
            .iter()
            .map(|r| r["role"].as_str().unwrap().to_owned())
            .collect()
    };
    let all = demo.json(&["sprocket_count"]);
    assert!(all.len() >= 3, "{all:#?}");
    assert_eq!(roles(&all)[0], "source");
    assert!(
        roles(&all)[1..].iter().all(|role| role == "test"),
        "{all:#?}"
    );
    let kept = demo.json(&["sprocket_count", "--no-tests"]);
    assert_eq!(roles(&kept), ["source"], "{kept:#?}");
    assert_eq!(kept[0], all[0], "the result kept is the one it was");

    let printed = |args: &[&str]| {
        let output = demo.run(args);
        assert!(output.status.success(), "{}", stderr(&output));
        String::from_utf8(output.stdout).unwrap()
    };
    let all = printed(&["grep", "demo", "sprocket_count"]);
    assert!(all.starts_with("5 matches · indexed "), "{all}");
    // Line 1 alone: the test module's lines and the test file are out,
    // and the total counts only what is left.
    let kept = printed(&["grep", "demo", "sprocket_count", "--no-tests"]);
    let (header, lines) = kept.split_once('\n').unwrap();
    assert!(header.starts_with("1 match · indexed "), "{kept}");
    assert!(
        lines.contains(":src/lib.rs#L1: pub fn sprocket_count"),
        "{kept}"
    );
    let json = printed(&["grep", "demo", "sprocket_count", "--no-tests", "--json"]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["total"], 1);
    assert_eq!(json["matches"].as_array().unwrap().len(), 1);
    // Only test files under the path is no match, not a wrong path.
    let none = printed(&[
        "grep",
        "demo",
        "sprocket_count",
        "--no-tests",
        "--path",
        "tests/*",
    ]);
    assert_eq!(none, "no matches\n");
}

#[test]
fn a_brace_glob_in_an_exclude_is_refused() {
    let demo = Demo::new();
    let output = demo.run(&[
        "grep",
        "demo",
        "validate",
        "--exclude",
        "web/*",
        "--exclude",
        "{src,web}/*",
    ]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let err = stderr(&output);
    assert!(
        err.contains(
            "invalid path glob \"{src,web}/*\": `{a,b}` alternatives are not supported; \
             give the exclude once per path"
        ),
        "{err}"
    );
}

#[test]
fn more_excludes_than_grep_takes_are_refused() {
    let demo = Demo::new();
    let globs: Vec<String> = (0..33).map(|i| format!("gen{i}/*")).collect();
    let args = |n: usize| {
        let mut args = vec!["grep", "demo", "validate"];
        for glob in &globs[..n] {
            args.extend(["--exclude", glob.as_str()]);
        }
        args
    };
    let at_cap = demo.run(&args(32));
    assert!(at_cap.status.success(), "{}", stderr(&at_cap));
    let output = demo.run(&args(33));
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let err = stderr(&output);
    assert!(
        err.contains(
            "invalid path glob \"gen32/*\": it is one of 33 excludes, and a call takes at most 32"
        ),
        "{err}"
    );
}

#[test]
fn a_brace_glob_is_refused_by_grep_and_search() {
    let demo = Demo::new();
    let plain = demo.run(&["grep", "demo", "validate", "--path", "src/lib.rs"]);
    let plain = String::from_utf8(plain.stdout).unwrap();
    assert!(plain.starts_with("1 match"), "{plain}");
    for command in ["grep", "search"] {
        let output = demo.run(&[
            command,
            "demo",
            "validate",
            "--path",
            "{src/lib,web/check}.*",
        ]);
        assert!(!output.status.success(), "{command}");
        assert!(output.stdout.is_empty(), "{command}");
        let err = stderr(&output);
        assert!(
            err.contains("invalid path glob \"{src/lib,web/check}.*\": `{a,b}` alternatives are not supported"),
            "{command}: {err}"
        );
    }
}

#[test]
fn grep_errors_name_the_problem() {
    let demo = Demo::new();
    for (args, want) in [
        (
            vec!["grep", "demo", "validate("],
            "invalid pattern \"validate(\": ",
        ),
        (
            vec!["grep", "demo", ""],
            "invalid pattern \"\": it is empty",
        ),
        (
            vec!["grep", "demo", r"jti\n"],
            "it holds a newline, and grep matches one line at a time",
        ),
        (
            vec!["grep", "dmeo", "x"],
            "`dmeo` is not a corpus (known corpora: demo)",
        ),
    ] {
        let output = demo.run(&args);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr(&output).contains(want),
            "{args:?}: {}",
            stderr(&output)
        );
    }
}

/// The model id the `embeddings` feature embeds with.
const MODEL_ID: &str = "bge-small-en-v1.5@5c38ec7";

/// Gives every chunk of the demo corpus a 384-dimension vector under
/// [`MODEL_ID`] and records the corpus as embedded with it, as an index run
/// with `retrieval = "hybrid"` does.
fn embed_demo(demo: &Demo) {
    embed_demo_as(demo, codecite_core::Retrieval::Hybrid);
}

/// [`embed_demo`], recording `mode` as the corpus's `retrieval`.
fn embed_demo_as(demo: &Demo, mode: codecite_core::Retrieval) {
    let store = codecite_core::Store::open_read_write(&demo.db()).unwrap();
    let chunks = store.chunks_to_embed().unwrap();
    let hashes: Vec<(i64, [u8; 32])> = chunks.iter().map(|(id, h, _)| (*id, *h)).collect();
    store.set_embed_hashes(&hashes).unwrap();
    let rows: Vec<([u8; 32], Vec<i8>)> = chunks
        .into_iter()
        .map(|(_, hash, _)| (hash, vec![1; 384]))
        .collect();
    assert!(!rows.is_empty());
    store.put_embeddings(MODEL_ID, &rows).unwrap();
    store.set_embeddings_model(Some(MODEL_ID)).unwrap();
    store.set_retrieval(mode).unwrap();
}

/// A binary without the `embeddings` feature searches a corpus that has
/// vectors by BM25 alone, and says nothing about them.
#[cfg(not(feature = "embeddings"))]
#[test]
fn a_corpus_with_embeddings_searched_without_the_feature_falls_back() {
    let demo = Demo::new();
    let before = demo.json(&["validate token"]);
    embed_demo(&demo);
    assert_eq!(demo.json(&["validate token"]), before);
    let output = demo.run(&["search", "demo", "validate token"]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!stderr(&output).contains("embed"), "{}", stderr(&output));
}

/// Without the `embeddings` feature, a corpus recorded as `dense` is
/// searched by BM25 alone, byte for byte.
#[cfg(not(feature = "embeddings"))]
#[test]
fn without_the_feature_a_dense_corpus_is_searched_by_bm25() {
    let demo = Demo::new();
    let args = ["search", "demo", "validate token", "--json"];
    let plain = demo.run(&args);
    embed_demo_as(&demo, codecite_core::Retrieval::Dense);
    let dense = demo.run(&args);
    assert!(dense.status.success(), "{}", stderr(&dense));
    assert_eq!(dense.stdout, plain.stdout);
}

/// With the feature, a `dense` corpus whose model can't be loaded falls
/// back to BM25 as a `hybrid` one does, with the same note.
#[cfg(feature = "embeddings")]
#[test]
fn a_dense_corpus_whose_model_cannot_load_falls_back_to_bm25() {
    let demo = Demo::new();
    fs::create_dir_all(demo.tmp.path().join("cache/codecite")).unwrap();
    fs::write(
        demo.tmp.path().join("cache/codecite/models"),
        "not a directory",
    )
    .unwrap();
    let args = ["search", "demo", "validate token", "--json"];
    let plain = demo.run(&args);
    assert!(plain.status.success(), "{}", stderr(&plain));
    embed_demo_as(&demo, codecite_core::Retrieval::Dense);
    let output = demo.run(&args);
    assert!(output.status.success(), "{}", stderr(&output));
    let note = stderr(&output);
    assert!(note.contains("loading the embedding model"), "{note}");
    assert!(note.contains("searching by BM25 alone"), "{note}");
    assert_eq!(output.stdout, plain.stdout);
}

/// With the feature, a model that can't be loaded (here the model cache is
/// a file, so no request is made) leaves search to BM25, with a note on
/// stderr; a corpus without vectors never tries to load it.
#[cfg(feature = "embeddings")]
#[test]
fn a_model_that_cannot_load_leaves_search_to_bm25() {
    let demo = Demo::new();
    fs::create_dir_all(demo.tmp.path().join("cache/codecite")).unwrap();
    fs::write(
        demo.tmp.path().join("cache/codecite/models"),
        "not a directory",
    )
    .unwrap();
    let plain = demo.run(&["search", "demo", "validate token"]);
    assert!(plain.status.success(), "{}", stderr(&plain));
    assert!(
        !stderr(&plain).contains("embedding model"),
        "{}",
        stderr(&plain)
    );
    let before = demo.json(&["validate token"]);

    embed_demo(&demo);
    let output = demo.run(&["search", "demo", "validate token", "--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let note = stderr(&output);
    assert!(note.contains("loading the embedding model"), "{note}");
    assert!(note.contains("searching by BM25 alone"), "{note}");
    let mut printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let after: Vec<serde_json::Value> = serde_json::from_value(printed["results"].take()).unwrap();
    assert_eq!(after, before);
}

/// With the feature and a filled model cache in `CODECITE_EMBED_MODEL_DIR`,
/// a search of a work tree whose `.codecite.toml` sets `retrieval =
/// "hybrid"` finds by meaning a chunk that shares no word with the query,
/// with fused scores; set to `"dense"`, it ranks by meaning alone.
#[cfg(feature = "embeddings")]
#[test]
#[ignore = "needs CODECITE_EMBED_MODEL_DIR: a model cache filled by codecite-embed's probe"]
fn with_the_feature_search_fuses_a_dense_ranking() {
    let models = std::env::var_os("CODECITE_EMBED_MODEL_DIR")
        .expect("CODECITE_EMBED_MODEL_DIR names a filled model cache");
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join("cache/codecite")).unwrap();
    std::os::unix::fs::symlink(
        Path::new(&models).canonicalize().unwrap(),
        tmp.path().join("cache/codecite/models"),
    )
    .unwrap();
    let repo = tmp.path().join("work");
    fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q"]);
    for (path, text) in [
        (
            "src/retry.rs",
            "/// Sleeps twice as long before each new attempt.\npub fn backoff(delay: u64) -> u64 {\n    delay * 2\n}\n",
        ),
        (
            "src/render.rs",
            "/// Draws the page header.\npub fn header(title: &str) -> String {\n    format!(\"<h1>{title}</h1>\")\n}\n",
        ),
        (
            "src/parse.rs",
            "/// Reads a number from its decimal digits.\npub fn number(digits: &str) -> u64 {\n    digits.parse().unwrap_or(0)\n}\n",
        ),
    ] {
        fs::write(repo.join(path), text).unwrap();
    }
    fs::write(repo.join(".codecite.toml"), "retrieval = \"hybrid\"\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    let demo = Demo { tmp };
    let indexed = demo.run(&["index"]);
    assert!(indexed.status.success(), "{}", stderr(&indexed));

    // No word of the query is in retry.rs; `wait` is in none of them.
    let output = demo.run(&["search", "work", "wait longer when it fails", "--json"]);
    assert!(output.status.success(), "{}", stderr(&output));
    let printed: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    let results = printed["results"].as_array().unwrap();
    assert!(
        results[0]["citation"]
            .as_str()
            .unwrap()
            .contains(":src/retry.rs#"),
        "{results:#?}"
    );
    assert!(
        results.iter().all(|r| r["score"].as_f64().unwrap() < 0.1),
        "fused scores: {results:#?}"
    );

    // `dense` ranks it first by meaning alone, reusing every code vector.
    fs::write(repo.join(".codecite.toml"), "retrieval = \"dense\"\n").unwrap();
    let indexed = demo.run(&["index"]);
    assert!(indexed.status.success(), "{}", stderr(&indexed));
    assert!(
        // Only `.codecite.toml`'s own chunk changed.
        String::from_utf8_lossy(&indexed.stdout).contains("embedded 1, reused 3, "),
        "{}",
        String::from_utf8_lossy(&indexed.stdout)
    );
    let dense = demo.run(&["search", "work", "wait longer when it fails", "--json"]);
    assert!(dense.status.success(), "{}", stderr(&dense));
    let printed: serde_json::Value = serde_json::from_slice(&dense.stdout).unwrap();
    let first = printed["results"][0]["citation"].as_str().unwrap();
    assert!(first.contains(":src/retry.rs#"), "{printed:#?}");
    // Dense scores are 1 / (60 + rank), BM25 plays no part.
    let score = printed["results"][0]["score"].as_f64().unwrap();
    assert!((score - 1.0 / 61.0).abs() < 1e-4, "{printed:#?}");
}
