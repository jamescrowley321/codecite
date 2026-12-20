//! The `bench` job summary's verdict: one line on whether the gate passed,
//! then, per benchmark, what codecite won and lost against its baseline and
//! the floor engines, ahead of the tables.
//!
//! `codecite-bench --compare … --verdict FILE` writes a benchmark's verdict
//! beside its gate table; `codecite-bench --summary DIR` reads every verdict
//! and table a CI step left in `DIR` and prints the summary, verdict first.
//! A benchmark that left no verdict, because its run or its gate stopped
//! first, reads as a failed gate, never as a pass.

use std::fmt::Write as _;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::gate::{Comparison, Flip, Gate};

/// The benchmarks the gate covers, in the order the verdict lists them.
pub const BENCHMARKS: [(&str, &str); 2] = [
    ("retrieval", "Retrieval benchmark"),
    ("history", "History benchmark"),
];

/// How many flipped query ids a verdict names before it counts the rest.
const NAMED: usize = 5;

/// One benchmark's verdict, as `--verdict` writes it.
#[derive(Debug, Serialize, Deserialize)]
pub struct Verdict {
    /// `retrieval` or `history`.
    pub benchmark: String,
    /// Whether its gate passed.
    pub passed: bool,
    /// The headline bullet's text.
    pub bullet: String,
    /// One line per corpus or repository, and per error.
    pub details: Vec<String>,
}

/// The engine a comparison holds codecite to, as the verdict names it.
fn other(against: &str) -> &str {
    match against {
        "grep" => "git grep",
        "popular" => "the popular-files floor",
        "baseline" => "the baseline",
        other => other,
    }
}

/// Up to [`NAMED`] query ids, then how many more.
fn ids(flips: &[Flip]) -> String {
    let named: Vec<String> = flips
        .iter()
        .take(NAMED)
        .map(|f| format!("`{}`", f.id))
        .collect();
    let mut s = named.join(", ");
    if flips.len() > NAMED {
        let _ = write!(s, " and {} more", flips.len() - NAMED);
    }
    s
}

/// One comparison in words: which way it went, Recall@10 on both sides,
/// the queries that flipped, and whether a loss is significant.
fn phrase(c: &Comparison) -> String {
    let (up, down) = if c.floor {
        ("beats", "loses to")
    } else {
        ("up on", "down on")
    };
    let direction = match c.won.len().cmp(&c.lost.len()) {
        std::cmp::Ordering::Greater => up,
        std::cmp::Ordering::Less => down,
        std::cmp::Ordering::Equal => "level with",
    };
    let mut s = String::new();
    if let Some(class) = &c.class {
        let _ = write!(s, "class `{class}` ");
    }
    let _ = write!(s, "{direction} {}", other(c.against));
    if let Some((before, after)) = c.recall {
        let _ = write!(s, " (Recall@10 {after:.2} against {before:.2})");
    }
    // As in the gate's table: a floor's flips only when codecite loses to it.
    if !c.floor || c.loses() {
        if c.won.is_empty() && c.lost.is_empty() {
            s.push_str(", no query flipped");
        } else {
            let mut parts = Vec::new();
            if !c.lost.is_empty() {
                parts.push(format!("lost {}", ids(&c.lost)));
            }
            if !c.won.is_empty() {
                parts.push(format!("won {}", ids(&c.won)));
            }
            let _ = write!(s, ": {}", parts.join("; "));
        }
    }
    if c.lost.len() > c.won.len() {
        if c.fails() {
            let _ = write!(s, " (p = {:.3}, a regression)", c.p());
        } else if c.loses() {
            s.push_str(" (as at baseline)");
        } else {
            let _ = write!(s, " (p = {:.3}, not significant)", c.p());
        }
    }
    s
}

impl Gate {
    /// This gate's verdict for `benchmark`, one of [`BENCHMARKS`].
    pub fn verdict(&self, benchmark: &str) -> Verdict {
        let title = BENCHMARKS
            .iter()
            .find(|(key, _)| *key == benchmark)
            .map_or(benchmark, |(_, title)| title);
        let passed = !self.fails();
        let mut details = Vec::new();
        let mut subjects: Vec<&str> = Vec::new();
        for c in &self.comparisons {
            if !subjects.contains(&c.subject.as_str()) {
                subjects.push(&c.subject);
            }
        }
        for subject in subjects {
            // Every query, against each engine; a class only when it loses.
            let phrases: Vec<String> = self
                .comparisons
                .iter()
                .filter(|c| c.subject == subject)
                .filter(|c| c.class.is_none() || c.lost.len() > c.won.len())
                .map(phrase)
                .collect();
            details.push(format!("`{subject}`: {}.", phrases.join("; ")));
        }
        for error in &self.errors {
            details.push(format!("Error: {error}"));
        }
        Verdict {
            benchmark: benchmark.to_owned(),
            passed,
            bullet: format!("**{title}: {}.**", if passed { "passed" } else { "failed" }),
            details,
        }
    }
}

/// The job summary from what the CI steps left in `dir`: `## Verdict`, a
/// line on the whole job, a bullet per benchmark, then every `*.md` part
/// in name order. `dir` may be missing: then nothing ran, and the gate
/// failed. Each `*.failed` file names a step outside the gates that
/// failed; with `job_ok` false and nothing else to blame, the line still
/// says the job failed. The line reads as a pass only when every gate
/// passed and nothing else failed.
pub fn summary(dir: &Path, job_ok: bool) -> String {
    let mut verdicts: Vec<Verdict> = Vec::new();
    let mut parts: Vec<std::path::PathBuf> = Vec::new();
    let mut steps: Vec<(String, String)> = Vec::new();
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.ends_with(".verdict.json") {
                // An unreadable verdict is no verdict: it reads as no result.
                if let Some(v) = std::fs::read_to_string(&path)
                    .ok()
                    .and_then(|text| serde_json::from_str::<Verdict>(&text).ok())
                {
                    verdicts.push(v);
                }
            } else if name.ends_with(".md") {
                parts.push(path);
            } else if name.ends_with(".failed") {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                let text = text.lines().next().unwrap_or("").trim();
                let text = if text.is_empty() {
                    format!("the {} step failed", name.trim_end_matches(".failed"))
                } else {
                    text.trim_end_matches('.').to_owned()
                };
                steps.push((name, text));
            }
        }
    }
    parts.sort();
    steps.sort();

    let mut bullets = Vec::new();
    let mut failures = Vec::new();
    for (key, title) in BENCHMARKS {
        match verdicts.iter().find(|v| v.benchmark == key) {
            Some(v) => {
                if !v.passed {
                    failures.push(format!("the {} failed", title.to_lowercase()));
                }
                let mut b = format!("- {}\n", v.bullet);
                for d in &v.details {
                    let _ = writeln!(b, "  - {d}");
                }
                bullets.push(b);
            }
            None => {
                failures.push(format!("the {} has no result", title.to_lowercase()));
                bullets.push(format!(
                    "- **{title}: no result.** Its run or its gate stopped before a verdict, \
                     so it counts as failed; see the log.\n"
                ));
            }
        }
    }
    let from_gates = failures.len();
    let regressed = verdicts.iter().any(|v| !v.passed);
    let no_result = BENCHMARKS
        .iter()
        .any(|(key, _)| !verdicts.iter().any(|v| v.benchmark == *key));
    let named = !steps.is_empty();
    failures.extend(steps.into_iter().map(|(_, text)| text));
    // A red job that no named step and no regression explains: a step CI
    // doesn't name failed (installing uv, say), and a benchmark with no
    // result is its effect, not its cause.
    if !job_ok && !named && (!regressed || no_result) {
        failures.push("a step outside the gates failed; see the log".to_owned());
    }
    let mut s = String::from("## Verdict\n\n");
    if failures.is_empty() {
        s.push_str("**The bench gate passed.**\n\n");
    } else {
        // Only the gates failed: the gate line. Anything else: the job's.
        let what = if failures.len() == from_gates {
            "gate"
        } else {
            "job"
        };
        let _ = writeln!(s, "**The bench {what} failed:** {}.\n", failures.join("; "));
    }
    for b in bullets {
        s.push_str(&b);
    }
    for part in parts {
        if let Ok(text) = std::fs::read_to_string(&part) {
            s.push('\n');
            s.push_str(&text);
            if !text.ends_with('\n') {
                s.push('\n');
            }
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn flips(n: usize, prefix: &str) -> Vec<Flip> {
        (0..n)
            .map(|i| Flip {
                id: format!("{prefix}{i}"),
                before: Some(1),
                after: None,
            })
            .collect()
    }

    fn comparison(subject: &str, against: &'static str, won: usize, lost: usize) -> Comparison {
        Comparison {
            name: format!("{subject}: codecite vs {against}"),
            paired: 40,
            unpaired: 0,
            won: flips(won, "w"),
            lost: flips(lost, "l"),
            floor: against != "baseline",
            lost_before: false,
            subject: subject.into(),
            against,
            class: None,
            recall: Some((0.50, 0.50)),
        }
    }

    fn gate(comparisons: Vec<Comparison>) -> Gate {
        Gate {
            comparisons,
            errors: Vec::new(),
            notes: Vec::new(),
        }
    }

    #[test]
    fn a_win_names_the_queries_it_won() {
        let mut c = comparison("identity-bench", "baseline", 2, 0);
        c.recall = Some((0.48, 0.50));
        let v = gate(vec![c]).verdict("retrieval");
        assert!(v.passed);
        assert_eq!(v.bullet, "**Retrieval benchmark: passed.**");
        assert_eq!(
            v.details,
            ["`identity-bench`: up on the baseline (Recall@10 0.50 against 0.48): won `w0`, `w1`."]
        );
    }

    #[test]
    fn a_significant_loss_fails_and_names_its_queries() {
        let mut c = comparison("identity-bench", "baseline", 0, 7);
        c.recall = Some((0.50, 0.44));
        let v = gate(vec![c]).verdict("retrieval");
        assert!(!v.passed);
        assert_eq!(v.bullet, "**Retrieval benchmark: failed.**");
        assert_eq!(
            v.details,
            [
                "`identity-bench`: down on the baseline (Recall@10 0.44 against 0.50): \
                 lost `l0`, `l1`, `l2`, `l3`, `l4` and 2 more (p = 0.008, a regression)."
            ]
        );
    }

    #[test]
    fn a_loss_short_of_significance_passes_and_says_so() {
        let v = gate(vec![comparison("r", "baseline", 1, 2)]).verdict("history");
        assert!(v.passed);
        assert_eq!(
            v.details,
            [
                "`r`: down on the baseline (Recall@10 0.50 against 0.50): lost `l0`, `l1`; \
                 won `w0` (p = 0.500, not significant)."
            ]
        );
    }

    #[test]
    fn a_tie_reads_as_level() {
        let v = gate(vec![comparison("r", "baseline", 0, 0)]).verdict("history");
        assert!(v.passed);
        assert_eq!(
            v.details,
            ["`r`: level with the baseline (Recall@10 0.50 against 0.50), no query flipped."]
        );
        let v = gate(vec![comparison("r", "baseline", 1, 1)]).verdict("history");
        assert_eq!(
            v.details,
            ["`r`: level with the baseline (Recall@10 0.50 against 0.50): lost `l0`; won `w0`."]
        );
    }

    #[test]
    fn history_sets_each_repository_against_its_baseline_and_both_floors() {
        let mut grep = comparison("r", "grep", 9, 1);
        grep.recall = Some((0.30, 0.50));
        let mut popular = comparison("r", "popular", 0, 6);
        popular.recall = Some((0.60, 0.50));
        popular.lost_before = true;
        let v = gate(vec![comparison("r", "baseline", 0, 0), grep, popular]).verdict("history");
        assert!(v.passed, "a standing loss to a floor never fails");
        assert_eq!(
            v.details,
            [
                "`r`: level with the baseline (Recall@10 0.50 against 0.50), no query flipped; \
                 beats git grep (Recall@10 0.50 against 0.30); \
                 loses to the popular-files floor (Recall@10 0.50 against 0.60): \
                 lost `l0`, `l1`, `l2`, `l3`, `l4` and 1 more (as at baseline)."
            ]
        );
    }

    #[test]
    fn a_new_loss_to_a_floor_fails() {
        let v = gate(vec![
            comparison("r", "baseline", 0, 0),
            comparison("r", "grep", 0, 6),
        ])
        .verdict("history");
        assert!(!v.passed);
        assert!(
            v.details[0].ends_with(
                "lost `l0`, `l1`, `l2`, `l3`, `l4` and 1 more (p = 0.016, a regression)."
            ),
            "{:?}",
            v.details
        );
    }

    #[test]
    fn a_class_is_named_only_when_it_loses() {
        let mut lost = comparison("bench", "baseline", 0, 5);
        lost.class = Some("spec".into());
        lost.recall = None;
        let mut fine = comparison("bench", "baseline", 1, 0);
        fine.class = Some("code".into());
        let v = gate(vec![comparison("bench", "baseline", 1, 5), lost, fine]).verdict("retrieval");
        assert!(!v.passed);
        let line = &v.details[0];
        assert!(
            line.contains("; class `spec` down on the baseline: lost"),
            "{line}"
        );
        assert!(!line.contains("`code`"), "{line}");
    }

    #[test]
    fn an_error_fails_and_is_listed() {
        let mut g = gate(Vec::new());
        g.errors.push("old: no report".into());
        let v = g.verdict("history");
        assert!(!v.passed);
        assert_eq!(v.details, ["Error: old: no report"]);
    }

    fn write(dir: &Path, name: &str, text: &str) {
        std::fs::write(dir.join(name), text).unwrap();
    }

    fn passing(benchmark: &str) -> String {
        serde_json::to_string(&gate(vec![comparison("r", "baseline", 0, 0)]).verdict(benchmark))
            .unwrap()
    }

    #[test]
    fn the_summary_leads_with_the_verdict_then_the_tables_in_order() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "retrieval.verdict.json", &passing("retrieval"));
        write(dir.path(), "history.verdict.json", &passing("history"));
        write(dir.path(), "2-history.md", "# History table\n");
        write(dir.path(), "1-retrieval.md", "## Retrieval table");
        let s = summary(dir.path(), true);
        assert!(
            s.starts_with("## Verdict\n\n**The bench gate passed.**\n\n- **Retrieval benchmark: passed.**\n  - `r`: level with"),
            "{s}"
        );
        let (verdict, retrieval, history) = (
            s.find("History benchmark: passed").unwrap(),
            s.find("## Retrieval table\n").unwrap(),
            s.find("# History table").unwrap(),
        );
        assert!(verdict < retrieval && retrieval < history, "{s}");
    }

    #[test]
    fn a_missing_or_unreadable_verdict_never_reads_as_a_pass() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "retrieval.verdict.json", &passing("retrieval"));
        write(dir.path(), "history.verdict.json", "{ not json");
        let s = summary(dir.path(), true);
        assert!(!s.contains("gate passed"), "{s}");
        assert!(
            s.contains("**The bench gate failed:** the history benchmark has no result."),
            "{s}"
        );
        assert!(s.contains("- **History benchmark: no result.**"), "{s}");

        // Nothing ran at all.
        let s = summary(&dir.path().join("missing"), true);
        assert!(
            s.contains(
                "**The bench gate failed:** the retrieval benchmark has no result; \
                 the history benchmark has no result."
            ),
            "{s}"
        );
    }

    #[test]
    fn a_failed_benchmark_fails_the_headline() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "retrieval.verdict.json", &passing("retrieval"));
        let failed = gate(vec![comparison("r", "baseline", 0, 6)]).verdict("history");
        write(
            dir.path(),
            "history.verdict.json",
            &serde_json::to_string(&failed).unwrap(),
        );
        let s = summary(dir.path(), true);
        assert!(
            s.contains("**The bench gate failed:** the history benchmark failed."),
            "{s}"
        );
        assert!(s.contains("- **History benchmark: failed.**"), "{s}");
    }

    #[test]
    fn a_failed_step_outside_the_gates_fails_the_headline() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "retrieval.verdict.json", &passing("retrieval"));
        write(dir.path(), "history.verdict.json", &passing("history"));
        write(
            dir.path(),
            "describe.failed",
            "the describe benchmark step failed\n",
        );
        let s = summary(dir.path(), true);
        assert!(!s.contains("passed.**\n\n-"), "{s}");
        assert!(
            s.starts_with(
                "## Verdict\n\n**The bench job failed:** the describe benchmark step failed.\n\n"
            ),
            "{s}"
        );
        // The gates' own bullets still say what they found.
        assert!(s.contains("- **History benchmark: passed.**"), "{s}");
    }

    #[test]
    fn a_failed_job_with_no_named_step_never_reads_as_a_pass() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "retrieval.verdict.json", &passing("retrieval"));
        write(dir.path(), "history.verdict.json", &passing("history"));
        let s = summary(dir.path(), false);
        assert!(
            s.starts_with(
                "## Verdict\n\n**The bench job failed:** a step outside the gates failed; see the log.\n\n"
            ),
            "{s}"
        );
        assert!(!s.contains("gate passed"), "{s}");
    }

    #[test]
    fn a_failed_step_is_named_beside_a_failed_gate() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "retrieval.verdict.json", &passing("retrieval"));
        write(dir.path(), "spec.failed", "the spec questions step failed");
        let s = summary(dir.path(), false);
        assert!(
            s.contains(
                "**The bench job failed:** the history benchmark has no result; \
                 the spec questions step failed."
            ),
            "{s}"
        );
    }

    #[test]
    fn a_failed_job_with_a_missing_verdict_names_the_job_not_the_gate() {
        // Install uv failed, say: no marker, the history steps skipped.
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "retrieval.verdict.json", &passing("retrieval"));
        let s = summary(dir.path(), false);
        assert!(
            s.contains(
                "**The bench job failed:** the history benchmark has no result; \
                 a step outside the gates failed; see the log."
            ),
            "{s}"
        );
    }

    #[test]
    fn a_regression_alone_explains_a_failed_job() {
        let dir = tempfile::tempdir().unwrap();
        write(dir.path(), "retrieval.verdict.json", &passing("retrieval"));
        let failed = gate(vec![comparison("r", "baseline", 0, 6)]).verdict("history");
        write(
            dir.path(),
            "history.verdict.json",
            &serde_json::to_string(&failed).unwrap(),
        );
        let s = summary(dir.path(), false);
        assert!(
            s.contains("**The bench gate failed:** the history benchmark failed.\n"),
            "{s}"
        );
    }
}
