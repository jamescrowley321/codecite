//! The one freshness rule of a query (#544): when a local checkout's HEAD
//! is no longer the indexed commit, the query answers, says `stale` once on
//! stderr and carries `stale_reason` in its JSON; indexing again clears
//! both. No query is refused for an index's age, and nothing staged or
//! edited is reported. `codecite index --if-stale` (#339) finds every
//! change itself.
//! Linux only, since other platforms ignore `XDG_DATA_HOME`.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, SystemTime};

use serde_json::Value;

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

/// Runs the binary in `cwd` with its data directory under `home`.
fn codecite(cwd: &Path, home: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_codecite"))
        .current_dir(cwd)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .args(args)
        .output()
        .unwrap()
}

/// Asserts the run succeeded and returns its stdout and stderr.
fn ok(output: &Output) -> (String, String) {
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{stderr}");
    (String::from_utf8(output.stdout.clone()).unwrap(), stderr)
}

const LIB: &str = "\
/// Checks a bearer token before any handler runs.
pub fn validate_token(token: &str) -> bool {
    !token.is_empty()
}
";

/// A checkout `app` with two commits, indexed by `codecite index`.
struct App {
    tmp: tempfile::TempDir,
}

impl App {
    fn indexed() -> App {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("app");
        fs::create_dir_all(repo.join("src")).unwrap();
        git(&repo, &["init", "-q"]);
        fs::write(repo.join("README.md"), "# App\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "readme"]);
        fs::write(repo.join("src/lib.rs"), LIB).unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "lib"]);
        let app = App { tmp };
        app.index();
        app
    }

    fn home(&self) -> &Path {
        self.tmp.path()
    }

    fn repo(&self) -> PathBuf {
        self.home().join("app")
    }

    fn index(&self) {
        ok(&codecite(&self.repo(), self.home(), &["index"]));
    }

    /// `codecite search validate_token --json` in the checkout: its
    /// `stale_reason`, after checking the stderr line says the same.
    fn stale_reason(&self) -> Option<String> {
        let (stdout, stderr) = ok(&codecite(
            &self.repo(),
            self.home(),
            &["search", "validate_token", "--json"],
        ));
        let json: Value = serde_json::from_str(&stdout).unwrap();
        assert!(json["results"].as_array().is_some(), "{json}");
        let reason = json
            .get("stale_reason")
            .map(|r| r.as_str().unwrap().to_owned());
        match &reason {
            Some(reason) => assert!(
                stderr.contains(&format!(
                    "codecite: stale: app ({reason}); run codecite index"
                )),
                "{stderr}"
            ),
            None => assert!(!stderr.contains("stale"), "{stderr}"),
        }
        reason
    }

    /// Moves `path`'s mtime a minute ahead, as a later change would; the
    /// filesystem clock is too coarse to rely on otherwise.
    fn touch(&self, path: &str) {
        fs::File::open(self.repo().join(path))
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(60))
            .unwrap();
    }

    /// Appends `text` to `src/lib.rs` and stages it.
    fn stage_edit(&self, text: &str) {
        fs::write(self.repo().join("src/lib.rs"), format!("{LIB}{text}")).unwrap();
        git(&self.repo(), &["add", "src/lib.rs"]);
    }

    /// Commits with nothing changed, so only HEAD moves.
    fn move_head(&self) {
        git(
            &self.repo(),
            &["commit", "-q", "--allow-empty", "-m", "more"],
        );
    }

    /// Makes the index years old.
    fn age(&self) {
        self.db()
            .execute(
                "UPDATE meta SET value = '2020-01-01T00:00:00Z' WHERE key = 'indexed_at'",
                [],
            )
            .unwrap();
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.home().join("data/codecite/app.db")).unwrap()
    }
}

/// Checks that `change` makes the corpus stale with a reason holding
/// `expected`, and that indexing again clears it.
fn stale_until_reindexed(change: impl FnOnce(&App), expected: &str) {
    let app = App::indexed();
    assert_eq!(app.stale_reason(), None);
    change(&app);
    let reason = app.stale_reason().unwrap_or_else(|| panic!("{expected}"));
    assert!(reason.starts_with("app: "), "{reason}");
    assert!(reason.contains(expected), "{reason}");
    app.index();
    assert_eq!(app.stale_reason(), None, "{expected}");
}

#[test]
fn a_commit_after_indexing_is_stale_until_reindexed() {
    stale_until_reindexed(
        |app| {
            git(
                &app.repo(),
                &["commit", "-q", "--allow-empty", "-m", "more"],
            )
        },
        "HEAD moved",
    );
}

#[test]
fn a_checkout_after_indexing_is_stale_until_reindexed() {
    stale_until_reindexed(
        |app| git(&app.repo(), &["checkout", "-q", "HEAD~1"]),
        "HEAD moved",
    );
}

/// Checks that a query misses unstaged edits being taken away again by
/// `undo`, on a checkout indexed with them, and that `--if-stale` finds it.
fn undoing_unstaged_edits_is_missed_by_a_query(undo: &[&str]) {
    let app = App::indexed();
    fs::write(app.repo().join("src/lib.rs"), format!("{LIB}{ADDED}")).unwrap();
    app.index();
    let (succeeded, stderr) = run(&app, &["def", "added_later"]);
    assert!(succeeded, "{stderr}");
    git(&app.repo(), undo);
    assert_eq!(
        fs::read_to_string(app.repo().join("src/lib.rs")).unwrap(),
        LIB
    );
    // Nothing staged changed and HEAD didn't move: the query says nothing,
    // and still answers from the edits that are gone.
    assert_eq!(app.stale_reason(), None, "{undo:?}");
    let (succeeded, stderr) = run(&app, &["def", "added_later"]);
    assert!(succeeded && !stderr.contains("stale"), "{undo:?}: {stderr}");
    let before = runs(&app);
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert!(
        stdout.contains("indexed corpus `app`"),
        "{undo:?}: {stdout}"
    );
    assert_eq!(runs(&app), before + 1);
    let (succeeded, _) = run(&app, &["def", "added_later"]);
    assert!(!succeeded, "{undo:?}");
}

#[test]
fn a_query_misses_a_stash_of_unstaged_edits_and_if_stale_finds_it() {
    undoing_unstaged_edits_is_missed_by_a_query(&["stash", "-q"]);
}

#[test]
fn a_query_misses_a_restore_of_unstaged_edits_and_if_stale_finds_it() {
    undoing_unstaged_edits_is_missed_by_a_query(&["restore", "src/lib.rs"]);
    undoing_unstaged_edits_is_missed_by_a_query(&["checkout", "-q", "--", "src/lib.rs"]);
    undoing_unstaged_edits_is_missed_by_a_query(&["reset", "-q", "--hard"]);
}

#[test]
fn staging_what_is_indexed_gives_if_stale_nothing_to_do() {
    let app = App::indexed();
    fs::write(app.repo().join("src/lib.rs"), format!("{LIB}{ADDED}")).unwrap();
    app.index();
    let before = runs(&app);
    git(&app.repo(), &["add", "src/lib.rs"]);
    assert_eq!(app.stale_reason(), None);
    ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert_eq!(runs(&app), before);
}

#[cfg(unix)]
#[test]
fn a_checkout_whose_git_directory_is_a_symlink_is_checked_like_any_other() {
    let app = App::indexed();
    let real = app.home().join("real.git");
    fs::rename(app.repo().join(".git"), &real).unwrap();
    std::os::unix::fs::symlink(&real, app.repo().join(".git")).unwrap();
    app.index();
    assert_eq!(app.stale_reason(), None);
    app.move_head();
    assert!(app.stale_reason().unwrap().starts_with("app: HEAD moved"));
}

/// Checks that a query doesn't see `change`, that `codecite index
/// --if-stale` does and indexes, and that the query then finds `symbol`.
fn missed_by_a_query_found_by_if_stale(change: impl FnOnce(&App), symbol: Option<&str>) {
    let app = App::indexed();
    change(&app);
    assert_eq!(app.stale_reason(), None);
    let before = runs(&app);
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert!(stdout.contains("indexed corpus `app`"), "{stdout}");
    assert_eq!(runs(&app), before + 1);
    assert_eq!(app.stale_reason(), None);
    if let Some(symbol) = symbol {
        let (succeeded, stderr) = run(&app, &["def", symbol]);
        assert!(succeeded, "{stderr}");
    }
}

#[test]
fn a_query_misses_an_unstaged_edit_and_if_stale_finds_it() {
    missed_by_a_query_found_by_if_stale(
        |app| {
            fs::write(app.repo().join("src/lib.rs"), format!("{LIB}{ADDED}")).unwrap();
            app.touch("src/lib.rs");
        },
        Some("added_later"),
    );
}

#[test]
fn a_query_misses_a_new_untracked_file_and_if_stale_finds_it() {
    missed_by_a_query_found_by_if_stale(
        |app| {
            fs::write(app.repo().join("src/new.rs"), ADDED).unwrap();
            app.touch("src");
        },
        Some("added_later"),
    );
}

#[test]
fn a_query_misses_an_unstaged_deletion_and_if_stale_finds_it() {
    missed_by_a_query_found_by_if_stale(
        |app| fs::remove_file(app.repo().join("README.md")).unwrap(),
        None,
    );
}

#[test]
fn a_query_misses_staged_changes_and_if_stale_finds_them() {
    missed_by_a_query_found_by_if_stale(|app| app.stage_edit(ADDED), Some("added_later"));
    missed_by_a_query_found_by_if_stale(
        |app| {
            fs::write(app.repo().join("src/new.rs"), ADDED).unwrap();
            git(&app.repo(), &["add", "src/new.rs"]);
        },
        Some("added_later"),
    );
    missed_by_a_query_found_by_if_stale(|app| git(&app.repo(), &["rm", "-q", "README.md"]), None);
}

#[test]
fn the_removed_options_are_refused() {
    let app = App::indexed();
    for args in [
        &["search", "validate_token"][..],
        &["grep", "validate_token"],
        &["def", "validate_token"],
        &["refs", "validate_token"],
        &["graph", "callers", "validate_token"],
        &["read", "app:src/lib.rs#L1"],
        &["cite", "app", "app:src/lib.rs#L1"],
        &["cite", "check", "app"],
        &["context", "src/lib.rs"],
        &["requirements", "app", "RFC 9449 §4.3"],
        &["diff", "app", "rfc9449"],
    ] {
        let (succeeded, stderr) = run(&app, &[args, &["--allow-stale"]].concat());
        assert!(!succeeded, "{args:?}");
        assert!(
            stderr.contains("unexpected argument '--allow-stale'"),
            "{args:?}: {stderr}"
        );
    }
}

/// How often `text` holds `part`.
fn count(text: &str, part: &str) -> usize {
    text.matches(part).count()
}

#[test]
fn a_removed_field_in_the_config_is_named_once_and_does_nothing() {
    let app = App::indexed();
    let config = app.repo().join(".codecite.toml");
    fs::write(&config, "freshness_check = false\n").unwrap();
    let (_, stderr) = ok(&codecite(&app.repo(), app.home(), &["index"]));
    assert_eq!(
        count(&stderr, "`freshness_check` does nothing"),
        1,
        "{stderr}"
    );
    app.move_head();
    assert!(app.stale_reason().unwrap().starts_with("app: HEAD moved"));
}

#[test]
fn removed_fields_in_a_manifest_are_named_once_and_do_nothing() {
    let app = App::indexed();
    let manifest = app.home().join("app.toml");
    fs::write(
        &manifest,
        format!(
            "name = \"app\"\nmax_age_days = 1\nfreshness_check = false\n\n\
             [[source]]\nkind = \"local\"\npath = {:?}\n",
            app.repo()
        ),
    )
    .unwrap();
    let index = ["index", "app", "--manifest", manifest.to_str().unwrap()];
    let (_, stderr) = ok(&codecite(&app.repo(), app.home(), &index));
    for field in ["max_age_days", "freshness_check"] {
        let line = format!("`{field}` does nothing");
        assert_eq!(count(&stderr, &line), 1, "{stderr}");
    }
    app.age();
    assert_eq!(app.stale_reason(), None);
    app.move_head();
    assert!(app.stale_reason().unwrap().starts_with("app: HEAD moved"));
}

#[test]
fn a_corpus_indexed_before_the_rule_is_judged_by_head_alone() {
    let app = App::indexed();
    // The settings and the record of git's index such a corpus holds.
    app.db()
        .execute_batch(
            "INSERT OR REPLACE INTO meta (key, value) VALUES
                 ('max_age_days', '1'), ('freshness_check', 'false'),
                 ('local_freshness:1', 'not a record');",
        )
        .unwrap();
    app.age();
    assert_eq!(app.stale_reason(), None);
    app.move_head();
    assert!(app.stale_reason().unwrap().starts_with("app: HEAD moved"));
}

#[test]
fn a_query_never_reads_the_snapshot() {
    let app = App::indexed();
    app.db()
        .execute("DELETE FROM source_freshness", [])
        .unwrap();
    assert_eq!(app.stale_reason(), None);
    app.move_head();
    assert!(app.stale_reason().unwrap().starts_with("app: HEAD moved"));
}

#[test]
fn no_kind_of_source_is_refused_for_its_age() {
    let app = App::indexed();
    app.age();
    for kind in ["local", "git", "document", "guidance"] {
        app.db()
            .execute("UPDATE source SET kind = ?1", [kind])
            .unwrap();
        let args = ["search", "app", "validate_token", "--json"];
        let (stdout, stderr) = ok(&codecite(&app.repo(), app.home(), &args));
        assert_eq!(stderr, "", "{kind}");
        let json: Value = serde_json::from_str(&stdout).unwrap();
        assert!(!json["results"].as_array().unwrap().is_empty(), "{json}");
        assert!(json.get("stale_reason").is_none(), "{kind}: {json}");
        let citation = json["results"][0]["citation"].as_str().unwrap();
        for args in [
            &["grep", "app", "validate_token"][..],
            &["def", "app", "validate_token"],
            &["context", "app", "src/lib.rs"],
            &["read", "app", citation],
            &["cite", "app", citation],
        ] {
            // Relabelled code has no document text; the guidance source
            // below is read instead.
            if matches!(kind, "document" | "guidance") && matches!(args[0], "read" | "cite") {
                continue;
            }
            let (succeeded, stderr) = run(&app, args);
            assert!(succeeded, "{kind} {args:?}: {stderr}");
        }
        // `corpora` agrees, and its age still shows.
        let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["corpora"]));
        let corpora: Value = serde_json::from_str(&stdout).unwrap();
        let listed = &corpora["corpora"][0];
        assert_eq!(listed["stale"], false, "{kind}: {corpora}");
        assert!(listed["age_days"].as_f64().unwrap() > 365.0, "{corpora}");
        for gone in ["stale_reason", "max_age_days", "freshness_check"] {
            assert!(listed.get(gone).is_none(), "{gone}: {corpora}");
        }
    }
}

#[test]
fn if_stale_indexes_an_old_corpus_only_when_it_holds_a_fetched_source() {
    let app = App::indexed();
    let before = runs(&app);
    app.age();
    ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert_eq!(runs(&app), before);

    fs::write(app.home().join("rules.md"), "# Rules\n\nCode MUST work.\n").unwrap();
    let manifest = app.home().join("app.toml");
    fs::write(
        &manifest,
        format!(
            "name = \"app\"\n\n[[source]]\nkind = \"local\"\npath = {:?}\n\n\
             [[source]]\nkind = \"guidance\"\nname = \"rules\"\npath = \"rules.md\"\n",
            app.repo()
        ),
    )
    .unwrap();
    let manifest = manifest.to_str().unwrap();
    let index = ["index", "app", "--manifest", manifest, "--if-stale"];
    ok(&codecite(app.home(), app.home(), &index));
    ok(&codecite(app.home(), app.home(), &index));
    assert_eq!(runs(&app), before + 1);
    app.age();
    // Old, it still answers from the guidance.
    let search = ["search", "app", "code must work", "--json"];
    let (stdout, _) = ok(&codecite(app.home(), app.home(), &search));
    let json: Value = serde_json::from_str(&stdout).unwrap();
    let citation = json["results"][0]["citation"].as_str().unwrap();
    assert!(citation.starts_with("rules@"), "{json}");
    for query in ["read", "cite"] {
        let (succeeded, stderr) = run(&app, &[query, "app", citation]);
        assert!(succeeded, "{query}: {stderr}");
        assert_eq!(stderr, "", "{query}");
    }
    ok(&codecite(app.home(), app.home(), &index));
    assert_eq!(runs(&app), before + 2);
}

#[test]
fn the_human_form_says_stale_on_stderr_only() {
    let app = App::indexed();
    app.move_head();
    for args in [
        &["search", "validate_token"][..],
        &["grep", "validate_token"],
        &["def", "validate_token"],
    ] {
        let (stdout, stderr) = ok(&codecite(&app.repo(), app.home(), args));
        assert!(!stdout.contains("stale"), "{args:?}: {stdout}");
        assert_eq!(stderr.lines().count(), 1, "{args:?}: {stderr}");
        assert!(is_stale_line(&stderr), "{args:?}: {stderr}");
    }
}

/// Whether `line` is the warning a query prints when HEAD moved.
fn is_stale_line(line: &str) -> bool {
    line.starts_with("codecite: stale: app (app: HEAD moved from ")
        && line.trim_end().ends_with("); run codecite index")
}

/// A symbol added since the index run, which `def` can't find there.
const ADDED: &str = "\
/// Added after the index run.
pub fn added_later() {}
";

/// The stderr and whether it succeeded, for `args` run in the checkout.
fn run(app: &App, args: &[&str]) -> (bool, String) {
    let output = codecite(&app.repo(), app.home(), args);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.success(), stderr)
}

#[test]
fn def_of_a_symbol_added_since_indexing_says_the_index_is_stale() {
    let app = App::indexed();
    app.stage_edit(ADDED);
    git(&app.repo(), &["commit", "-q", "-m", "added"]);
    // `def` misses the new symbol but says why it may have: the same line
    // `search` prints, before the error, with or without `--json`.
    for args in [
        &["def", "added_later"][..],
        &["def", "added_later", "--json"],
    ] {
        let (succeeded, stderr) = run(&app, args);
        assert!(!succeeded, "{args:?}: {stderr}");
        let mut lines = stderr.lines();
        assert!(
            lines.next().is_some_and(is_stale_line),
            "{args:?}: {stderr}"
        );
        assert!(
            lines
                .next()
                .is_some_and(|line| line.starts_with("Error: ") && line.contains("added_later")),
            "{args:?}: {stderr}"
        );
    }
    // Indexed again, it finds it.
    app.index();
    let (succeeded, stderr) = run(&app, &["def", "added_later"]);
    assert!(succeeded, "{stderr}");
    assert!(!stderr.contains("stale"), "{stderr}");
}

#[test]
fn a_miss_on_a_fresh_index_does_not_say_stale() {
    let app = App::indexed();
    for args in [
        &["def", "added_later"][..],
        &["def", "added_later", "--json"],
    ] {
        let (succeeded, stderr) = run(&app, args);
        assert!(!succeeded, "{args:?}: {stderr}");
        assert!(stderr.starts_with("Error: "), "{args:?}: {stderr}");
        assert!(!stderr.contains("stale"), "{args:?}: {stderr}");
    }
}

#[test]
fn read_and_cite_failing_on_a_stale_index_say_it_is_stale() {
    let app = App::indexed();
    // A file added since the index run, cited at the commit it ran on.
    let head = Command::new("git")
        .arg("-C")
        .arg(app.repo())
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    let head = String::from_utf8(head.stdout).unwrap();
    fs::write(app.repo().join("src/new.rs"), ADDED).unwrap();
    git(&app.repo(), &["add", "src/new.rs"]);
    git(&app.repo(), &["commit", "-q", "-m", "new"]);
    let citation = format!("app@{}:src/new.rs#L1", head.trim());
    for args in [
        &["read", citation.as_str()][..],
        &["cite", "app", citation.as_str()],
    ] {
        let (succeeded, stderr) = run(&app, args);
        assert!(!succeeded, "{args:?}: {stderr}");
        let (first, rest) = stderr.split_once('\n').unwrap();
        assert!(is_stale_line(first), "{args:?}: {stderr}");
        assert!(
            rest.starts_with("Error: ") && rest.contains("has no indexed file"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn the_stale_line_escapes_control_characters_in_a_source_name() {
    let app = App::indexed();
    app.db()
        .execute(
            "UPDATE source SET name = 'ev\u{1b}]52;c;aGk=\u{7}\ncodecite: forged'",
            [],
        )
        .unwrap();
    app.move_head();
    let args = ["search", "app", "validate_token"];
    let (_, stderr) = ok(&codecite(&app.repo(), app.home(), &args));
    assert_eq!(stderr.lines().count(), 1, "{stderr:?}");
    assert!(
        stderr.starts_with(
            "codecite: stale: app (ev\\u{1b}]52;c;aGk=\\u{7}\\u{a}codecite: forged: HEAD moved"
        ),
        "{stderr:?}"
    );
}

#[test]
fn a_checkout_that_is_gone_says_nothing() {
    // Nothing shows its HEAD moved, and indexing again couldn't clear it.
    let app = App::indexed();
    fs::remove_dir_all(app.repo()).unwrap();
    let args = ["search", "app", "validate_token"];
    let (stdout, stderr) = ok(&codecite(app.home(), app.home(), &args));
    assert!(stdout.contains("validate_token"), "{stdout}");
    assert_eq!(stderr, "");
}

/// How many index runs the corpus records.
fn runs(app: &App) -> i64 {
    app.db()
        .query_row("SELECT count(*) FROM index_run", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn if_stale_leaves_a_fresh_corpus_alone() {
    let app = App::indexed();
    let before = runs(&app);
    let (stdout, stderr) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert_eq!(stdout, "");
    assert!(stderr.contains("codecite: app is up to date"), "{stderr}");
    assert_eq!(runs(&app), before);
}

#[test]
fn if_stale_indexes_a_changed_checkout() {
    let app = App::indexed();
    let before = runs(&app);
    app.move_head();
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert!(stdout.contains("indexed corpus `app`"), "{stdout}");
    assert_eq!(runs(&app), before + 1);
    assert_eq!(app.stale_reason(), None);
}

#[test]
fn if_stale_indexes_a_corpus_never_indexed() {
    let app = App::indexed();
    fs::remove_file(app.home().join("data/codecite/app.db")).unwrap();
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert!(stdout.contains("indexed corpus `app`"), "{stdout}");
    assert_eq!(runs(&app), 1);
}

#[test]
fn if_stale_indexes_a_source_with_no_freshness_record() {
    let app = App::indexed();
    let before = runs(&app);
    app.db()
        .execute("DELETE FROM source_freshness", [])
        .unwrap();
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert!(stdout.contains("indexed corpus `app`"), "{stdout}");
    assert_eq!(runs(&app), before + 1);
    let records: i64 = app
        .db()
        .query_row("SELECT count(*) FROM source_freshness", [], |r| r.get(0))
        .unwrap();
    assert_eq!(records, 1);
}

#[test]
fn if_stale_indexes_after_the_config_changes() {
    let app = App::indexed();
    let before = runs(&app);
    // An ignored config leaves every source fresh, so only the manifest's
    // hash, which a work tree takes from its `.codecite.toml`, can tell.
    fs::write(app.repo().join(".git/info/exclude"), ".codecite.toml\n").unwrap();
    fs::write(app.repo().join(".codecite.toml"), "name = \"app\"\n").unwrap();
    assert_eq!(app.stale_reason(), None);
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert!(stdout.contains("indexed corpus `app`"), "{stdout}");
    assert_eq!(runs(&app), before + 1);
}

#[test]
fn if_stale_leaves_a_rerun_marker_when_another_run_holds_the_lock() {
    let app = App::indexed();
    let lock_path = app.home().join("data/codecite/app.db.lock");
    let marker = app.home().join("data/codecite/app.db.rerun");
    let lock = fs::OpenOptions::new().write(true).open(&lock_path).unwrap();
    lock.lock().unwrap();
    app.move_head();
    let before = runs(&app);

    let (stdout, stderr) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert_eq!(stdout, "");
    assert!(
        stderr.contains(
            "codecite: another run is indexing app; it will index again when it finishes"
        ),
        "{stderr}"
    );
    assert!(marker.exists());
    assert_eq!(runs(&app), before);

    // Without --if-stale a held lock is still an error.
    let output = codecite(&app.repo(), app.home(), &["index"]);
    assert!(!output.status.success());
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("another codecite index run"),
        "{output:?}"
    );

    // The next run to hold the lock takes the marker.
    drop(lock);
    app.index();
    assert!(!marker.exists());
    assert_eq!(app.stale_reason(), None);
}
