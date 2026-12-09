//! `codecite index` end to end: a real git checkout, a manifest, and the
//! corpus file under a temporary `XDG_DATA_HOME`. Linux only, since other
//! platforms ignore `XDG_DATA_HOME`.
#![cfg(target_os = "linux")]

use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::{Command, Output};
use std::thread::JoinHandle;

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

/// Runs the binary in `cwd` with its data directory under `home`. git
/// never looks above `home`'s parent for a repository, so a temp dir inside
/// a checkout still counts as outside every repository.
fn codecite(cwd: &Path, home: &Path, args: &[&str]) -> Output {
    codecite_command(cwd, home, args).output().unwrap()
}

fn stdout(output: &Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout.clone()).unwrap()
}

#[test]
fn index_writes_the_corpus_file_and_reindexes_incrementally() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("app");
    fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join("src/lib.rs"), "pub fn validate_token() {}\n").unwrap();
    fs::write(repo.join("README.md"), "# App\n").unwrap();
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

    let first = stdout(&codecite(&work, tmp.path(), &["index", "demo"]));
    assert!(
        first.contains("documents: 2 written, 0 unchanged, 0 removed"),
        "{first}"
    );
    assert!(tmp.path().join("data/codecite/demo.db").is_file());
    assert!(!work.join("corpora/demo.db").exists());

    fs::write(repo.join("README.md"), "# App, changed\n").unwrap();
    let second = stdout(&codecite(&work, tmp.path(), &["index", "demo"]));
    assert!(
        second.contains("documents: 1 written, 1 unchanged, 0 removed"),
        "{second}"
    );
}

/// The stdout of `git -C <dir> <args>`, trimmed.
fn git_out(dir: &Path, args: &[&str]) -> String {
    let output = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

#[test]
fn a_git_source_is_cloned_once_and_cited_at_its_commit() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("app");
    fs::create_dir_all(repo.join("src")).unwrap();
    git(&repo, &["init", "-q"]);
    fs::write(repo.join("src/lib.rs"), "pub fn validate_token() {}\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    // A bare remote served over file://, so the clone is a partial one.
    let remote = tmp.path().join("remote/app.git");
    fs::create_dir_all(&remote).unwrap();
    git(&remote, &["init", "-q", "--bare"]);
    git(&remote, &["config", "uploadpack.allowFilter", "true"]);
    let url = format!("file://{}", remote.display());
    git(&repo, &["push", "-q", &url, "HEAD:refs/heads/main"]);
    let commit = git_out(&repo, &["rev-parse", "HEAD"]);

    let work = tmp.path().join("work");
    fs::create_dir_all(work.join("corpora")).unwrap();
    let pin = |commit: &str| {
        fs::write(
            work.join("corpora/demo.toml"),
            format!("name = \"demo\"\n\n[[source]]\nurl = {url:?}\ncommit = {commit:?}\n"),
        )
        .unwrap();
    };
    pin(&commit);
    let first = stdout(&codecite(&work, tmp.path(), &["index", "demo"]));
    assert!(
        first.contains("documents: 1 written, 0 unchanged, 0 removed"),
        "{first}"
    );
    let repos = tmp.path().join("cache/codecite/repos");
    // One clone, and the lock file beside it.
    assert_eq!(fs::read_dir(&repos).unwrap().count(), 2);

    let citation = format!("app@{}:src/lib.rs#L1", &commit[..7]);
    let read = stdout(&codecite(&work, tmp.path(), &["read", "demo", &citation]));
    assert!(read.contains("validate_token"), "{read}");

    // `corpora`, run anywhere, checks the pins of the manifest the corpus
    // was indexed from: held, then moved on to a commit not indexed yet.
    let pins = || -> serde_json::Value {
        let listed: serde_json::Value =
            serde_json::from_str(&stdout(&codecite(tmp.path(), tmp.path(), &["corpora"]))).unwrap();
        listed["corpora"][0].clone()
    };
    let held = pins();
    assert_eq!(held["pins_stale"], false, "{held}");
    assert_eq!(held.get("stale_pins"), None, "{held}");
    fs::write(repo.join("src/lib.rs"), "pub fn refresh_token() {}\n").unwrap();
    git(&repo, &["commit", "-q", "-am", "next"]);
    git(&repo, &["push", "-q", &url, "HEAD:refs/heads/main"]);
    let next = git_out(&repo, &["rev-parse", "HEAD"]);
    pin(&next);
    let moved = pins();
    assert_eq!(moved["pins_stale"], true, "{moved}");
    assert_eq!(moved["stale"], false, "{moved}");
    assert_eq!(
        moved["stale_pins"],
        serde_json::json!([{"source": "app", "pinned": next, "stored": [commit]}])
    );

    // A commit the remote doesn't have is an error naming it.
    pin(&"0".repeat(40));
    let missing = codecite(&work, tmp.path(), &["index", "demo"]);
    assert!(!missing.status.success());
    let stderr = String::from_utf8_lossy(&missing.stderr);
    assert!(
        stderr.contains(&format!("has no commit {}", "0".repeat(40))),
        "{stderr}"
    );

    // With the remote gone, the clone still has the pinned commit.
    fs::remove_dir_all(tmp.path().join("remote")).unwrap();
    pin(&commit);
    let offline = stdout(&codecite(&work, tmp.path(), &["index", "demo"]));
    assert!(
        offline.contains("documents: 0 written, 1 unchanged, 0 removed"),
        "{offline}"
    );

    // A FIFO in the manifest's place (a writer that never comes) neither
    // hangs `corpora` nor gives a pin verdict: the manifest can't be read.
    // This FIFO is in place before the call, so the path pre-check turns it
    // away. The unit tests in codecite-index guard the rest:
    // `manifest_pins_never_opens_a_fifo` (no open at all) and
    // `manifest_pins_never_waits_on_a_fifo` (the open after the check, which
    // a FIFO swapped in meets).
    let manifest = work.join("corpora/demo.toml");
    fs::remove_file(&manifest).unwrap();
    let made = Command::new("mkfifo").arg(&manifest).status().unwrap();
    assert!(made.success());
    let listed: serde_json::Value = serde_json::from_str(&stdout(&within_ten_seconds(
        codecite_command(tmp.path(), tmp.path(), &["corpora"]),
    )))
    .unwrap();
    let corpus = &listed["corpora"][0];
    assert_eq!(corpus.get("pins_stale"), None, "{corpus}");
}

/// [`codecite`]'s command, not yet run.
fn codecite_command(cwd: &Path, home: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_codecite"));
    command
        .current_dir(cwd)
        .env("HOME", home)
        .env("XDG_DATA_HOME", home.join("data"))
        .env("XDG_CACHE_HOME", home.join("cache"))
        .args(args);
    command
}

/// Runs `command` to the end, killing it and failing the test if it takes
/// over ten seconds.
fn within_ten_seconds(mut command: Command) -> Output {
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let start = Instant::now();
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(10) {
            child.kill().unwrap();
            panic!("codecite hung");
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    child.wait_with_output().unwrap()
}

#[test]
fn index_errors_name_the_problem() {
    let tmp = tempfile::tempdir().unwrap();
    let missing = codecite(tmp.path(), tmp.path(), &["index", "nope"]);
    assert!(!missing.status.success());
    let stderr = String::from_utf8_lossy(&missing.stderr);
    assert!(
        stderr.contains("reading manifest corpora/nope.toml"),
        "{stderr}"
    );

    let escape = codecite(tmp.path(), tmp.path(), &["index", "../etc"]);
    assert!(!escape.status.success());
    assert!(String::from_utf8_lossy(&escape.stderr).contains("invalid corpus name"));

    fs::write(tmp.path().join("other.toml"), "name = \"other\"\n").unwrap();
    let mismatch = codecite(
        tmp.path(),
        tmp.path(),
        &["index", "demo", "--manifest", "other.toml"],
    );
    assert!(!mismatch.status.success());
    assert!(String::from_utf8_lossy(&mismatch.stderr).contains("is for corpus `other`"));
}

/// Serves `body` on 127.0.0.1 for exactly `requests` requests, then stops,
/// so any later download fails to connect. Returns the URL and the thread.
fn serve(body: &'static [u8], requests: usize) -> (String, JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/rfc9449.html", listener.local_addr().unwrap());
    let thread = std::thread::spawn(move || {
        for stream in listener.incoming().take(requests) {
            let mut stream = stream.unwrap();
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            while reader.read_line(&mut line).unwrap() > 0 && line != "\r\n" {
                line.clear();
            }
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            stream.write_all(head.as_bytes()).unwrap();
            stream.write_all(body).unwrap();
        }
    });
    (url, thread)
}

fn document_manifest(work: &Path, url: &str, sha256: &str) {
    fs::create_dir_all(work.join("corpora")).unwrap();
    fs::write(
        work.join("corpora/specs.toml"),
        format!(
            "name = \"specs\"\n\n[[source]]\nkind = \"document\"\nname = \"rfc9449\"\n\
             url = {url:?}\nsha256 = {sha256:?}\ncurrent = true\n"
        ),
    )
    .unwrap();
}

#[test]
fn documents_are_pinned_by_hash_and_cached() {
    // The smallest xml2rfc v3 page: one numbered section.
    const SPEC: &[u8] = b"<section id=\"section-1\"><h2><a href=\"#section-1\" \
        class=\"section-number selfRef\">1. </a><a href=\"#name-introduction\" \
        class=\"section-name selfRef\">Introduction</a></h2>\n\
        <p>A client MUST send a DPoP proof.</p></section>\n";
    const SPEC_SHA256: &str = "14fc279128304abd07e3ae5da78db59f24f3916bd17e4579545e26eeeb29aef9";
    let old_pin = "0".repeat(64);
    let tmp = tempfile::tempdir().unwrap();
    let work = tmp.path().join("work");
    // Two downloads: --print-hashes, then the run that finds the mismatch.
    let (url, server) = serve(SPEC, 2);
    document_manifest(&work, &url, &old_pin);

    let hashes = stdout(&codecite(
        &work,
        tmp.path(),
        &["index", "specs", "--print-hashes"],
    ));
    assert_eq!(hashes, format!("{SPEC_SHA256}  rfc9449  {url}\n"));
    assert!(!tmp.path().join("data/codecite/specs.db").exists());

    let mismatch = codecite(&work, tmp.path(), &["index", "specs"]);
    assert!(!mismatch.status.success());
    let stderr = String::from_utf8_lossy(&mismatch.stderr);
    assert!(stderr.contains("document `rfc9449`"), "{stderr}");
    assert!(stderr.contains(&old_pin), "{stderr}");
    assert!(stderr.contains(SPEC_SHA256), "{stderr}");
    server.join().unwrap();

    // Re-pinned: the bytes --print-hashes fetched are in the cache, so the
    // run works with the server gone.
    document_manifest(&work, &url, SPEC_SHA256);
    let indexed = stdout(&codecite(&work, tmp.path(), &["index", "specs"]));
    assert!(
        indexed.contains("fetched: 0 downloaded, 1 from the cache"),
        "{indexed}"
    );
    assert!(
        indexed.contains("documents: 1 written, 0 unchanged, 0 removed"),
        "{indexed}"
    );
    let pinned = stdout(&codecite(&work, tmp.path(), &["index", "specs"]));
    assert!(pinned.contains("1 from the cache"), "{pinned}");
    assert!(
        pinned.contains("documents: 0 written, 1 unchanged, 0 removed"),
        "{pinned}"
    );
    assert!(
        tmp.path()
            .join("cache/codecite/documents")
            .join(SPEC_SHA256)
            .is_file()
    );
}

/// A repository at `dir` whose one commit holds `files` (path, text).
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

/// The stderr of a run that must fail.
fn stderr(output: &Output) -> String {
    assert!(!output.status.success(), "succeeded unexpectedly");
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn index_without_a_corpus_indexes_the_work_tree() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let repo = tmp.path().join("app");
    repo_with(&repo, &[("src/lib.rs", "pub fn validate_token() {}\n")]);

    // From a subdirectory: the corpus is the whole tree, named after it.
    let first = stdout(&codecite(&repo.join("src"), home, &["index"]));
    let db = home.join("data/codecite/app.db");
    assert!(
        first.contains(&format!("indexed corpus `app` into {}", db.display())),
        "{first}"
    );
    assert!(first.contains("documents: 1 written"), "{first}");
    assert!(db.is_file());
    let found = stdout(&codecite(home, home, &["search", "app", "validate_token"]));
    assert!(found.contains("src/lib.rs"), "{found}");

    // Again from the root: the same tree reindexes the same corpus.
    let again = stdout(&codecite(&repo, home, &["index"]));
    assert!(
        again.contains("documents: 0 written, 1 unchanged, 0 removed"),
        "{again}"
    );

    // Another tree whose root has the same name is refused, and the first
    // corpus is left alone.
    let other = tmp.path().join("elsewhere/app");
    repo_with(&other, &[("main.rs", "fn other_tree() {}\n")]);
    let refused = stderr(&codecite(&other, home, &["index"]));
    let root = repo.canonicalize().unwrap();
    assert!(
        refused.contains(&format!("corpus `app` already holds {}", root.display())),
        "{refused}"
    );
    assert!(refused.contains("set `name` in"), "{refused}");
    assert!(refused.contains(".codecite.toml"), "{refused}");
    let kept = stdout(&codecite(home, home, &["search", "app", "validate_token"]));
    assert!(kept.contains("src/lib.rs"), "{kept}");

    // So is a name a manifest's corpus already uses.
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
    stdout(&codecite(&work, home, &["index", "demo"]));
    let demo = tmp.path().join("other/demo");
    repo_with(&demo, &[("lib.rs", "fn demo_tree() {}\n")]);
    let refused = stderr(&codecite(&demo, home, &["index"]));
    let manifest = work.join("corpora/demo.toml").canonicalize().unwrap();
    assert!(
        refused.contains(&format!(
            "corpus `demo` already holds the sources of manifest {}",
            manifest.display()
        )),
        "{refused}"
    );

    // Even from the very tree the manifest lists: a work-tree run would
    // drop the manifest's settings and its other sources.
    let listed = tmp.path().join("listed/shared");
    repo_with(&listed, &[("lib.rs", "fn shared_tree() {}\n")]);
    fs::write(
        work.join("corpora/shared.toml"),
        format!(
            "name = \"shared\"\n\n[[source]]\nkind = \"local\"\nname = \"kept\"\npath = {:?}\n",
            listed.to_str().unwrap()
        ),
    )
    .unwrap();
    stdout(&codecite(&work, home, &["index", "shared"]));
    let refused = stderr(&codecite(&listed, home, &["index"]));
    assert!(
        refused.contains("corpus `shared` already holds the sources of manifest"),
        "{refused}"
    );

    // A linked worktree is its own tree, with its own corpus.
    git(&repo, &["worktree", "add", "-q", "../app-wt"]);
    let wt = stdout(&codecite(&tmp.path().join("app-wt"), home, &["index"]));
    assert!(wt.contains("indexed corpus `app-wt`"), "{wt}");
    let main = stdout(&codecite(&repo, home, &["index"]));
    assert!(main.contains("0 written, 1 unchanged"), "{main}");

    // So is a worktree whose directory has the main checkout's name: its
    // corpus adds a hash of its root, and both reindex as themselves.
    git(&repo, &["worktree", "add", "-q", "../wt/app"]);
    let same = codecite(&tmp.path().join("wt/app"), home, &["index"]);
    let out = stdout(&same);
    let named = out.split('`').nth(1).expect("a corpus name").to_owned();
    assert!(
        named.starts_with("app-") && named.len() == "app-".len() + 8,
        "{out}"
    );
    let note = String::from_utf8_lossy(&same.stderr);
    assert!(note.contains("is a worktree of"), "{note}");
    let again = stdout(&codecite(&tmp.path().join("wt/app"), home, &["index"]));
    assert!(
        again.contains(&format!("indexed corpus `{named}`")),
        "{again}"
    );
    assert!(again.contains("0 written, 1 unchanged"), "{again}");
    let main = stdout(&codecite(&repo, home, &["index"]));
    assert!(main.contains("indexed corpus `app`"), "{main}");
    assert!(main.contains("0 written, 1 unchanged"), "{main}");
}

#[test]
fn codecite_toml_names_the_corpus_and_filters_it() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let repo = tmp.path().join("app");
    repo_with(
        &repo,
        &[
            (
                ".codecite.toml",
                "name = \"named\"\nexclude = [\"skip/**\"]\n",
            ),
            ("keep.rs", "fn kept_marker() {}\n"),
            ("skip/gone.rs", "fn skipped_marker() {}\n"),
        ],
    );
    let run = codecite(&repo, home, &["index"]);
    let out = stdout(&run);
    assert!(out.contains("indexed corpus `named`"), "{out}");
    // A name the directory doesn't give is pointed out.
    let note = String::from_utf8_lossy(&run.stderr);
    assert!(
        note.contains(".codecite.toml names this corpus `named`"),
        "{note}"
    );
    let kept = stdout(&codecite(home, home, &["search", "named", "kept_marker"]));
    assert!(kept.contains("keep.rs"), "{kept}");
    let skipped = stdout(&codecite(
        home,
        home,
        &["search", "named", "skipped_marker"],
    ));
    assert!(!skipped.contains("gone.rs"), "{skipped}");

    fs::write(repo.join(".codecite.toml"), "colour = \"blue\"\n").unwrap();
    let unknown = stderr(&codecite(&repo, home, &["index"]));
    assert!(unknown.contains("colour"), "{unknown}");

    fs::write(repo.join(".codecite.toml"), "scip = \"index.scip\"\n").unwrap();
    let scip = stderr(&codecite(&repo, home, &["index"]));
    assert!(scip.contains("per-user config"), "{scip}");
}

#[test]
fn generated_vendored_lockfiles_and_minified_are_skipped_by_default() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let repo = tmp.path().join("app");
    // One line of over 4 KiB: a bundler's output.
    let bundle = format!(
        "var minified_marker=1;{}\n",
        "function a(b){return b+1};".repeat(200)
    );
    repo_with(
        &repo,
        &[
            // Odd spacing (tabs, runs of spaces) and a pattern that matches
            // a path with spaces in it.
            (
                ".gitattributes",
                "gen/**   linguist-generated\n\
                 \tvendor/**\t\tlinguist-vendored  \n\
                 odd?dir/**  \t linguist-generated=true\n",
            ),
            ("src/lib.rs", "pub fn kept_marker() {}\n"),
            ("gen/api.rs", "pub fn generated_marker() {}\n"),
            ("odd dir/made by tool.rs", "pub fn spaced_marker() {}\n"),
            ("vendor/dep.rs", "pub fn vendored_marker() {}\n"),
            (
                "Cargo.lock",
                "[[package]]\nname = \"lockfile_marker\"\nversion = \"1.0.0\"\n",
            ),
            ("dist/app.js", &bundle),
        ],
    );
    let out = stdout(&codecite(&repo, home, &["index"]));
    for count in ["2 generated", "1 vendored", "1 lockfile", "1 minified"] {
        assert!(out.contains(count), "{count}: {out}");
    }
    let search = |query: &str| stdout(&codecite(home, home, &["search", "app", query]));
    assert!(search("kept_marker").contains("src/lib.rs"));
    for (marker, path) in [
        ("generated_marker", "gen/api.rs"),
        ("spaced_marker", "made by tool.rs"),
        ("vendored_marker", "vendor/dep.rs"),
        ("lockfile_marker", "Cargo.lock"),
        ("minified_marker", "dist/app.js"),
    ] {
        let hits = search(marker);
        assert!(!hits.contains(path), "{marker}: {hits}");
    }

    // `include_generated = true` keeps every one of them.
    fs::write(repo.join(".codecite.toml"), "include_generated = true\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "include generated"]);
    let out = stdout(&codecite(&repo, home, &["index"]));
    for reason in ["generated", "vendored", "lockfile", "minified"] {
        assert!(!out.contains(reason), "{reason}: {out}");
    }
    for (marker, path) in [
        ("generated_marker", "gen/api.rs"),
        ("spaced_marker", "made by tool.rs"),
        ("vendored_marker", "vendor/dep.rs"),
        ("lockfile_marker", "Cargo.lock"),
        ("minified_marker", "dist/app.js"),
    ] {
        let hits = search(marker);
        assert!(hits.contains(path), "{marker}: {hits}");
    }
}

#[test]
fn files_over_one_mib_are_indexed_up_to_max_file_size() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let repo = tmp.path().join("app");
    // About 2 MiB of ordinary short lines, so only its size stands out.
    let large = format!(
        "pub fn large_file_marker() {{}}\n{}",
        "// a line of filler text\n".repeat(84_000)
    );
    assert!(large.len() > 2 * 1024 * 1024 - 64 * 1024, "{}", large.len());
    repo_with(&repo, &[("src/large.rs", &large)]);
    let out = stdout(&codecite(&repo, home, &["index"]));
    assert!(!out.contains("oversized"), "{out}");
    let search = || {
        stdout(&codecite(
            home,
            home,
            &["search", "app", "large_file_marker"],
        ))
    };
    assert!(search().contains("src/large.rs"));

    fs::write(repo.join(".codecite.toml"), "max_file_size = \"1 MiB\"\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "cap"]);
    let out = stdout(&codecite(&repo, home, &["index"]));
    assert!(out.contains("1 oversized"), "{out}");
    assert!(!search().contains("src/large.rs"));
}

#[test]
fn a_submodule_is_its_own_corpus() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let lib = tmp.path().join("lib");
    repo_with(&lib, &[("lib.rs", "pub fn submodule_marker() {}\n")]);
    let parent = tmp.path().join("parent");
    repo_with(&parent, &[("main.rs", "fn parent_marker() {}\n")]);
    git(
        &parent,
        &[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            lib.to_str().unwrap(),
            "vendor/lib",
        ],
    );
    git(&parent, &["commit", "-q", "-m", "add lib"]);

    stdout(&codecite(&parent, home, &["index"]));
    let none = stdout(&codecite(
        home,
        home,
        &["search", "parent", "submodule_marker"],
    ));
    assert!(!none.contains("lib.rs"), "{none}");

    let sub = stdout(&codecite(&parent.join("vendor/lib"), home, &["index"]));
    assert!(sub.contains("indexed corpus `lib`"), "{sub}");
    let found = stdout(&codecite(
        home,
        home,
        &["search", "lib", "submodule_marker"],
    ));
    assert!(found.contains("lib.rs"), "{found}");
}

#[test]
fn index_without_a_corpus_needs_a_work_tree() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let bare = tmp.path().join("bare.git");
    fs::create_dir_all(&bare).unwrap();
    git(&bare, &["init", "-q", "--bare"]);
    let err = stderr(&codecite(&bare, home, &["index"]));
    assert!(err.contains("has no work tree"), "{err}");

    let plain = tmp.path().join("plain");
    fs::create_dir_all(&plain).unwrap();
    let err = stderr(&codecite(&plain, home, &["index"]));
    assert!(err.contains("not inside a git work tree"), "{err}");
}

/// The text `codecite-bench --describe` reads as "built without the
/// feature", taken from its source: its `NO_FEATURE`.
#[cfg(not(feature = "embeddings"))]
fn bench_no_feature() -> &'static str {
    let source = include_str!("../../codecite-bench/src/describe.rs");
    let line = source
        .lines()
        .find(|l| l.starts_with("const NO_FEATURE: &str = "))
        .expect("codecite-bench's describe.rs defines NO_FEATURE");
    line.split_once("= \"")
        .and_then(|(_, rest)| rest.strip_suffix("\";"))
        .expect("NO_FEATURE is one string literal")
}

/// The describe benchmark skips its dense and hybrid arms when the
/// embedded index fails with its `NO_FEATURE` text, so a change to this
/// error's wording must change that too, or the skip becomes a failure.
#[cfg(not(feature = "embeddings"))]
#[test]
fn the_describe_benchmark_recognises_the_no_feature_error() {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("app");
    repo_with(&repo, &[("src/lib.rs", "pub fn validate_token() {}\n")]);
    let manifest = tmp.path().join("demo.toml");
    fs::write(
        &manifest,
        format!(
            "name = \"demo\"\nretrieval = \"hybrid\"\n\n[[source]]\nkind = \"local\"\npath = {:?}\n",
            repo.to_str().unwrap()
        ),
    )
    .unwrap();
    let output = codecite(
        tmp.path(),
        tmp.path(),
        &["index", "demo", "--manifest", manifest.to_str().unwrap()],
    );
    assert!(!output.status.success());
    let err = stderr(&output);
    assert!(err.contains(bench_no_feature()), "{err}");
}

#[cfg(not(feature = "embeddings"))]
#[test]
fn without_the_feature_the_field_is_an_error_naming_it() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let repo = tmp.path().join("app");
    repo_with(&repo, &[("src/lib.rs", "pub fn validate_token() {}\n")]);
    let work = tmp.path().join("work");
    fs::create_dir_all(work.join("corpora")).unwrap();
    fs::write(
        work.join("corpora/demo.toml"),
        format!(
            "name = \"demo\"\nretrieval = \"hybrid\"\n\n[[source]]\nkind = \"local\"\npath = {:?}\n",
            repo.to_str().unwrap()
        ),
    )
    .unwrap();

    let refused = stderr(&codecite(&work, home, &["index", "demo"]));
    assert!(
        refused.contains("corpus `demo` sets `retrieval = \"hybrid\"`"),
        "{refused}"
    );
    assert!(refused.contains("the `embeddings` feature"), "{refused}");
    assert!(!home.join("data/codecite/demo.db").exists());

    // A work tree's `.codecite.toml` says the same for `dense`.
    fs::write(repo.join(".codecite.toml"), "retrieval = \"dense\"\n").unwrap();
    let refused = stderr(&codecite(&repo, home, &["index"]));
    assert!(
        refused.contains("corpus `app` sets `retrieval = \"dense\"`"),
        "{refused}"
    );
    assert!(!home.join("data/codecite/app.db").exists());

    // With `bm25`, the default, the corpus indexes as it always has.
    fs::write(repo.join(".codecite.toml"), "retrieval = \"bm25\"\n").unwrap();
    let plain = stdout(&codecite(&repo, home, &["index"]));
    assert!(!plain.contains("embed"), "{plain}");
}

/// The field `retrieval` replaced fails the manifest, naming its successor,
/// in any build.
#[test]
fn the_old_embeddings_field_is_an_error_naming_retrieval() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    let work = tmp.path().join("work");
    fs::create_dir_all(work.join("corpora")).unwrap();
    fs::write(
        work.join("corpora/demo.toml"),
        "name = \"demo\"\nembeddings = true\n",
    )
    .unwrap();
    let refused = stderr(&codecite(&work, home, &["index", "demo"]));
    assert!(
        refused.contains("`embeddings` is no longer a manifest field"),
        "{refused}"
    );
    assert!(refused.contains("retrieval = \"hybrid\""), "{refused}");
    assert!(!home.join("data/codecite/demo.db").exists());
}

/// How search ranks is the manifest's alone: `index` has no override.
#[test]
fn index_has_no_embeddings_flag() {
    let tmp = tempfile::tempdir().unwrap();
    let refused = stderr(&codecite(
        tmp.path(),
        tmp.path(),
        &["index", "--embeddings"],
    ));
    assert!(refused.contains("unexpected argument"), "{refused}");
}

/// With the feature and a filled model cache in `CODECITE_EMBED_MODEL_DIR`,
/// a work tree whose `.codecite.toml` sets `retrieval = "hybrid"` embeds
/// its chunks once.
#[cfg(feature = "embeddings")]
#[test]
#[ignore = "needs CODECITE_EMBED_MODEL_DIR: a model cache filled by codecite-embed's probe"]
fn with_the_feature_hybrid_embeds_each_chunk_once() {
    let models = std::env::var_os("CODECITE_EMBED_MODEL_DIR")
        .expect("CODECITE_EMBED_MODEL_DIR names a filled model cache");
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    fs::create_dir_all(home.join("cache/codecite")).unwrap();
    std::os::unix::fs::symlink(
        Path::new(&models).canonicalize().unwrap(),
        home.join("cache/codecite/models"),
    )
    .unwrap();
    let repo = tmp.path().join("app");
    repo_with(
        &repo,
        &[
            (
                "src/lib.rs",
                "pub fn validate_token() {}\n\npub struct Client;\n",
            ),
            ("README.md", "# App\n\nValidates the token.\n"),
        ],
    );

    let plain = stdout(&codecite(&repo, home, &["index"]));
    assert!(!plain.contains("embed"), "{plain}");
    // Switched to `hybrid`, the corpus is stale and every chunk embedded,
    // `.codecite.toml`'s own among them.
    fs::write(repo.join(".codecite.toml"), "retrieval = \"hybrid\"\n").unwrap();
    let first = stdout(&codecite(&repo, home, &["index", "--if-stale"]));
    assert!(
        first.contains("embeddings: embedded 4, reused 0, embedding "),
        "{first}"
    );
    let fresh = codecite(&repo, home, &["index", "--if-stale"]);
    assert!(
        String::from_utf8_lossy(&fresh.stderr).contains("is up to date"),
        "{fresh:?}"
    );
    let second = stdout(&codecite(&repo, home, &["index"]));
    assert!(
        second.contains("embeddings: embedded 0, reused 4, "),
        "{second}"
    );
    // Back to `bm25`, nothing is embedded and the vectors stay.
    fs::write(repo.join(".codecite.toml"), "retrieval = \"bm25\"\n").unwrap();
    let off = stdout(&codecite(&repo, home, &["index"]));
    assert!(!off.contains("embedded"), "{off}");
}

/// A model that can't be loaded stops the run before the corpus file is
/// made: here the model cache is a file, so no request is ever made.
#[cfg(feature = "embeddings")]
#[test]
fn a_model_that_cannot_load_leaves_no_corpus_file() {
    let tmp = tempfile::tempdir().unwrap();
    let home = tmp.path();
    fs::create_dir_all(home.join("cache/codecite")).unwrap();
    fs::write(home.join("cache/codecite/models"), "not a directory").unwrap();
    let repo = tmp.path().join("app");
    repo_with(&repo, &[("src/lib.rs", "pub fn validate_token() {}\n")]);
    fs::write(repo.join(".codecite.toml"), "retrieval = \"hybrid\"\n").unwrap();

    let refused = stderr(&codecite(&repo, home, &["index"]));
    assert!(refused.contains("loading the embedding model"), "{refused}");
    assert!(!home.join("data/codecite/app.db").exists());
    assert!(!home.join("data/codecite/app.db.lock").exists());
}
