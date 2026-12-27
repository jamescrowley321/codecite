//! A local source is judged by its changes, not its age (#338): a query
//! on a corpus whose checkout moved since `codecite index` answers, says
//! `stale` on stderr and carries `stale_reason` in its JSON; indexing again
//! clears both. A query's check is the quick one (#491): HEAD and what is
//! staged, never the files, so it misses a change that isn't staged.
//! `codecite index --if-stale` (#339) finds every change itself.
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

    /// Deletes the record a query checks, leaving the corpus as one
    /// indexed before queries had it.
    fn forget_quick_record(&self) {
        let deleted = self
            .db()
            .execute("DELETE FROM meta WHERE key LIKE 'local_freshness:%'", [])
            .unwrap();
        assert_eq!(deleted, 1);
    }

    fn db(&self) -> rusqlite::Connection {
        rusqlite::Connection::open(self.home().join("data/codecite/app.db")).unwrap()
    }
}

/// What a query says of a staged change.
const STAGED: &str = "staged changes differ";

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
fn a_staged_edit_after_indexing_is_stale_until_reindexed() {
    stale_until_reindexed(|app| app.stage_edit("// edited\n"), STAGED);
}

#[test]
fn a_staged_new_file_is_stale_until_reindexed() {
    stale_until_reindexed(
        |app| {
            fs::write(app.repo().join("src/new.rs"), "fn new() {}\n").unwrap();
            git(&app.repo(), &["add", "src/new.rs"]);
        },
        STAGED,
    );
}

#[test]
fn a_staged_removal_is_stale_until_reindexed() {
    stale_until_reindexed(|app| git(&app.repo(), &["rm", "-q", "README.md"]), STAGED);
}

#[test]
fn a_stash_of_staged_edits_is_stale_until_reindexed() {
    // Indexed with a staged edit: stashing it puts git's index back to
    // HEAD's content, which is another staged content than the run read.
    let app = App::indexed();
    app.stage_edit("// dirty\n");
    app.index();
    assert_eq!(app.stale_reason(), None);
    git(&app.repo(), &["stash", "-q"]);
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: staged changes differ")
    );
    app.index();
    assert_eq!(app.stale_reason(), None);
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
fn a_hard_reset_of_staged_edits_is_stale_until_reindexed() {
    let app = App::indexed();
    app.stage_edit("// dirty\n");
    app.index();
    assert_eq!(app.stale_reason(), None);
    git(&app.repo(), &["reset", "-q", "--hard"]);
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: staged changes differ")
    );
    // Unstaging alone, with the edit left in the work tree, shows too.
    let app = App::indexed();
    app.stage_edit("// dirty\n");
    app.index();
    git(&app.repo(), &["reset", "-q"]);
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: staged changes differ")
    );
}

/// Checks that when a query warns after `stage`, on a checkout indexed
/// after `before`, `codecite index --if-stale` indexes and the warning is
/// gone: the two checks agree, so the warning can be cleared the way it
/// says.
fn if_stale_clears_what_a_query_warns_of(before: impl FnOnce(&App), stage: &[&str]) {
    let app = App::indexed();
    before(&app);
    app.index();
    assert_eq!(app.stale_reason(), None);
    // Nothing in the work tree moves: only git's index does.
    git(&app.repo(), stage);
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: staged changes differ"),
        "{stage:?}"
    );
    let before = runs(&app);
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert!(
        stdout.contains("indexed corpus `app`"),
        "{stage:?}: {stdout}"
    );
    assert_eq!(runs(&app), before + 1);
    assert_eq!(app.stale_reason(), None, "{stage:?}");
    // And it is settled: the next run has nothing to do.
    ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert_eq!(runs(&app), before + 1);
}

#[test]
fn if_stale_clears_the_warning_for_an_edit_staged_after_it_was_indexed() {
    if_stale_clears_what_a_query_warns_of(
        |app| fs::write(app.repo().join("src/lib.rs"), format!("{LIB}{ADDED}")).unwrap(),
        &["add", "src/lib.rs"],
    );
}

#[test]
fn if_stale_clears_the_warning_for_an_untracked_file_staged_after_it_was_indexed() {
    if_stale_clears_what_a_query_warns_of(
        |app| fs::write(app.repo().join("src/new.rs"), "fn new() {}\n").unwrap(),
        &["add", "src/new.rs"],
    );
}

#[test]
fn if_stale_clears_the_warning_for_a_staged_mode_change() {
    if_stale_clears_what_a_query_warns_of(|_| (), &["update-index", "--chmod=+x", "src/lib.rs"]);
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
    app.stage_edit("// edited\n");
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: staged changes differ")
    );
    app.index();
    assert_eq!(app.stale_reason(), None);
}

#[cfg(unix)]
#[test]
fn an_index_file_that_cannot_be_read_is_said_by_the_run_and_never_stale() {
    // git follows a symlink in place of its index file; a query reads
    // only a regular file. The index run says queries check HEAD only,
    // and no query warns, before or after another run.
    let app = App::indexed();
    let gitdir = app.repo().join(".git");
    fs::rename(gitdir.join("index"), gitdir.join("index.real")).unwrap();
    std::os::unix::fs::symlink("index.real", gitdir.join("index")).unwrap();
    for _ in 0..2 {
        let (_, stderr) = ok(&codecite(&app.repo(), app.home(), &["index"]));
        assert!(gitdir.join("index").is_symlink(), "git replaced the link");
        assert!(
            stderr.contains("app: git's index file can't be read, so queries check HEAD only"),
            "{stderr}"
        );
        assert_eq!(app.stale_reason(), None);
        let (succeeded, stderr) = run(&app, &["def", "validate_token"]);
        assert!(succeeded && stderr.is_empty(), "{stderr}");
    }
    // HEAD is still checked.
    fs::write(app.repo().join("README.md"), "# App, again\n").unwrap();
    git(&app.repo(), &["commit", "-q", "-am", "readme again"]);
    assert!(app.stale_reason().unwrap().starts_with("app: HEAD moved"));
}

#[cfg(unix)]
#[test]
fn an_index_file_that_becomes_readable_is_not_stale_until_a_run_reads_it() {
    // The index run could read nothing from a symlinked index file. git's
    // next `git add` puts a regular file in its place, which a query can
    // read but has nothing to compare with.
    let app = App::indexed();
    let index = app.repo().join(".git/index");
    let real = app.home().join("index.real");
    fs::rename(&index, &real).unwrap();
    std::os::unix::fs::symlink(&real, &index).unwrap();
    app.index();
    assert!(index.is_symlink(), "the index run replaced the link");
    app.stage_edit("// edited\n");
    if index.is_symlink() {
        // A git that writes through the link: put the file there itself.
        fs::remove_file(&index).unwrap();
        fs::rename(&real, &index).unwrap();
    }
    assert_eq!(app.stale_reason(), None);
    // `--if-stale` finds the edit, and queries then judge the index.
    let (stdout, stderr) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert!(stdout.contains("indexed corpus `app`"), "{stdout}");
    assert!(!stderr.contains("can't be read"), "{stderr}");
    assert_eq!(app.stale_reason(), None);
    app.stage_edit("// edited again\n");
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: staged changes differ")
    );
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
fn a_refresh_of_gits_index_is_not_stale() {
    let app = App::indexed();
    let index = app.repo().join(".git/index");
    let before = fs::read(&index).unwrap();
    // A touched file makes `git status` write its index again, with the
    // file's new stat and the same staged content.
    app.touch("src/lib.rs");
    git(&app.repo(), &["status", "--porcelain"]);
    git(&app.repo(), &["update-index", "--refresh"]);
    assert_ne!(
        fs::read(&index).unwrap(),
        before,
        "git left its index alone"
    );
    assert_eq!(app.stale_reason(), None);
    app.stage_edit("// edited\n");
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: staged changes differ")
    );
}

#[test]
fn allow_stale_turns_the_check_off_for_one_query() {
    let app = App::indexed();
    app.stage_edit("// edited\n");
    assert!(app.stale_reason().is_some());
    for args in [
        &["search", "validate_token", "--allow-stale", "--json"][..],
        &["grep", "validate_token", "--allow-stale", "--json"],
        &["def", "validate_token", "--allow-stale", "--json"],
    ] {
        let (stdout, stderr) = ok(&codecite(&app.repo(), app.home(), args));
        assert!(!stderr.contains("stale"), "{args:?}: {stderr}");
        let json: Value = serde_json::from_str(&stdout).unwrap();
        assert!(json.get("stale_reason").is_none(), "{args:?}: {json}");
    }
}

#[test]
fn the_manifest_turns_the_check_off() {
    let app = App::indexed();
    fs::write(
        app.repo().join(".codecite.toml"),
        "freshness_check = false\n",
    )
    .unwrap();
    app.index();
    git(
        &app.repo(),
        &["commit", "-q", "--allow-empty", "-m", "more"],
    );
    app.stage_edit("// edited\n");
    assert_eq!(app.stale_reason(), None);
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["corpora"]));
    let corpora: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(corpora["corpora"][0]["stale"], false, "{corpora}");
    assert_eq!(corpora["corpora"][0]["freshness_check"], false, "{corpora}");
    // `--if-stale` still finds the change and indexes.
    let before = runs(&app);
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert!(stdout.contains("indexed corpus `app`"), "{stdout}");
    assert_eq!(runs(&app), before + 1);

    // Turned back on, the next run's corpus checks again.
    fs::write(
        app.repo().join(".codecite.toml"),
        "freshness_check = true\n",
    )
    .unwrap();
    app.index();
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["corpora"]));
    let corpora: Value = serde_json::from_str(&stdout).unwrap();
    assert!(corpora["corpora"][0].get("freshness_check").is_none());
    git(
        &app.repo(),
        &["commit", "-q", "--allow-empty", "-m", "again"],
    );
    assert!(app.stale_reason().unwrap().contains("HEAD moved"));
}

#[test]
fn a_local_source_without_a_record_is_stale() {
    let app = App::indexed();
    app.forget_quick_record();
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: no freshness record")
    );
}

#[test]
fn a_query_never_reads_the_snapshot() {
    let app = App::indexed();
    // No snapshot at all: a query has what it needs in its own record.
    app.db()
        .execute("DELETE FROM source_freshness", [])
        .unwrap();
    assert_eq!(app.stale_reason(), None);
    app.stage_edit("// edited\n");
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: staged changes differ")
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
fn allow_stale_past_the_age_still_says_the_checkout_moved() {
    // A git source makes the age rule judge the corpus the checkout is in.
    let app = App::indexed();
    let db = app.db();
    db.execute(
        "INSERT INTO source (name, kind, url, revision, is_current, indexed_at)
         VALUES ('dep', 'git', 'https://example.com/dep.git', ?1, 1, '2020-01-01T00:00:00Z')",
        ["0".repeat(40)],
    )
    .unwrap();
    db.execute(
        "UPDATE meta SET value = '2020-01-01T00:00:00Z' WHERE key = 'indexed_at'",
        [],
    )
    .unwrap();
    app.stage_edit("// edited\n");
    let (succeeded, stderr) = run(&app, &["def", "validate_token"]);
    assert!(!succeeded, "{stderr}");
    let (stdout, stderr) = ok(&codecite(
        &app.repo(),
        app.home(),
        &["def", "validate_token", "--allow-stale", "--json"],
    ));
    let json: Value = serde_json::from_str(&stdout).unwrap();
    let reason = json["stale_reason"].as_str().unwrap();
    assert_eq!(
        reason,
        "indexed at 2020-01-01T00:00:00Z, more than 30 days ago; app: staged changes differ"
    );
    assert!(
        stderr.contains(&format!(
            "codecite: stale: app ({reason}); run codecite index"
        )),
        "{stderr}"
    );
}

#[test]
fn the_human_form_says_stale_on_stderr_only() {
    let app = App::indexed();
    app.stage_edit("// edited\n");
    for args in [
        &["search", "validate_token"][..],
        &["grep", "validate_token"],
        &["def", "validate_token"],
    ] {
        let (stdout, stderr) = ok(&codecite(&app.repo(), app.home(), args));
        assert!(!stdout.contains("stale"), "{args:?}: {stdout}");
        assert_eq!(
            stderr.trim_end(),
            "codecite: stale: app (app: staged changes differ); run codecite index",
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
    app.stage_edit(ADDED);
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
            Some("codecite: stale: app (app: staged changes differ); run codecite index"),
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
    git(&app.repo(), &["add", "src/new.rs"]);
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
                "codecite: stale: app (app: staged changes differ); run codecite index\nError: "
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
    // A checkout's root can hold an escape sequence, a bell and a newline,
    // and the stale line quotes it when the checkout can't be checked.
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("ev\u{1b}]52;c;aGk=\u{7}\ncodecite: forged");
    fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join(".codecite.toml"), "name = \"app\"\n").unwrap();
    fs::write(repo.join("src/lib.rs"), LIB).unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "lib"]);
    ok(&codecite(&repo, tmp.path(), &["index"]));
    fs::rename(repo.join(".git"), repo.join("not-git")).unwrap();
    let (_, stderr) = ok(&codecite(
        tmp.path(),
        tmp.path(),
        &["search", "app", "validate_token"],
    ));
    assert!(!stderr.contains(['\u{1b}', '\u{7}']), "{stderr:?}");
    assert_eq!(stderr.lines().count(), 1, "{stderr:?}");
    assert!(
        stderr.contains("ev\\u{1b}]52;c;aGk=\\u{7}\\u{a}codecite: forged"),
        "{stderr:?}"
    );
    assert!(
        stderr.starts_with("codecite: stale: app (app: can't check "),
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
fn a_corpus_indexed_before_the_quick_check_says_so_until_indexed_again() {
    let app = App::indexed();
    let before = runs(&app);
    // Such a corpus holds the snapshot and no record for a query.
    app.forget_quick_record();
    // A query answers and says the index must be run again: it never
    // calls the checkout fresh on no evidence.
    assert_eq!(
        app.stale_reason().as_deref(),
        Some("app: no freshness record")
    );
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["corpora"]));
    let corpora: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(corpora["corpora"][0]["stale"], true, "{corpora}");
    // `--if-stale` indexes it, though no file changed, and that clears it.
    let (stdout, _) = ok(&codecite(&app.repo(), app.home(), &["index", "--if-stale"]));
    assert!(stdout.contains("indexed corpus `app`"), "{stdout}");
    assert_eq!(runs(&app), before + 1);
    assert_eq!(app.stale_reason(), None);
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
