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

    // Codecite unchanged, only grep improved: no flips against the baseline,
    // so the floor comparison alone must fail the run.
    let floor_only = compare(&dir("b", 14, 14), &dir("h", 14, 20));
    assert_eq!(floor_only.status.code(), Some(1), "{}", stdout(&floor_only));
    assert!(
        stdout(&floor_only).contains("| r: codecite vs baseline | 40 | 0 | 0 | 1.000 | ok |"),
        "{}",
        stdout(&floor_only)
    );
    assert!(
        stdout(&floor_only)
            .contains("| r: codecite vs grep | 40 | 0 | 6 | 0.016 | **regression** |"),
        "{}",
        stdout(&floor_only)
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
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("compare two report files or two results directories"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn compare_twice_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("a.json");
    fs::write(&a, report(4, 2)).unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_codecite-bench"))
        .arg("--compare")
        .args([&a, &a])
        .arg("--compare")
        .args([&a, &a])
        .output()
        .unwrap();
    assert!(!out.status.success(), "{}", stdout(&out));
}

#[test]
fn a_duplicate_query_id_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let ok = dir.path().join("ok.json");
    fs::write(&ok, report(4, 2)).unwrap();
    let dup = dir.path().join("dup.json");
    let outcome =
        serde_json::json!({"id": "q0", "class": "c", "text": "t", "rank": 1, "top": null});
    fs::write(
        &dup,
        serde_json::json!({"engine": "codecite", "outcomes": [outcome, outcome]}).to_string(),
    )
    .unwrap();
    let out = compare(&ok, &dup);
    assert!(!out.status.success(), "{}", stdout(&out));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("duplicate query id `q0`"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn nothing_paired_fails() {
    let dir = tempfile::tempdir().unwrap();
    let base = dir.path().join("base.json");
    fs::write(&base, report(4, 2)).unwrap();
    let head = dir.path().join("head.json");
    let outcome = serde_json::json!({"id": "other", "class": "code-symbol", "text": "t", "rank": 1, "top": null});
    fs::write(
        &head,
        serde_json::json!({"engine": "codecite", "outcomes": [outcome]}).to_string(),
    )
    .unwrap();
    let out = compare(&base, &head);
    assert_eq!(out.status.code(), Some(1), "{}", stdout(&out));
    assert!(stdout(&out).contains("no query pairs"), "{}", stdout(&out));
}

#[test]
fn comparators_that_beat_codecite_leave_the_verdict_alone() {
    let root = tempfile::tempdir().unwrap();
    let dir = |name: &str, comparators: bool| {
        let d = root.path().join(name);
        fs::create_dir(&d).unwrap();
        fs::write(d.join("r-codecite.json"), report(40, 30)).unwrap();
        fs::write(d.join("r-grep.json"), report(40, 20)).unwrap();
        if comparators {
            // Plain BM25 and the committed tools are reported, never gated:
            // each finds every answer, and none may fail the run.
            for engine in ["bm25files", "zoekt", "semble", "codanna", "probe", "ck"] {
                fs::write(d.join(format!("r-{engine}.json")), report(40, 40)).unwrap();
            }
        }
        d
    };
    let without = compare(&dir("baseline", false), &dir("plain", false));
    let with = compare(&dir("base2", false), &dir("beaten", true));
    assert!(with.status.success(), "{}", stdout(&with));
    assert_eq!(stdout(&with), stdout(&without).replace("plain", "beaten"));
}

#[test]
fn the_summary_leads_with_each_gate_s_verdict() {
    let dir = tempfile::tempdir().unwrap();
    let summary = dir.path().join("summary");
    fs::create_dir(&summary).unwrap();
    // A report as `--json` writes it, with its Recall@10 over every query.
    let with_all = |n: usize, hits: usize| {
        let mut r: serde_json::Value = serde_json::from_str(&report(n, hits)).unwrap();
        r["all"] = serde_json::json!({"recall_at_10": hits as f64 / n as f64});
        r.to_string()
    };
    let baseline = dir.path().join("baseline.json");
    let head = dir.path().join("head.json");
    fs::write(&baseline, with_all(100, 60)).unwrap();
    fs::write(&head, with_all(100, 50)).unwrap();
    let gate = std::process::Command::new(env!("CARGO_BIN_EXE_codecite-bench"))
        .arg("--compare")
        .args([&baseline, &head])
        .arg("--verdict")
        .arg(summary.join("retrieval.verdict.json"))
        .output()
        .unwrap();
    assert_eq!(gate.status.code(), Some(1), "{}", stdout(&gate));
    // The gate's table is unchanged.
    assert!(stdout(&gate).starts_with("## Gate: retrieval benchmark (FAIL)"));
    fs::write(summary.join("5-gate-retrieval.md"), stdout(&gate)).unwrap();

    let out = std::process::Command::new(env!("CARGO_BIN_EXE_codecite-bench"))
        .arg("--summary")
        .arg(&summary)
        .output()
        .unwrap();
    assert!(out.status.success());
    let s = stdout(&out);
    assert!(
        s.starts_with(
            "## Verdict\n\n**The bench gate failed:** the retrieval benchmark failed; \
             the history benchmark has no result.\n\n- **Retrieval benchmark: failed.**\n  \
             - `head`: down on the baseline (Recall@10 0.50 against 0.60): lost `q50`"
        ),
        "{s}"
    );
    assert!(s.contains("- **History benchmark: no result.**"), "{s}");
    assert!(s.contains("## Gate: retrieval benchmark (FAIL)"), "{s}");
}

#[test]
fn a_failed_job_never_sums_up_as_a_pass() {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&Path], verdict: &str| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_codecite-bench"))
            .arg("--compare")
            .args(args)
            .arg("--verdict")
            .arg(dir.path().join(verdict))
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", stdout(&out));
    };
    // Both gates pass: the same report, and the same history results.
    let report_file = dir.path().join("r.json");
    fs::write(&report_file, report(10, 5)).unwrap();
    run(&[&report_file, &report_file], "retrieval.verdict.json");
    let results = dir.path().join("results");
    fs::create_dir(&results).unwrap();
    fs::write(results.join("r-codecite.json"), report(10, 5)).unwrap();
    run(&[&results, &results], "history.verdict.json");

    let summary = |status: &str| {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_codecite-bench"))
            .arg("--summary")
            .arg(dir.path())
            .args(["--job-status", status])
            .output()
            .unwrap();
        stdout(&out)
    };
    assert!(summary("success").contains("**The bench gate passed.**"));
    // Another step failed (describe, say): the gates passed, the job didn't.
    let failed = summary("failure");
    assert!(
        failed.contains("**The bench job failed:** a step outside the gates failed; see the log."),
        "{failed}"
    );
    assert!(!failed.contains("gate passed"), "{failed}");
}
