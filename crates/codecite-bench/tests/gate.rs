//! `codecite-bench --compare`: the `bench` job's gate, run as CI runs it,
//! on retrieval reports and on history results directories.

use std::fs;
use std::path::Path;
use std::process::Output;

/// A `--json` report of `n` queries whose first `hits` were found at rank 1,
/// the rest not at all.
fn report(n: usize, hits: usize) -> String {
    let outcomes: Vec<serde_json::Value> = (0..n)
        .map(|i| {
            serde_json::json!({
                "id": format!("q{i}"),
                "class": if i % 2 == 0 { "code-symbol" } else { "spec-keyword" },
                "text": "t",
                "rank": (i < hits).then_some(1),
                "top": null,
            })
        })
        .collect();
    serde_json::json!({ "engine": "codecite", "outcomes": outcomes }).to_string()
}

fn compare(baseline: &Path, head: &Path) -> Output {
    std::process::Command::new(env!("CARGO_BIN_EXE_codecite-bench"))
        .arg("--compare")
        .args([baseline, head])
        .output()
        .unwrap()
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_retrieval_drop_beyond_significance_fails_and_one_query_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let write = |name: &str, n, hits| {
        let path = dir.path().join(name);
        fs::write(&path, report(n, hits)).unwrap();
        path
    };
    let baseline = write("baseline.json", 100, 60);

    let one = compare(&baseline, &write("one.json", 100, 59));
    assert!(one.status.success(), "{}", stdout(&one));
    assert!(
        stdout(&one).contains("lost `q59` (1 → -)"),
        "{}",
        stdout(&one)
    );

    let many = compare(&baseline, &write("many.json", 100, 50));
    assert_eq!(many.status.code(), Some(1), "{}", stdout(&many));
    assert!(stdout(&many).contains("(FAIL)"), "{}", stdout(&many));
    assert!(
        stdout(&many).contains("**regression**"),
        "{}",
        stdout(&many)
    );

    // A PR that means to move the number commits the new baseline with it.
    let updated = write("updated.json", 100, 50);
    let same = compare(&updated, &write("head.json", 100, 50));
    assert!(same.status.success(), "{}", stdout(&same));
}

#[test]
fn history_fails_on_a_repository_that_newly_loses_to_grep() {
    let root = tempfile::tempdir().unwrap();
    let dir = |name: &str, codecite: usize, grep: usize| {
        let d = root.path().join(name);
        fs::create_dir(&d).unwrap();
        fs::write(d.join("r-codecite.json"), report(40, codecite)).unwrap();
        fs::write(d.join("r-grep.json"), report(40, grep)).unwrap();
        // Not a report: other kinds and run.sh's partial writes are ignored.
        fs::write(d.join("r-cost.json"), "{}").unwrap();
        fs::write(d.join(".r-codecite.json"), "partial").unwrap();
        d
    };
    // Baseline: codecite 30, grep 20 (a win). Head: codecite 24, against
    // grep's 20 still a win, but six lost against the baseline.
    let baseline = dir("baseline", 30, 20);
    let dropped = compare(&baseline, &dir("dropped", 24, 20));
    assert_eq!(dropped.status.code(), Some(1), "{}", stdout(&dropped));
    assert!(
        stdout(&dropped).contains("| r: codecite vs baseline | 40 | 0 | 6 |"),
        "{}",
        stdout(&dropped)
    );

    // Codecite at 14 against grep's 20 loses to grep; the baseline didn't.
    let lost = compare(&dir("tie", 30, 30), &dir("lost", 14, 20));
    assert_eq!(lost.status.code(), Some(1), "{}", stdout(&lost));
    assert!(
        stdout(&lost).contains("| r: codecite vs grep | 40 | 0 | 6 |"),
        "{}",
        stdout(&lost)
    );

    // A loss to grep the baseline already had is reported, not failed.
    let standing = compare(&dir("was-losing", 14, 20), &dir("still", 14, 20));
    assert!(standing.status.success(), "{}", stdout(&standing));
    assert!(stdout(&standing).contains("loses, as at baseline"));

    // The same results pass, and a floor codecite beats lists no flips.
    let same = compare(&baseline, &dir("same", 30, 20));
    assert!(same.status.success(), "{}", stdout(&same));
    assert!(!stdout(&same).contains("won `"), "{}", stdout(&same));
    // A floor it loses to lists them.
    assert!(stdout(&lost).contains("- **r: codecite vs grep**"));
}

#[test]
fn a_repository_missing_from_the_run_fails_and_a_new_one_is_noted() {
    let root = tempfile::tempdir().unwrap();
    let baseline = root.path().join("baseline");
    let head = root.path().join("head");
    fs::create_dir_all(&baseline).unwrap();
    fs::create_dir_all(&head).unwrap();
    fs::write(baseline.join("old-codecite.json"), report(10, 5)).unwrap();
    fs::write(head.join("new-codecite.json"), report(10, 5)).unwrap();
    let out = compare(&baseline, &head);
    assert_eq!(out.status.code(), Some(1), "{}", stdout(&out));
    assert!(stdout(&out).contains("old: the baseline has it"));
    assert!(stdout(&out).contains("new: no baseline"));
}

#[test]
fn a_file_and_a_directory_are_refused() {
    let root = tempfile::tempdir().unwrap();
    let file = root.path().join("r.json");
    fs::write(&file, report(1, 1)).unwrap();
    let out = compare(&file, root.path());
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not"));
}
