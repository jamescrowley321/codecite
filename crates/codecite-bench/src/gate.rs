//! `codecite-bench --compare BASELINE HEAD`: the `bench` job's gate. It
//! pairs two runs' outcomes by query id, lists the queries whose Recall@10
//! hit flipped, and fails only on a loss a paired sign test calls
//! significant, since one query moves a repository's Recall@10 by 0.02 to
//! 0.03 and a raw-delta gate would fail on any one of them.
//!
//! Two shapes are compared:
//!
//! - **Two report files** (`codecite-bench --json`, the retrieval
//!   benchmark): head against baseline over every query and per class.
//! - **Two results directories** (`evals/history/results`): per repository,
//!   codecite at head against codecite at baseline, and codecite against
//!   each floor engine (`grep`, `popular`) at head. A floor comparison fails
//!   only when the repository loses to that engine at head and didn't at
//!   baseline, so a standing loss is reported but never blocks.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::Path;

use anyhow::{Context as _, bail};
use serde::Deserialize;

use crate::DEPTH;

/// The one-sided significance level: a comparison regresses when it loses
/// more queries than it wins and the sign test puts the chance of losing at
/// least that many, if neither side were better, below this. With no wins,
/// five lost queries are the fewest that fail (p = 0.031).
pub const ALPHA: f64 = 0.05;

/// The engines the history benchmark sets codecite against.
const FLOORS: [&str; 2] = ["grep", "popular"];

/// What a report holds that the gate reads.
#[derive(Deserialize)]
struct Report {
    outcomes: Vec<Outcome>,
    /// The scores over every query, when the report has them; the verdict
    /// quotes its Recall@10, the number the report's own table prints.
    #[serde(default)]
    all: Option<All>,
}

/// What the verdict reads of a report's scores over every query.
#[derive(Deserialize)]
struct All {
    recall_at_10: f64,
}

/// A report as the gate reads it.
struct Run {
    outcomes: Vec<Outcome>,
    recall: Option<f64>,
}

/// One query's outcome in a report.
#[derive(Clone, Deserialize)]
struct Outcome {
    id: String,
    class: String,
    rank: Option<usize>,
}

impl Outcome {
    fn hit(&self) -> bool {
        self.rank.is_some_and(|r| r <= DEPTH as usize)
    }
}

/// A query whose Recall@10 hit differs between the two sides.
#[derive(Debug, PartialEq)]
pub struct Flip {
    pub id: String,
    /// Its rank on the side compared against, if any.
    pub before: Option<usize>,
    /// Its rank on the side under test, if any.
    pub after: Option<usize>,
}

/// One paired comparison: the side under test against the one it is held to.
#[derive(Debug)]
pub struct Comparison {
    /// What is compared, such as `identity-model: codecite vs grep`.
    pub name: String,
    /// Queries both sides ran.
    pub paired: usize,
    /// Queries only one side ran (added or removed), left out of the test.
    pub unpaired: usize,
    /// Hits only the side under test has.
    pub won: Vec<Flip>,
    /// Hits only the side compared against has.
    pub lost: Vec<Flip>,
    /// Whether this sets codecite against a floor engine rather than its
    /// own baseline. Such a comparison lists its flips only when it loses,
    /// since codecite wins most of them and the list would bury the rest.
    pub floor: bool,
    /// For a floor comparison, whether the baseline already lost to it, so
    /// a loss now is not new.
    pub lost_before: bool,
    /// The corpus label or repository compared, such as `identity-model`.
    pub subject: String,
    /// What the side under test is held to: `baseline`, or a floor engine
    /// (`grep`, `popular`).
    pub against: &'static str,
    /// The query class compared, or `None` for every query.
    pub class: Option<String>,
    /// Recall@10 of the side compared against and of the side under test,
    /// as their reports state it, when both do and the comparison covers
    /// every query.
    pub recall: Option<(f64, f64)>,
}

impl Comparison {
    /// The sign test's one-sided p-value for the losses.
    pub fn p(&self) -> f64 {
        sign_test(self.lost.len(), self.won.len())
    }

    /// Whether the side under test loses beyond significance.
    pub fn loses(&self) -> bool {
        self.lost.len() > self.won.len() && self.p() < ALPHA
    }

    /// Whether this comparison fails the gate: a significant loss that the
    /// baseline didn't already have.
    pub fn fails(&self) -> bool {
        self.loses() && !self.lost_before
    }
}

/// The exact one-sided sign test: the chance of at least `lost` losses in
/// `lost + won` flips if each were a fair coin. Ties (queries both sides hit
/// or both miss) carry no information and are left out. 1 with no flips.
pub fn sign_test(lost: usize, won: usize) -> f64 {
    if lost == 0 {
        return 1.0;
    }
    let n = lost + won;
    // ln(C(n, k) / 2^n), built up term by term in log space so neither a
    // factorial overflows nor 0.5^n underflows on a large run.
    let mut ln_term = -(n as f64) * std::f64::consts::LN_2; // C(n, 0) / 2^n
    let mut sum = 0.0;
    for k in 0..=n {
        if k >= lost {
            sum += ln_term.exp();
        }
        ln_term += ((n - k) as f64).ln() - ((k + 1) as f64).ln();
    }
    sum.min(1.0)
}

/// Pairs `before` and `after` by query id, keeping only queries `keep`
/// takes, and lists the hits that flipped.
fn compare(
    name: String,
    before: &[Outcome],
    after: &[Outcome],
    keep: impl Fn(&Outcome) -> bool,
) -> Comparison {
    let before: BTreeMap<&str, &Outcome> = before
        .iter()
        .filter(|o| keep(o))
        .map(|o| (o.id.as_str(), o))
        .collect();
    let after: BTreeMap<&str, &Outcome> = after
        .iter()
        .filter(|o| keep(o))
        .map(|o| (o.id.as_str(), o))
        .collect();
    let mut comparison = Comparison {
        name,
        paired: 0,
        unpaired: 0,
        won: Vec::new(),
        lost: Vec::new(),
        floor: false,
        lost_before: false,
        subject: String::new(),
        against: "baseline",
        class: None,
        recall: None,
    };
    let ids: BTreeSet<&str> = before.keys().chain(after.keys()).copied().collect();
    for id in ids {
        let (Some(b), Some(a)) = (before.get(id), after.get(id)) else {
            comparison.unpaired += 1;
            continue;
        };
        comparison.paired += 1;
        let flip = || Flip {
            id: id.to_owned(),
            before: b.rank,
            after: a.rank,
        };
        match (b.hit(), a.hit()) {
            (true, false) => comparison.lost.push(flip()),
            (false, true) => comparison.won.push(flip()),
            _ => {}
        }
    }
    comparison
}

/// The retrieval benchmark's comparisons: every query, then each class
/// both runs have. A class only one run has (added, removed or renamed) has
/// nothing to pair, so it gets a note; its queries still count in `all`.
fn compare_reports(label: &str, baseline: &[Outcome], head: &[Outcome]) -> Gate {
    let mut all = compare(format!("{label}: all"), baseline, head, |_| true);
    all.subject = label.to_owned();
    let mut gate = Gate {
        comparisons: vec![all],
        errors: Vec::new(),
        notes: Vec::new(),
    };
    let classes =
        |run: &[Outcome]| -> BTreeSet<String> { run.iter().map(|o| o.class.clone()).collect() };
    let (before, after) = (classes(baseline), classes(head));
    for class in before.union(&after) {
        if !(before.contains(class) && after.contains(class)) {
            let side = if before.contains(class) {
                "baseline"
            } else {
                "head"
            };
            gate.notes.push(format!(
                "{label}: {class}: only the {side} run has this class (one side only), \
                 so it is left out of the per-class comparisons."
            ));
            continue;
        }
        let mut c = compare(format!("{label}: {class}"), baseline, head, |o| {
            &o.class == class
        });
        c.subject = label.to_owned();
        c.class = Some(class.clone());
        gate.comparisons.push(c);
    }
    gate
}

/// The outcome of a whole gate run.
pub struct Gate {
    pub comparisons: Vec<Comparison>,
    /// Problems that fail the gate on their own, such as a repository the
    /// baseline has and the head run lost.
    pub errors: Vec<String>,
    /// Remarks that don't fail it, such as a repository with no baseline.
    pub notes: Vec<String>,
}

impl Gate {
    pub fn fails(&self) -> bool {
        !self.errors.is_empty() || self.comparisons.iter().any(Comparison::fails)
    }

    /// The gate as Markdown, for the job summary.
    pub fn markdown(&self, title: &str) -> String {
        let mut s = String::new();
        let verdict = if self.fails() { "FAIL" } else { "pass" };
        let _ = writeln!(s, "## Gate: {title} ({verdict})\n");
        let _ = writeln!(
            s,
            "Recall@10 hits paired by query; a comparison fails when it loses more queries \
             than it wins with a one-sided sign test p < {ALPHA}.\n"
        );
        s.push_str("| Comparison | Paired | Won | Lost | p | Verdict |\n");
        s.push_str("| --- | ---: | ---: | ---: | ---: | --- |\n");
        for c in &self.comparisons {
            let verdict = if c.fails() {
                "**regression**"
            } else if c.loses() {
                "loses, as at baseline"
            } else {
                "ok"
            };
            let _ = writeln!(
                s,
                "| {} | {} | {} | {} | {:.3} | {verdict} |",
                c.name,
                c.paired,
                c.won.len(),
                c.lost.len(),
                c.p()
            );
        }
        let rank = |r: Option<usize>| r.map_or("-".to_owned(), |r| r.to_string());
        let flipped: Vec<&Comparison> = self
            .comparisons
            .iter()
            .filter(|c| (!c.won.is_empty() || !c.lost.is_empty()) && (!c.floor || c.loses()))
            .collect();
        if !flipped.is_empty() {
            let _ = writeln!(
                s,
                "\nFlipped queries (rank before → after, - when outside the top {DEPTH}):\n"
            );
            for c in flipped {
                let _ = writeln!(s, "- **{}**", c.name);
                for (what, flips) in [("lost", &c.lost), ("won", &c.won)] {
                    for f in flips {
                        let _ = writeln!(
                            s,
                            "  - {what} `{}` ({} → {})",
                            f.id,
                            rank(f.before),
                            rank(f.after)
                        );
                    }
                }
            }
        }
        for c in self.comparisons.iter().filter(|c| c.unpaired > 0) {
            let _ = writeln!(
                s,
                "\n{}: {} queries ran on one side only and are left out.",
                c.name, c.unpaired
            );
        }
        for note in &self.notes {
            let _ = writeln!(s, "\n{note}");
        }
        for error in &self.errors {
            let _ = writeln!(s, "\n**Error:** {error}");
        }
        s
    }
}

/// Reads a report's outcomes and its Recall@10.
fn read(path: &Path) -> anyhow::Result<Run> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let report: Report =
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))?;
    let mut ids = BTreeSet::new();
    for o in &report.outcomes {
        if !ids.insert(o.id.as_str()) {
            bail!("{}: duplicate query id `{}`", path.display(), o.id);
        }
    }
    Ok(Run {
        outcomes: report.outcomes,
        recall: report.all.map(|a| a.recall_at_10),
    })
}

/// Fails every comparison where nothing paired though there was something
/// to pair: a gate over no queries would pass whatever the head did.
fn require_pairs(mut gate: Gate) -> Gate {
    for c in &gate.comparisons {
        if c.paired == 0 && c.unpaired > 0 {
            gate.errors.push(format!(
                "{}: no query pairs between the runs ({} on one side only); \
                 regenerate the baseline if the query set was replaced",
                c.name, c.unpaired
            ));
        }
    }
    gate
}

/// Compares `head` with `baseline`: two report files, or two history
/// results directories.
pub fn run(baseline: &Path, head: &Path) -> anyhow::Result<Gate> {
    match (baseline.is_dir(), head.is_dir()) {
        (false, false) => {
            let label = head
                .file_stem()
                .map_or("retrieval".into(), |s| s.to_string_lossy());
            let (baseline, head) = (read(baseline)?, read(head)?);
            let mut gate = compare_reports(&label, &baseline.outcomes, &head.outcomes);
            if let (Some(before), Some(after)) = (baseline.recall, head.recall) {
                gate.comparisons[0].recall = Some((before, after));
            }
            Ok(require_pairs(gate))
        }
        (true, true) => history(baseline, head).map(require_pairs),
        _ => bail!(
            "compare two report files or two results directories, not {} and {}",
            baseline.display(),
            head.display()
        ),
    }
}

/// The repositories with a codecite report in a history results directory.
fn repos(dir: &Path) -> anyhow::Result<BTreeSet<String>> {
    let mut repos = BTreeSet::new();
    for entry in std::fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let name = entry?.file_name().to_string_lossy().into_owned();
        // `.<repo>-codecite.json` is run.sh's partial write, never a report.
        if let Some(repo) = name.strip_suffix("-codecite.json")
            && !name.starts_with('.')
        {
            repos.insert(repo.to_owned());
        }
    }
    Ok(repos)
}

/// The history benchmark's comparisons, per repository.
fn history(baseline: &Path, head: &Path) -> anyhow::Result<Gate> {
    let mut gate = Gate {
        comparisons: Vec::new(),
        errors: Vec::new(),
        notes: Vec::new(),
    };
    let before = repos(baseline)?;
    let after = repos(head)?;
    for repo in after.difference(&before) {
        gate.notes
            .push(format!("{repo}: no baseline, so nothing to compare."));
    }
    for repo in &before {
        if !after.contains(repo) {
            gate.errors.push(format!(
                "{repo}: the baseline has it but this run produced no codecite report; \
                 if the repository was removed, remove its results too"
            ));
            continue;
        }
        let file = |dir: &Path, engine: &str| dir.join(format!("{repo}-{engine}.json"));
        let base = read(&file(baseline, "codecite"))?;
        let now = read(&file(head, "codecite"))?;
        let mut c = compare(
            format!("{repo}: codecite vs baseline"),
            &base.outcomes,
            &now.outcomes,
            |_| true,
        );
        c.subject = repo.clone();
        c.recall = base.recall.zip(now.recall);
        gate.comparisons.push(c);
        for floor in FLOORS {
            let floor_now = file(head, floor);
            if !floor_now.exists() {
                continue;
            }
            let floor_run = read(&floor_now)?;
            let mut c = compare(
                format!("{repo}: codecite vs {floor}"),
                &floor_run.outcomes,
                &now.outcomes,
                |_| true,
            );
            c.floor = true;
            c.subject = repo.clone();
            c.against = floor;
            c.recall = floor_run.recall.zip(now.recall);
            let floor_before = file(baseline, floor);
            if floor_before.exists() {
                c.lost_before = compare(
                    String::new(),
                    &read(&floor_before)?.outcomes,
                    &base.outcomes,
                    |_| true,
                )
                .loses();
            }
            gate.comparisons.push(c);
        }
    }
    Ok(gate)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn outcome(id: &str, class: &str, rank: Option<usize>) -> Outcome {
        Outcome {
            id: id.into(),
            class: class.into(),
            rank,
        }
    }

    /// `n` queries of one class, the first `hits` found at rank 1.
    fn run_of(n: usize, hits: usize) -> Vec<Outcome> {
        (0..n)
            .map(|i| outcome(&format!("q{i}"), "c", (i < hits).then_some(1)))
            .collect()
    }

    #[test]
    fn sign_test_matches_the_binomial_tail() {
        assert_eq!(sign_test(0, 0), 1.0);
        assert_eq!(sign_test(0, 5), 1.0);
        assert!((sign_test(1, 0) - 0.5).abs() < 1e-12);
        assert!((sign_test(5, 0) - 1.0 / 32.0).abs() < 1e-12);
        // P(X >= 6), X ~ Bin(7, 1/2) = 8/128.
        assert!((sign_test(6, 1) - 8.0 / 128.0).abs() < 1e-12);
        // Large n stays finite and in range.
        let p = sign_test(80, 40);
        assert!(p > 0.0 && p < 0.001, "{p}");
        // Past ~1074 flips 0.5^n underflows; the tail must not collapse to 0.
        let p = sign_test(1050, 1050);
        assert!(p > 0.4 && p < 0.6, "{p}");
    }

    #[test]
    fn one_lost_query_is_listed_but_does_not_fail() {
        let c = compare("r".into(), &run_of(40, 30), &run_of(40, 29), |_| true);
        assert_eq!(c.paired, 40);
        assert_eq!(
            c.lost,
            [Flip {
                id: "q29".into(),
                before: Some(1),
                after: None
            }]
        );
        assert!(c.won.is_empty());
        assert!(!c.fails());
    }

    #[test]
    fn a_significant_loss_fails() {
        let c = compare("r".into(), &run_of(40, 30), &run_of(40, 25), |_| true);
        assert_eq!(c.lost.len(), 5);
        assert!(c.p() < ALPHA);
        assert!(c.fails());
    }

    #[test]
    fn wins_offset_losses() {
        // Five lost, three won: p = P(X >= 5 | 8) = 0.36.
        let before = run_of(40, 30);
        let mut after = run_of(40, 25);
        for o in &mut after[30..33] {
            o.rank = Some(4);
        }
        let c = compare("r".into(), &before, &after, |_| true);
        assert_eq!((c.lost.len(), c.won.len()), (5, 3));
        assert!(!c.fails());
    }

    #[test]
    fn a_rank_move_inside_the_top_ten_is_no_flip() {
        let before = vec![outcome("a", "c", Some(1)), outcome("b", "c", Some(11))];
        let after = vec![outcome("a", "c", Some(10)), outcome("b", "c", None)];
        let c = compare("r".into(), &before, &after, |_| true);
        assert!(c.won.is_empty() && c.lost.is_empty());
    }

    #[test]
    fn added_and_removed_queries_are_left_out() {
        let before = vec![outcome("a", "c", Some(1)), outcome("gone", "c", Some(1))];
        let after = vec![outcome("a", "c", Some(1)), outcome("new", "c", None)];
        let c = compare("r".into(), &before, &after, |_| true);
        assert_eq!((c.paired, c.unpaired), (1, 2));
        assert!(c.lost.is_empty());
    }

    #[test]
    fn a_class_only_one_side_has_is_noted_not_failed() {
        let dir = tempfile::tempdir().unwrap();
        let write = |name: &str, outcomes: &[Outcome]| {
            let path = dir.path().join(name);
            let rows: Vec<serde_json::Value> = outcomes
                .iter()
                .map(|o| serde_json::json!({"id": o.id, "class": o.class, "rank": o.rank}))
                .collect();
            std::fs::write(&path, serde_json::json!({ "outcomes": rows }).to_string()).unwrap();
            path
        };
        let before = vec![outcome("a", "old", Some(1))];
        let after = vec![outcome("a", "old", Some(1)), outcome("b", "new", Some(1))];
        let gate = run(&write("b.json", &before), &write("h.json", &after)).unwrap();
        assert!(!gate.fails(), "{:?}", gate.errors);
        assert!(gate.comparisons.iter().all(|c| !c.name.ends_with(": new")));
        assert!(
            gate.notes
                .iter()
                .any(|n| n.contains("new") && n.contains("one side")),
            "{:?}",
            gate.notes
        );
    }

    #[test]
    fn a_loss_in_one_class_fails_though_the_whole_set_hides_it() {
        // Class `a` loses five; class `b` wins three: overall 5 vs 3 is no
        // regression, but `a` alone is.
        let mut before: Vec<Outcome> = (0..10)
            .map(|i| outcome(&format!("a{i}"), "a", Some(1)))
            .collect();
        before.extend((0..10).map(|i| outcome(&format!("b{i}"), "b", None)));
        let mut after = before.clone();
        for o in &mut after[..5] {
            o.rank = None;
        }
        for o in &mut after[10..13] {
            o.rank = Some(2);
        }
        let all = compare_reports("bench", &before, &after).comparisons;
        let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["bench: all", "bench: a", "bench: b"]);
        assert!(!all[0].fails());
        assert!(all[1].fails());
        assert!(!all[2].fails());
    }

    #[test]
    fn markdown_lists_flips_and_the_verdict() {
        let gate = Gate {
            comparisons: vec![compare(
                "r: all".into(),
                &run_of(40, 30),
                &run_of(40, 25),
                |_| true,
            )],
            errors: Vec::new(),
            notes: vec!["x: no baseline, so nothing to compare.".into()],
        };
        let md = gate.markdown("history");
        assert!(md.contains("## Gate: history (FAIL)"), "{md}");
        assert!(
            md.contains("| r: all | 40 | 0 | 5 | 0.031 | **regression** |"),
            "{md}"
        );
        assert!(md.contains("  - lost `q25` (1 → -)"), "{md}");
        assert!(md.contains("x: no baseline"), "{md}");
    }
}
