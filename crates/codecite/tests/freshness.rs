//! A local source is judged by its changes, not its age (#338): a query
//! on a corpus whose checkout changed since `codecite index` answers, says
//! `stale` on stderr and carries `stale_reason` in its JSON; indexing again
//! clears both. `codecite index --if-stale` (#339) indexes only then.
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

#[test]
fn an_edit_after_indexing_is_stale_until_reindexed() {
    stale_until_reindexed(
        |app| {
            fs::write(app.repo().join("src/lib.rs"), format!("{LIB}// edited\n")).unwrap();
            app.touch("src/lib.rs");
        },
        "src/lib.rs changed",
    );
}

#[test]
fn a_new_untracked_file_is_stale_until_reindexed() {
    stale_until_reindexed(
        |app| {
            fs::write(app.repo().join("src/new.rs"), "fn new() {}\n").unwrap();
            app.touch("src");
        },
        "new untracked files",
    );
}

#[test]
fn editing_a_file_already_dirty_when_indexed_is_stale() {
    let app = App::indexed();
    fs::write(app.repo().join("src/lib.rs"), format!("{LIB}// dirty\n")).unwrap();
    app.index();
    assert_eq!(app.stale_reason(), None);
    fs::write(app.repo().join("src/lib.rs"), format!("{LIB}// dirtier\n")).unwrap();
    app.touch("src/lib.rs");
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: src/lib.rs changed")
    );
}

#[test]
fn a_local_source_without_a_record_is_stale() {
    let app = App::indexed();
    app.db()
        .execute("DELETE FROM source_freshness", [])
        .unwrap();
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: no freshness record")
    );
}

#[test]
fn an_old_local_only_corpus_answers_without_allow_stale() {
    let app = App::indexed();
    app.db()
        .execute(
            "UPDATE meta SET value = '2020-01-01T00:00:00Z' WHERE key = 'indexed_at'",
            [],
        )
        .unwrap();
    assert_eq!(app.stale_reason(), None);
    // `corpora` agrees: not stale, with no reason.
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["corpora"]));
    let corpora: Value = serde_json::from_str(&stdout).unwrap();
    let app_corpus = &corpora["corpora"][0];
    assert_eq!(app_corpus["stale"], false, "{corpora}");
    assert!(app_corpus.get("stale_reason").is_none(), "{corpora}");
}

#[test]
fn an_old_git_source_in_the_corpus_still_refuses() {
    let app = App::indexed();
    let db = app.db();
    db.execute("UPDATE source SET kind = 'git'", []).unwrap();
    db.execute(
        "UPDATE meta SET value = '2020-01-01T00:00:00Z' WHERE key = 'indexed_at'",
        [],
    )
    .unwrap();
    let refused = codecite(
        &app.repo(),
        app.home(),
        &["search", "app", "validate_token"],
    );
    assert!(!refused.status.success());
    let stderr = String::from_utf8_lossy(&refused.stderr);
    assert!(stderr.contains("more than"), "{stderr}");
    // Allowed, it answers and says why it is stale.
    let (stdout, stderr) = ok(&codecite(
        &app.repo(),
        app.home(),
        &["search", "app", "validate_token", "--allow-stale", "--json"],
    ));
    let json: Value = serde_json::from_str(&stdout).unwrap();
    let reason = json["stale_reason"].as_str().unwrap();
    assert!(reason.contains("more than 30 days ago"), "{reason}");
    assert!(
        stderr.contains("codecite: stale: app (indexed at "),
        "{stderr}"
    );
}

#[test]
fn the_human_form_says_stale_on_stderr_only() {
    let app = App::indexed();
    fs::write(app.repo().join("src/lib.rs"), format!("{LIB}// edited\n")).unwrap();
    app.touch("src/lib.rs");
    for args in [
        &["search", "validate_token"][..],
        &["grep", "validate_token"],
        &["def", "validate_token"],
    ] {
        let (stdout, stderr) = ok(&codecite(&app.repo(), app.home(), args));
        assert!(!stdout.contains("stale"), "{args:?}: {stdout}");
        assert_eq!(
            stderr.trim_end(),
            "codecite: stale: app (app: src/lib.rs changed); run codecite index",
            "{args:?}"
        );
    }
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
    fs::write(app.repo().join("src/lib.rs"), format!("{LIB}{ADDED}")).unwrap();
    app.touch("src/lib.rs");
    // `def` misses the new symbol but says why it may have: the same line
    // `search` prints, before the error, with or without `--json`.
    for args in [
        &["def", "added_later"][..],
        &["def", "added_later", "--json"],
    ] {
        let (succeeded, stderr) = run(&app, args);
        assert!(!succeeded, "{args:?}: {stderr}");
        let mut lines = stderr.lines();
        assert_eq!(
            lines.next(),
            Some("codecite: stale: app (app: src/lib.rs changed); run codecite index"),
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
    fs::write(app.repo().join("src/new.rs"), ADDED).unwrap();
    // A file added since the index run, at the commit it ran on.
    let head = Command::new("git")
        .arg("-C")
        .arg(app.repo())
        .args(["rev-parse", "HEAD"])
        .output()
        .unwrap();
    let head = String::from_utf8(head.stdout).unwrap();
    let citation = format!("app@{}:src/new.rs#L1", head.trim());
    for args in [
        &["read", citation.as_str()][..],
        &["cite", "app", citation.as_str()],
    ] {
        let (succeeded, stderr) = run(&app, args);
        assert!(!succeeded, "{args:?}: {stderr}");
        assert!(
            stderr.starts_with(
                "codecite: stale: app (app: new untracked files); run codecite index\nError: "
            ) && stderr.contains("has no indexed file"),
            "{args:?}: {stderr}"
        );
    }
}

#[test]
fn a_refused_old_index_is_not_reported_twice() {
    let app = App::indexed();
    let db = app.db();
    db.execute("UPDATE source SET kind = 'git'", []).unwrap();
    db.execute(
        "UPDATE meta SET value = '2020-01-01T00:00:00Z' WHERE key = 'indexed_at'",
        [],
    )
    .unwrap();
    // The refusal already says the index is stale.
    let (succeeded, stderr) = run(&app, &["def", "validate_token"]);
    assert!(!succeeded, "{stderr}");
    assert!(stderr.starts_with("Error: "), "{stderr}");
    assert!(!stderr.contains("codecite: stale:"), "{stderr}");
}

#[test]
fn the_stale_line_escapes_control_characters_in_a_path() {
    let app = App::indexed();
    // A file name can hold an escape sequence, a bell and a newline.
    let name = "src/\u{1b}]52;c;aGk=\u{7}\ncodecite: forged.rs";
    fs::write(app.repo().join(name), "x\n").unwrap();
    app.index();
    fs::write(app.repo().join(name), "edited\n").unwrap();
    app.touch(name);
    let (_, stderr) = ok(&codecite(
        &app.repo(),
        app.home(),
        &["search", "validate_token"],
    ));
    assert!(!stderr.contains(['\u{1b}', '\u{7}']), "{stderr:?}");
    assert_eq!(stderr.lines().count(), 1, "{stderr:?}");
    assert!(
        stderr.contains("app: src/\\u{1b}]52;c;aGk=\\u{7}\\u{a}codecite: forged.rs changed"),
        "{stderr:?}"
    );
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
    git(
        &app.repo(),
        &["commit", "-q", "--allow-empty", "-m", "more"],
    );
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
    git(
        &app.repo(),
        &["commit", "-q", "--allow-empty", "-m", "more"],
    );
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
