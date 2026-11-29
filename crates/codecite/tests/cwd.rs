//! The query commands without a corpus (#337): each finds the corpus
//! indexing the current directory, as `codecite corpora --for .` does.
//! Linux only, since other platforms ignore `XDG_DATA_HOME`.
#![cfg(target_os = "linux")]

use std::fs;
use std::path::Path;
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
        .args(["-c", "protocol.file.allow=always"])
        .args(args)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .status()
        .unwrap();
    assert!(status.success(), "git {args:?}");
}

fn repo_with(dir: &Path, files: &[(&str, &str)]) {
    fs::create_dir_all(dir).unwrap();
    git(dir, &["init", "-q"]);
    for (path, text) in files {
        let path = dir.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
    git(dir, &["add", "."]);
    git(dir, &["commit", "-q", "-m", "init"]);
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

/// The stdout of a run that must succeed.
fn stdout(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).unwrap()
}

/// The stderr of a run that must fail.
fn stderr(output: &Output) -> String {
    assert!(!output.status.success(), "succeeded unexpectedly");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

const LIB: &str = "\
/// Checks a bearer token before any handler runs.
pub fn validate_token(token: &str) -> bool {
    !token.is_empty()
}
";

/// A repository `app` indexed with `codecite index`, and its `src`.
fn indexed_app(tmp: &Path) -> std::path::PathBuf {
    let repo = tmp.join("app");
    repo_with(&repo, &[("src/lib.rs", LIB), ("README.md", "# App\n")]);
    stdout(&codecite(&repo, tmp, &["index"]));
    repo.join("src")
}

#[test]
fn query_commands_take_the_corpus_from_the_directory() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let src = indexed_app(home);

    for args in [
        &["search", "validate_token"][..],
        &["search", "validate", "token"],
        &["search", "app", "validate_token"],
        &["search", "app", "validate", "token"],
    ] {
        let out = stdout(&codecite(&src, home, args));
        assert!(
            out.contains("app@") && out.contains("src/lib.rs"),
            "{args:?}: {out}"
        );
    }

    let grep = stdout(&codecite(&src, home, &["grep", "fn", "validate_token"]));
    assert!(grep.contains("src/lib.rs#L2"), "{grep}");
    let grep = stdout(&codecite(&src, home, &["grep", "app", "validate_token"]));
    assert!(grep.contains("src/lib.rs#L2"), "{grep}");

    let def = stdout(&codecite(&src, home, &["def", "validate_token"]));
    assert!(def.contains("1 definition"), "{def}");
    let citation = def
        .lines()
        .nth(1)
        .and_then(|line| line.split(" · ").next())
        .unwrap()
        .to_owned();
    let read = stdout(&codecite(&src, home, &["read", &citation]));
    assert!(read.contains("pub fn validate_token"), "{read}");
    let read = stdout(&codecite(&src, home, &["read", "app", &citation]));
    assert!(read.contains("pub fn validate_token"), "{read}");

    let context = stdout(&codecite(&src, home, &["context", "lib.rs"]));
    assert!(!context.is_empty());

    // refs and graph get as far as the store: no SCIP index here.
    for args in [
        &["refs", "validate_token"][..],
        &["graph", "callers", "validate_token"],
    ] {
        let err = stderr(&codecite(&src, home, args));
        assert!(err.contains("no SCIP index covers"), "{args:?}: {err}");
    }
}

#[test]
fn outside_every_corpus_the_error_says_what_to_do() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    indexed_app(home);
    let outside = home.join("elsewhere");
    fs::create_dir(&outside).unwrap();

    let err = stderr(&codecite(&outside, home, &["search", "foo"]));
    assert!(err.contains("no corpus indexes"), "{err}");
    assert!(err.contains("run `codecite index` here"), "{err}");
    let err = stderr(&codecite(&outside, home, &["def", "foo"]));
    assert!(err.contains("no corpus indexes"), "{err}");

    // A misspelt corpus reads as it did before: the store names the known
    // corpora.
    let err = stderr(&codecite(&outside, home, &["search", "nosuch", "foo"]));
    assert!(
        err.contains("unknown corpus `nosuch`; known corpora: app"),
        "{err}"
    );

    // A named corpus works from anywhere.
    let out = stdout(&codecite(
        &outside,
        home,
        &["search", "app", "validate_token"],
    ));
    assert!(out.contains("src/lib.rs"), "{out}");
}

#[test]
fn several_corpora_for_the_directory_are_listed() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let lib = home.join("lib");
    repo_with(&lib, &[("lib.rs", "pub fn submodule_marker() {}\n")]);
    let parent = home.join("parent");
    repo_with(&parent, &[("main.rs", "fn parent_marker() {}\n")]);
    let lib_url = lib.to_str().unwrap();
    git(&parent, &["submodule", "add", "-q", lib_url, "vendor/lib"]);
    git(&parent, &["commit", "-q", "-m", "add lib"]);
    stdout(&codecite(&parent, home, &["index"]));
    let sub = parent.join("vendor/lib");
    stdout(&codecite(&sub, home, &["index"]));

    let err = stderr(&codecite(&sub, home, &["search", "submodule_marker"]));
    assert!(err.contains("several corpora index"), "{err}");
    assert!(err.contains("lib, parent"), "{err}");
    assert!(err.contains("codecite search lib ..."), "{err}");

    let found = stdout(&codecite(
        &sub,
        home,
        &["search", "lib", "submodule_marker"],
    ));
    assert!(found.contains("lib.rs"), "{found}");
    // The parent alone indexes its own root.
    let parent_hit = stdout(&codecite(&parent, home, &["search", "parent_marker"]));
    assert!(parent_hit.contains("main.rs"), "{parent_hit}");
}
