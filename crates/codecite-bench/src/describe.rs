//! `codecite-bench --describe`: the describe benchmark's three arms.
//!
//! For each repository of `evals/describe`, its history manifest (pinned
//! commit, frozen) is staged three times, with `retrieval` set to `bm25`,
//! `hybrid` and `dense`. The `bm25` and `hybrid` manifests are indexed into
//! two data directories of its own, timed and measured. Its queries are
//! then scored by three arms of `codecite search`, each on a corpus whose
//! manifest names the arm, so search ranks it that way:
//!
//! - **bm25**: the corpus indexed without embeddings, as on `main`;
//! - **hybrid**: the corpus indexed with `retrieval = "hybrid"`, where
//!   search fuses the dense ranking with BM25's;
//! - **dense**: the same corpus indexed again with `retrieval = "dense"`,
//!   which reuses every vector, where search ranks by the dense ranking
//!   alone.
//!
//! A `codecite` built without the feature refuses the embedded index, so
//! dense and hybrid are skipped, and said to be. With `--embedded` the
//! embedded corpus lives on in a directory of its own, so a later run
//! re-indexes it and reuses its vectors; with `--cached-only` as well, a
//! repository whose embedded corpus isn't there skips dense and hybrid
//! rather than embed from scratch (CI on a cold cache). Each repository's report
//! goes to `<results>/<repo>.json`, every query's outcome in it, and
//! `scorecard.md` is rebuilt from every report there, with the ship rule.
//!
//! Beside the arms, comparators are reported and never decide anything:
//! plain BM25 over whole files ([`crate::bm25`]) of the repository's history
//! clone, run every time, and the tools run by hand whose reports are
//! committed in `<describe>/comparators` (`evals/comparators`), each
//! labelled with its version and date, and flagged when its repository's
//! queries changed since.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Instant;

use anyhow::{Context as _, bail};
use serde::{Deserialize, Serialize};

use crate::bm25::FileIndex;
use crate::grep::check_commit;
use crate::{DEPTH, Outcome, Query, Scores, ranked, read_queries, score};

/// What `codecite search` says when it falls back to BM25 because the
/// embedding model can't be loaded (`query_model` in
/// `crates/codecite/src/main.rs`): an embedded arm that says it would be
/// scoring BM25 under another name.
const FELL_BACK: &str = "searching by BM25 alone";

/// What `codecite index` says when it was built without the `embeddings`
/// feature and a manifest's `retrieval` embeds (`no_embeddings` in
/// `crates/codecite/src/main.rs`).
const NO_FEATURE: &str = "built without the `embeddings` feature";

/// The most queries one repository's hybrid Recall@10 may lose against
/// BM25's and still ship: 0.05 of its 40 queries.
const MAX_DROP: usize = 2;

/// The arms, in the order the scorecard shows them.
const ARMS: [&str; 3] = ["bm25", "dense", "hybrid"];

/// Where `--describe` reads and writes, and the `codecite` it runs.
pub(crate) struct Options<'a> {
    pub codecite: &'a Path,
    /// `evals/describe`: one `<repo>/queries.toml` per repository.
    pub describe: &'a Path,
    /// `evals/history`: one `<repo>/manifest.toml` per repository.
    pub manifests: &'a Path,
    pub results: &'a Path,
    /// Only these repositories; all when empty.
    pub repos: &'a [String],
    /// Where each repository's embedded corpus is kept, `<dir>/<repo>`; a
    /// scratch directory when `None`.
    pub embedded: Option<&'a Path>,
    /// Skip dense and hybrid for a repository with no embedded corpus in
    /// `embedded`.
    pub cached_only: bool,
    /// Where each repository's git clone is kept, `<dir>/<repo>`, as
    /// `evals/history/run.sh` keeps them; cloned when missing.
    pub clones: &'a Path,
    /// The committed comparator reports, `<repo>-<tool>.json`.
    pub comparators: &'a Path,
}

/// One repository's report: `<results>/<repo>.json`.
#[derive(Serialize, Deserialize)]
struct Report {
    repo: String,
    corpus: String,
    /// The `codecite` that indexed and searched it.
    build: Build,
    /// The index runs, without embeddings (`bm25`) and with.
    index: IndexRuns,
    /// Why dense and hybrid were not scored, if they weren't.
    skipped: Option<String>,
    /// Each arm's scores and every query's outcome; an arm skipped is
    /// missing.
    arms: BTreeMap<String, Arm>,
    /// The comparators run with the arms (`bm25files`), never gated.
    #[serde(default)]
    comparators: BTreeMap<String, Arm>,
    /// Why the comparators were not scored, if they weren't.
    #[serde(default)]
    comparators_skipped: Option<String>,
}

/// A comparator's report committed by `evals/comparators`, run by hand.
#[derive(Deserialize)]
struct Committed {
    engine: String,
    repo: String,
    /// The tool's version line.
    version: String,
    /// The day it ran, `YYYY-MM-DD`.
    date: String,
    /// The sha256 of the queries file it ran.
    queries_sha256: String,
    outcomes: Vec<Outcome>,
    /// Whether the repository's queries file changed since it ran.
    #[serde(skip)]
    stale: bool,
}

/// The comparator a plain BM25 over files is reported as.
const BM25_FILES: &str = "bm25files";

/// A `codecite` build: reports from different ones are not pooled into a
/// ship-rule verdict.
#[derive(Serialize, Deserialize, Clone, PartialEq, Eq)]
struct Build {
    /// What `codecite --version` prints.
    version: String,
    /// The embedding model it carries, from its version line; none without
    /// the `embeddings` feature.
    model: Option<String>,
    /// The binary's sha256: two builds of one version differ here.
    sha256: String,
}

impl Build {
    fn of(codecite: &Path) -> anyhow::Result<Build> {
        let output = Command::new(codecite)
            .arg("--version")
            .output()
            .with_context(|| format!("running {} --version", codecite.display()))?;
        if !output.status.success() {
            bail!("{} --version failed", codecite.display());
        }
        let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
        let bytes =
            fs::read(codecite).with_context(|| format!("reading {}", codecite.display()))?;
        use sha2::Digest as _;
        let sha256 = sha2::Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Ok(Build {
            model: model_of(&version),
            version,
            sha256,
        })
    }
}

/// The model in a version line such as
/// `codecite 0.0.1 (embeddings: bge-small-en-v1.5@5c38ec7)`.
fn model_of(version: &str) -> Option<String> {
    let rest = version.split_once("(embeddings: ")?.1;
    Some(rest.split_once(')')?.0.to_owned())
}

#[derive(Serialize, Deserialize)]
struct IndexRuns {
    bm25: IndexRun,
    embeddings: Option<IndexRun>,
}

/// One full index of a corpus into an empty data directory.
#[derive(Serialize, Deserialize)]
struct IndexRun {
    /// Wall-clock seconds of `codecite index`.
    seconds: f64,
    /// The corpus file's size, with any SQLite side files.
    bytes: u64,
    /// The summary's `chunks:` line.
    chunks: Option<String>,
    /// The summary's `embeddings:` line.
    embeddings: Option<String>,
    /// Whether the run fetched the embedding model, so its time includes
    /// the download.
    model_fetched: bool,
    /// Whether it re-indexed a corpus kept from an earlier run (`--embedded`),
    /// reusing its vectors, so its time is not a full index's.
    #[serde(default)]
    cached: bool,
}

#[derive(Serialize, Deserialize)]
struct Arm {
    scores: Scores,
    outcomes: Vec<Outcome>,
}

/// Runs the benchmark, writes the reports and the scorecard, and prints
/// the scorecard. False when any repository failed; each failure is in
/// the scorecard and on stderr, and the others still run.
pub(crate) fn run(options: &Options<'_>) -> anyhow::Result<bool> {
    let repos = match options.repos {
        [] => all_repos(options.describe)?,
        some => some.to_vec(),
    };
    fs::create_dir_all(options.results)
        .with_context(|| format!("creating {}", options.results.display()))?;
    let build = Build::of(options.codecite)?;
    let work = Scratch::new()?;
    let mut failed = Vec::new();
    for repo in &repos {
        let path = options.results.join(format!("{repo}.json"));
        // A failed run leaves no report from an earlier one standing.
        let _ = fs::remove_file(&path);
        match run_repo(options, repo, &work.0.join(repo), &build) {
            Ok(report) => {
                if let Some(why) = &report.skipped {
                    eprintln!("{repo}: dense and hybrid skipped: {why}");
                }
                fs::write(&path, serde_json::to_string_pretty(&report)? + "\n")
                    .with_context(|| format!("writing {}", path.display()))?;
            }
            Err(err) => {
                eprintln!("{repo}: failed: {err:#}");
                failed.push((repo.clone(), format!("{err:#}")));
            }
        }
    }
    let (committed, unreadable) = read_committed(options.comparators, options.describe);
    for why in &unreadable {
        eprintln!("committed report skipped: {why}");
    }
    let card = scorecard(
        &read_reports(options.results)?,
        &failed,
        &committed,
        &unreadable,
    );
    let path = options.results.join("scorecard.md");
    fs::write(&path, &card).with_context(|| format!("writing {}", path.display()))?;
    print!("{card}");
    Ok(failed.is_empty())
}

/// Every repository with a `queries.toml` under `describe`, by name.
fn all_repos(describe: &Path) -> anyhow::Result<Vec<String>> {
    let mut repos = Vec::new();
    for entry in
        fs::read_dir(describe).with_context(|| format!("reading {}", describe.display()))?
    {
        let entry = entry?;
        if entry.path().join("queries.toml").is_file() {
            repos.push(entry.file_name().to_string_lossy().into_owned());
        }
    }
    repos.sort();
    Ok(repos)
}

/// A scratch directory, removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> anyhow::Result<Self> {
        let dir = std::env::temp_dir().join(format!("codecite-describe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        Ok(Scratch(dir))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Indexes `repo` both ways in `work` and scores each arm that can run.
fn run_repo(
    options: &Options<'_>,
    repo: &str,
    work: &Path,
    build: &Build,
) -> anyhow::Result<Report> {
    let file = read_queries(&options.describe.join(repo).join("queries.toml"))?;
    let manifest_path = options.manifests.join(repo).join("manifest.toml");
    let manifest = fs::read_to_string(&manifest_path)
        .with_context(|| format!("reading {}", manifest_path.display()))?;
    let name = manifest_name(&manifest)?;
    if name != file.corpus {
        bail!(
            "queries search corpus `{}`, but {} is `{name}`",
            file.corpus,
            manifest_path.display()
        );
    }
    fs::create_dir_all(work).with_context(|| format!("creating {}", work.display()))?;
    let plain = work.join("bm25.toml");
    let embedded = work.join("hybrid.toml");
    let dense_manifest = work.join("dense.toml");
    fs::write(&plain, stage(&manifest, "bm25")?)?;
    fs::write(&embedded, stage(&manifest, "hybrid")?)?;
    fs::write(&dense_manifest, stage(&manifest, "dense")?)?;

    // A first run fetches the sources into the shared cache, so neither
    // measured run pays for the network.
    index(options.codecite, &work.join("warm"), &file.corpus, &plain)?
        .map_err(anyhow::Error::msg)?;
    let bm25_data = work.join("bm25");
    let bm25_index =
        index(options.codecite, &bm25_data, &file.corpus, &plain)?.map_err(anyhow::Error::msg)?;
    let embed_data = match options.embedded {
        Some(dir) => dir.join(repo),
        None => work.join("embeddings"),
    };
    let cached = embed_data
        .join("codecite")
        .join(format!("{}.db", file.corpus))
        .is_file();
    let embed_index = if options.cached_only && !cached {
        Err(format!(
            "no cached embedded corpus in {}",
            embed_data.display()
        ))
    } else {
        index(options.codecite, &embed_data, &file.corpus, &embedded)?
            .map(|run| IndexRun { cached, ..run })
    };

    let queries: Vec<&Query> = file.query.iter().collect();
    let search = |data: &Path| {
        let mut cmd = Command::new(options.codecite);
        cmd.env("XDG_DATA_HOME", data);
        cmd
    };
    let arm = |data: &Path| -> anyhow::Result<Arm> {
        let outcomes = score(&queries, |query, by_file| {
            ranked(search(data), &file.corpus, &query.text, by_file)
        })?;
        Ok(Arm {
            scores: Scores::of(outcomes.iter()),
            outcomes,
        })
    };
    // An embedded arm whose model can't be loaded would score BM25: each
    // search is its own process, so one that falls back says so for all.
    let embedded_arm = |data: &Path| -> anyhow::Result<Arm> {
        if let Some(query) = queries.first() {
            let output = search(data)
                .args(crate::search_args(&file.corpus, &query.text, 1))
                .output()
                .with_context(|| format!("running {}", options.codecite.display()))?;
            let stderr = String::from_utf8_lossy(&output.stderr);
            if stderr.contains(FELL_BACK) {
                bail!("codecite search fell back to BM25: {}", stderr.trim());
            }
        }
        arm(data)
    };
    let mut comparators = BTreeMap::new();
    let comparators_skipped = match files_arm(options.clones, repo, &manifest, &queries) {
        Ok(arm) => {
            comparators.insert(BM25_FILES.to_owned(), arm);
            None
        }
        Err(err) => {
            eprintln!("{repo}: plain BM25 over files skipped: {err:#}");
            Some(format!("{err:#}"))
        }
    };
    let mut arms = BTreeMap::new();
    arms.insert("bm25".to_owned(), arm(&bm25_data).context("bm25 arm")?);
    let skipped = match &embed_index {
        Ok(_) => {
            arms.insert(
                "hybrid".to_owned(),
                embedded_arm(&embed_data).context("hybrid arm")?,
            );
            // The same corpus, its manifest now `dense`: every vector is
            // reused, and the corpus records the mode search ranks by.
            index(options.codecite, &embed_data, &file.corpus, &dense_manifest)?
                .map_err(anyhow::Error::msg)
                .context("indexing the dense arm's corpus")?;
            arms.insert(
                "dense".to_owned(),
                embedded_arm(&embed_data).context("dense arm")?,
            );
            None
        }
        Err(why) => Some(why.clone()),
    };
    Ok(Report {
        repo: repo.to_owned(),
        corpus: file.corpus,
        build: build.clone(),
        index: IndexRuns {
            bm25: bm25_index,
            embeddings: embed_index.ok(),
        },
        skipped,
        arms,
        comparators,
        comparators_skipped,
    })
}

/// Plain BM25 over the files of `manifest`'s pinned commit, from the clone
/// in `clones/<repo>`, which is made, or fetched into, when it lacks the
/// commit. The clone is partial; [`FileIndex::build`] fetches the pin's
/// blobs it lacks in one request.
fn files_arm(clones: &Path, repo: &str, manifest: &str, queries: &[&Query]) -> anyhow::Result<Arm> {
    let (url, commit) = git_source(manifest)?;
    check_commit(&commit)?;
    let clone = clones.join(repo);
    let git = |args: &[&str]| -> anyhow::Result<bool> {
        Ok(Command::new("git")
            .args(args)
            .output()
            .context("running git")?
            .status
            .success())
    };
    let dir = clone.to_string_lossy().into_owned();
    if !clone.is_dir() {
        fs::create_dir_all(clones).with_context(|| format!("creating {}", clones.display()))?;
        if !git(&["clone", "-q", "--filter=blob:none", "--", &url, &dir])? {
            bail!("cannot clone {url}");
        }
    }
    let object = format!("{commit}^{{commit}}");
    if !git(&["-C", &dir, "cat-file", "-e", &object])?
        && !git(&["-C", &dir, "fetch", "-q", "origin"])?
    {
        bail!("cannot fetch {url}");
    }
    let index = FileIndex::build(&clone, &commit)?;
    let outcomes = score(queries, |query, _| Ok(index.rank(&query.text, DEPTH)))?;
    Ok(Arm {
        scores: Scores::of(outcomes.iter()),
        outcomes,
    })
}

/// The url and commit of a manifest's first git source.
fn git_source(manifest: &str) -> anyhow::Result<(String, String)> {
    let table: toml::Table = toml::from_str(manifest).context("parsing the manifest")?;
    let source = table
        .get("source")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
        .find(|s| s.get("kind").and_then(toml::Value::as_str) == Some("git"))
        .context("the manifest has no git source")?;
    let field = |key: &str| {
        source
            .get(key)
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
            .with_context(|| format!("the manifest's git source has no `{key}`"))
    };
    Ok((field("url")?, field("commit")?))
}

/// Every committed comparator report in `dir`, each marked stale when its
/// repository's `<describe>/<repo>/queries.toml` no longer has the sha256
/// it ran on, and why each one that can't be read was skipped: a
/// comparator never decides anything, so a bad report can't fail the run.
/// None when `dir` doesn't exist.
fn read_committed(dir: &Path, describe: &Path) -> (Vec<Committed>, Vec<String>) {
    let (mut found, mut unreadable) = (Vec::new(), Vec::new());
    let Ok(entries) = fs::read_dir(dir) else {
        return (found, unreadable);
    };
    for entry in entries {
        let path = match entry {
            Ok(entry) => entry.path(),
            Err(err) => {
                unreadable.push(format!("{}: {err}", dir.display()));
                continue;
            }
        };
        if path.extension().is_none_or(|e| e != "json") {
            continue;
        }
        let parsed = fs::read(&path)
            .map_err(anyhow::Error::from)
            .and_then(|bytes| Ok(serde_json::from_slice::<Committed>(&bytes)?));
        let mut report = match parsed {
            Ok(report) => report,
            Err(err) => {
                let name = path.file_name().map_or_else(
                    || path.display().to_string(),
                    |n| n.to_string_lossy().into_owned(),
                );
                unreadable.push(format!("{name}: {err:#}"));
                continue;
            }
        };
        let queries = describe.join(&report.repo).join("queries.toml");
        report.stale =
            fs::read(&queries).map_or(true, |bytes| sha256(&bytes) != report.queries_sha256);
        found.push(report);
    }
    found.sort_by(|a, b| (&a.engine, &a.repo).cmp(&(&b.engine, &b.repo)));
    unreadable.sort();
    (found, unreadable)
}

/// The hex sha256 of `bytes`.
fn sha256(bytes: &[u8]) -> String {
    use sha2::Digest as _;
    sha2::Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The `name` of a corpus manifest.
fn manifest_name(manifest: &str) -> anyhow::Result<String> {
    let table: toml::Table = toml::from_str(manifest).context("parsing the manifest")?;
    match table.get("name") {
        Some(toml::Value::String(name)) => Ok(name.clone()),
        _ => bail!("the manifest has no `name`"),
    }
}

/// `manifest` as the benchmark indexes it: without its sources' `use` and
/// `license`, which codecite refuses without the policy opt-in and which
/// exclude nothing in these frozen manifests (as `without_license_keys` in
/// `evals/src/codecite_evals/manifest.py`), and with `retrieval` set to
/// `retrieval`.
fn stage(manifest: &str, retrieval: &str) -> anyhow::Result<String> {
    let mut table: toml::Table = toml::from_str(manifest).context("parsing the manifest")?;
    if let Some(toml::Value::Array(sources)) = table.get_mut("source") {
        for source in sources.iter_mut().filter_map(toml::Value::as_table_mut) {
            if source.get("use").and_then(toml::Value::as_str) == Some("excluded") {
                bail!("a source is excluded; dropping its `use` would index it");
            }
            source.remove("use");
            source.remove("license");
        }
    }
    table.insert(
        "retrieval".to_owned(),
        toml::Value::String(retrieval.to_owned()),
    );
    Ok(toml::to_string(&table)?)
}

/// Indexes `corpus` from `manifest` into the data directory `data`, empty
/// unless it holds a corpus kept by `--embedded`, timed. `Ok(Err(why))` when this `codecite` has no `embeddings` feature
/// for a manifest that turns them on; any other failure is an error.
fn index(
    codecite: &Path,
    data: &Path,
    corpus: &str,
    manifest: &Path,
) -> anyhow::Result<Result<IndexRun, String>> {
    let start = Instant::now();
    let output = Command::new(codecite)
        .env("XDG_DATA_HOME", data)
        .args([
            "index".as_ref(),
            corpus.as_ref(),
            "--manifest".as_ref(),
            manifest.as_os_str(),
        ])
        .output()
        .with_context(|| format!("running {}", codecite.display()))?;
    let seconds = start.elapsed().as_secs_f64();
    let stderr = String::from_utf8_lossy(&output.stderr);
    if !output.status.success() {
        if stderr.contains(NO_FEATURE) {
            return Ok(Err(format!("codecite was {NO_FEATURE}")));
        }
        // anyhow's report: the error, then each cause on its own line.
        let why: Vec<&str> = stderr
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty() && *l != "Caused by:")
            .collect();
        bail!("codecite index failed: {}", why.join(": "));
    }
    let stdout = String::from_utf8_lossy(&output.stdout);
    let line = |prefix: &str| {
        stdout
            .lines()
            .find(|l| l.starts_with(prefix))
            .map(str::to_owned)
    };
    Ok(Ok(IndexRun {
        seconds,
        bytes: corpus_bytes(&data.join("codecite"), corpus)?,
        chunks: line("chunks:"),
        embeddings: line("embeddings:"),
        model_fetched: stderr.contains("fetching the embedding model"),
        cached: false,
    }))
}

/// The size of `corpus`'s file in `dir`, with its `-wal` and `-shm`.
fn corpus_bytes(dir: &Path, corpus: &str) -> anyhow::Result<u64> {
    let db = format!("{corpus}.db");
    let mut bytes = 0;
    for entry in fs::read_dir(dir).with_context(|| format!("reading {}", dir.display()))? {
        let entry = entry?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if name == db || name.strip_prefix(&db).is_some_and(|s| s.starts_with('-')) {
            bytes += entry.metadata()?.len();
        }
    }
    Ok(bytes)
}

/// Every `<repo>.json` report in `results`, by repository.
fn read_reports(results: &Path) -> anyhow::Result<Vec<Report>> {
    let mut reports = Vec::new();
    for entry in fs::read_dir(results).with_context(|| format!("reading {}", results.display()))? {
        let path = entry?.path();
        if path.extension().is_some_and(|e| e == "json") {
            let report: Report = serde_json::from_slice(&fs::read(&path)?)
                .with_context(|| format!("parsing {}", path.display()))?;
            reports.push(report);
        }
    }
    reports.sort_by(|a, b| a.repo.cmp(&b.repo));
    Ok(reports)
}

/// How many of `arm`'s queries have an answer in the top [`DEPTH`].
fn hits(arm: &Arm) -> usize {
    arm.outcomes
        .iter()
        .filter(|o| o.rank.is_some_and(|r| r <= DEPTH as usize))
        .count()
}

/// The ship rule, from the reports: pooled hybrid Recall@10 must beat
/// BM25's, and no repository's hybrid may find more than [`MAX_DROP`]
/// fewer queries in its top 10 than BM25. `None` when any report lacks
/// the hybrid arm.
struct ShipRule {
    bm25: f64,
    hybrid: f64,
    /// The repository whose hybrid arm lost the most queries, and how many
    /// (0 when none lost any).
    worst: (String, usize),
}

impl ShipRule {
    fn of(reports: &[Report]) -> Option<ShipRule> {
        if reports.is_empty() {
            return None;
        }
        let mut worst = (String::new(), 0);
        for report in reports {
            let (bm25, hybrid) = (report.arms.get("bm25")?, report.arms.get("hybrid")?);
            let drop = hits(bm25).saturating_sub(hits(hybrid));
            if drop > worst.1 {
                worst = (report.repo.clone(), drop);
            }
        }
        Some(ShipRule {
            bm25: pooled(reports, "bm25")?.recall_at_10,
            hybrid: pooled(reports, "hybrid")?.recall_at_10,
            worst,
        })
    }

    fn passes(&self) -> bool {
        self.hybrid > self.bm25 && self.worst.1 <= MAX_DROP
    }
}

/// `arm`'s scores over every query of every report, or `None` when a
/// report lacks it.
fn pooled(reports: &[Report], arm: &str) -> Option<Scores> {
    let arms: Vec<&Arm> = reports
        .iter()
        .map(|r| r.arms.get(arm))
        .collect::<Option<_>>()?;
    Some(Scores::of(arms.iter().flat_map(|a| a.outcomes.iter())))
}

/// The scorecard: Recall@10 and MRR by arm, per repository and pooled, the
/// ship rule, the index runs, and any repository that failed.
fn scorecard(
    reports: &[Report],
    failed: &[(String, String)],
    committed: &[Committed],
    unreadable: &[String],
) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    let queries: usize = reports
        .iter()
        .filter_map(|r| r.arms.get("bm25"))
        .map(|a| a.outcomes.len())
        .sum();
    let _ = writeln!(out, "# Describe benchmark\n");
    let _ = writeln!(
        out,
        "{queries} queries over {} {}, each ranked to its top {DEPTH} distinct \
         files. BM25 searches the corpus indexed without embeddings; hybrid fuses the \
         dense ranking with BM25's on the corpus indexed with them; dense is the dense \
         ranking alone.\n",
        reports.len(),
        if reports.len() == 1 {
            "repository"
        } else {
            "repositories"
        }
    );
    let mut builds: Vec<&Build> = Vec::new();
    for report in reports {
        if !builds.contains(&&report.build) {
            builds.push(&report.build);
        }
    }
    let mixed = builds.len() > 1;
    if mixed {
        let _ = writeln!(
            out,
            "**These reports come from different codecite builds**, so the pooled row \
             mixes them and the ship rule is not checked; score every repository with \
             one build:\n"
        );
        for build in &builds {
            let repos: Vec<&str> = reports
                .iter()
                .filter(|r| r.build == **build)
                .map(|r| r.repo.as_str())
                .collect();
            let _ = writeln!(out, "- {}: {}", describe_build(build), repos.join(", "));
        }
        let _ = writeln!(out);
    } else if let Some(build) = builds.first() {
        let _ = writeln!(out, "Build: {}.\n", describe_build(build));
    }
    let _ = writeln!(
        out,
        "| Repository | Queries | BM25 R@10 | Dense R@10 | Hybrid R@10 | BM25 MRR | Dense MRR | Hybrid MRR |"
    );
    let _ = writeln!(
        out,
        "| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |"
    );
    let cells = |scores: &[Option<&Scores>]| {
        let r10 = scores
            .iter()
            .map(|s| s.map_or("skipped".to_owned(), |s| format!("{:.2}", s.recall_at_10)));
        let mrr = scores
            .iter()
            .map(|s| s.map_or("skipped".to_owned(), |s| format!("{:.2}", s.mrr)));
        r10.chain(mrr).collect::<Vec<_>>().join(" | ")
    };
    for report in reports {
        let scores: Vec<Option<&Scores>> = ARMS
            .iter()
            .map(|a| report.arms.get(*a).map(|a| &a.scores))
            .collect();
        let n = report.arms.get("bm25").map_or(0, |a| a.outcomes.len());
        let _ = writeln!(out, "| {} | {n} | {} |", report.repo, cells(&scores));
    }
    let pooled: Vec<Option<Scores>> = ARMS.iter().map(|a| pooled(reports, a)).collect();
    let pooled: Vec<Option<&Scores>> = pooled.iter().map(Option::as_ref).collect();
    let _ = writeln!(out, "| **pooled** | {queries} | {} |", cells(&pooled));

    let _ = writeln!(out);
    match ShipRule::of(reports) {
        Some(_) if mixed => {
            let _ = writeln!(
                out,
                "Ship rule: not checked: the reports come from different codecite builds."
            );
        }
        Some(rule) => {
            let verdict = if rule.passes() { "PASS" } else { "FAIL" };
            let _ = writeln!(
                out,
                "Ship rule: {verdict}: pooled hybrid Recall@10 {:.2} {} BM25's {:.2}; largest \
                 drop {} queries{} (at most {MAX_DROP} allowed). The history and retrieval \
                 benchmarks must show no loss too; they are checked on their own.",
                rule.hybrid,
                if rule.hybrid > rule.bm25 {
                    "beats"
                } else {
                    "does not beat"
                },
                rule.bm25,
                rule.worst.1,
                if rule.worst.1 > 0 {
                    format!(" ({})", rule.worst.0)
                } else {
                    String::new()
                },
            );
        }
        None => {
            let why = reports
                .iter()
                .find_map(|r| r.skipped.as_deref())
                .unwrap_or("no repository has a hybrid arm");
            let _ = writeln!(
                out,
                "Ship rule: not checked: dense and hybrid skipped ({why})."
            );
        }
    }

    out.push_str(&comparators_table(reports, committed, unreadable));

    let _ = writeln!(out, "\n## Index\n");
    let _ = writeln!(
        out,
        "| Repository | Chunks | Time | Size | With embeddings: time | Size | Size growth |"
    );
    let _ = writeln!(out, "| --- | --- | ---: | ---: | ---: | ---: | ---: |");
    for report in reports {
        let plain = &report.index.bm25;
        // `chunks: 1382 written` shows as `1382`.
        let chunks = plain
            .chunks
            .as_deref()
            .and_then(|l| l.split_whitespace().nth(1))
            .unwrap_or("-");
        let (time, size, growth) = match &report.index.embeddings {
            Some(e) => (
                format!(
                    "{:.1}s{}{}",
                    e.seconds,
                    if e.model_fetched {
                        " (with the model download)"
                    } else {
                        ""
                    },
                    if e.cached {
                        " (re-index of a cached corpus)"
                    } else {
                        ""
                    }
                ),
                mib(e.bytes),
                format!("{:.1}x", e.bytes as f64 / plain.bytes.max(1) as f64),
            ),
            None => ("skipped".to_owned(), "skipped".to_owned(), "-".to_owned()),
        };
        let _ = writeln!(
            out,
            "| {} | {chunks} | {:.1}s | {} | {time} | {size} | {growth} |",
            report.repo,
            plain.seconds,
            mib(plain.bytes),
        );
    }
    if !failed.is_empty() {
        let _ = writeln!(out, "\n## Failed\n");
        for (repo, why) in failed {
            let _ = writeln!(out, "- {repo}: {}", why.lines().next().unwrap_or(""));
        }
    }
    out
}

/// `## Comparators`: each repository's Recall@10 for codecite's BM25 and
/// hybrid arms beside plain BM25 over files, run now, and each committed
/// comparator, with the committed ones' versions and dates, and any
/// committed report that couldn't be read.
fn comparators_table<'r>(
    reports: &'r [Report],
    committed: &'r [Committed],
    unreadable: &[String],
) -> String {
    use std::fmt::Write as _;
    let mut tools: Vec<&str> = committed.iter().map(|c| c.engine.as_str()).collect();
    tools.dedup();
    let mut out = String::new();
    let _ = writeln!(out, "\n## Comparators\n");
    let _ = writeln!(
        out,
        "Reported beside codecite, never gated. Plain BM25 ranks whole files (path and \
         text, k1 0.9, b 0.4) and ran with this build; the committed tools ran by hand \
         (`evals/comparators`), at their defaults, and are not rerun here.\n"
    );
    let mut header =
        "| Repository | Queries | codecite BM25 | codecite hybrid | plain BM25 (files)".to_owned();
    for tool in &tools {
        let _ = write!(header, " | {tool} (committed)");
    }
    let _ = writeln!(out, "{header} |");
    let _ = writeln!(out, "| --- | ---: |{}", " ---: |".repeat(3 + tools.len()));
    let r10 = |outcomes: Option<Vec<&Outcome>>| {
        outcomes.map_or("-".to_owned(), |o| {
            format!("{:.2}", Scores::of(o.into_iter()).recall_at_10)
        })
    };
    let find = |tool: &str, repo: &str| {
        committed
            .iter()
            .find(|c| c.engine == tool && c.repo == repo)
    };
    // Each column's outcomes for one repository, `None` when it has none.
    let column = |report: &'r Report, i: usize| -> Option<Vec<&'r Outcome>> {
        match i {
            0 => report.arms.get("bm25").map(|a| a.outcomes.iter().collect()),
            1 => report
                .arms
                .get("hybrid")
                .map(|a| a.outcomes.iter().collect()),
            2 => report
                .comparators
                .get(BM25_FILES)
                .map(|a| a.outcomes.iter().collect()),
            _ => find(tools[i - 3], &report.repo).map(|c| c.outcomes.iter().collect()),
        }
    };
    let columns = 3 + tools.len();
    let mut queries = 0;
    for report in reports {
        let n = report.arms.get("bm25").map_or(0, |a| a.outcomes.len());
        queries += n;
        let mut cells = Vec::new();
        for i in 0..columns {
            let mut cell = r10(column(report, i));
            if i >= 3 && find(tools[i - 3], &report.repo).is_some_and(|c| c.stale) {
                cell.push_str(" (stale)");
            }
            cells.push(cell);
        }
        let _ = writeln!(out, "| {} | {n} | {} |", report.repo, cells.join(" | "));
    }
    let pooled: Vec<String> = (0..columns)
        .map(|i| {
            let all: Option<Vec<Vec<&Outcome>>> = reports.iter().map(|r| column(r, i)).collect();
            let mut cell = r10(all.map(|a| a.into_iter().flatten().collect()));
            // Stale when any report it pools is.
            if i >= 3
                && cell != "-"
                && reports
                    .iter()
                    .any(|r| find(tools[i - 3], &r.repo).is_some_and(|c| c.stale))
            {
                cell.push_str(" (stale)");
            }
            cell
        })
        .collect();
    let _ = writeln!(out, "| **pooled** | {queries} | {} |", pooled.join(" | "));
    let skipped: Vec<String> = reports
        .iter()
        .filter_map(|r| {
            r.comparators_skipped
                .as_ref()
                .map(|why| format!("{}: {why}", r.repo))
        })
        .collect();
    if !skipped.is_empty() {
        let _ = writeln!(out, "\nPlain BM25 skipped: {}.", skipped.join("; "));
    }
    if !unreadable.is_empty() {
        let _ = writeln!(
            out,
            "\nCommitted report skipped: {}.",
            unreadable.join("; ")
        );
    }
    if !tools.is_empty() {
        let _ = writeln!(out);
    }
    for tool in &tools {
        let mut runs: Vec<String> = committed
            .iter()
            .filter(|c| c.engine == *tool)
            .map(|c| format!("{} on {}", c.version, c.date))
            .collect();
        runs.sort();
        runs.dedup();
        let stale: Vec<&str> = committed
            .iter()
            .filter(|c| c.engine == *tool && c.stale)
            .map(|c| c.repo.as_str())
            .collect();
        let stale = if stale.is_empty() {
            String::new()
        } else {
            format!(
                "; stale for {}: their queries changed since",
                stale.join(", ")
            )
        };
        let _ = writeln!(out, "- {tool}: committed, {}{stale}.", runs.join(", "));
    }
    out
}

/// A build as the scorecard names it: its version line, which carries the
/// model, and the start of the binary's sha256.
fn describe_build(build: &Build) -> String {
    format!(
        "`{}`, binary sha256 {}",
        build.version,
        &build.sha256[..build.sha256.len().min(12)]
    )
}

/// `bytes` in MiB, to one decimal.
fn mib(bytes: u64) -> String {
    format!("{:.1} MiB", bytes as f64 / (1024.0 * 1024.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn arm(ranks: &[Option<usize>]) -> Arm {
        let outcomes: Vec<Outcome> = ranks
            .iter()
            .enumerate()
            .map(|(i, &rank)| Outcome {
                id: format!("q{i}"),
                class: "describe".into(),
                text: "t".into(),
                rank,
                top: None,
            })
            .collect();
        Arm {
            scores: Scores::of(outcomes.iter()),
            outcomes,
        }
    }

    fn run(seconds: f64, bytes: u64) -> IndexRun {
        IndexRun {
            seconds,
            bytes,
            chunks: Some("chunks: 3 written".into()),
            embeddings: None,
            model_fetched: false,
            cached: false,
        }
    }

    fn report(repo: &str, bm25: &[Option<usize>], hybrid: Option<&[Option<usize>]>) -> Report {
        let mut arms = BTreeMap::new();
        arms.insert("bm25".to_owned(), arm(bm25));
        if let Some(hybrid) = hybrid {
            arms.insert("dense".to_owned(), arm(hybrid));
            arms.insert("hybrid".to_owned(), arm(hybrid));
        }
        Report {
            repo: repo.into(),
            corpus: format!("history-{repo}"),
            build: Build {
                version: "codecite 0.0.1".into(),
                model: None,
                sha256: "0".repeat(64),
            },
            index: IndexRuns {
                bm25: run(1.0, 1024 * 1024),
                embeddings: hybrid.map(|_| run(2.0, 3 * 1024 * 1024)),
            },
            skipped: hybrid.is_none().then(|| "no feature".to_owned()),
            arms,
            comparators: BTreeMap::new(),
            comparators_skipped: None,
        }
    }

    #[test]
    fn staging_drops_use_and_license_and_sets_the_retrieval_mode() {
        let manifest = "# frozen\nname = \"history-x\"\n\n[[source]]\nkind = \"git\"\nname = \"x\"\nurl = \"u\"\ncommit = \"c\"\nuse = \"adapt\"\nlicense = \"MIT\"\n";
        let plain: toml::Table = toml::from_str(&stage(manifest, "bm25").unwrap()).unwrap();
        assert_eq!(plain["retrieval"].as_str(), Some("bm25"));
        let source = plain["source"].as_array().unwrap()[0].as_table().unwrap();
        assert!(source.get("use").is_none() && source.get("license").is_none());
        assert_eq!(source["commit"].as_str(), Some("c"));
        for mode in ["hybrid", "dense"] {
            let on: toml::Table = toml::from_str(&stage(manifest, mode).unwrap()).unwrap();
            assert_eq!(on["retrieval"].as_str(), Some(mode));
            assert_eq!(on["name"].as_str(), Some("history-x"));
        }
        let excluded = manifest.replace("\"adapt\"", "\"excluded\"");
        assert!(stage(&excluded, "bm25").is_err());
    }

    #[test]
    fn the_ship_rule_needs_a_pooled_gain_and_no_repository_down_more_than_two() {
        // a: hybrid finds one more; b: one fewer. Pooled 5/8 vs 5/8: a tie.
        let tie = [
            report(
                "a",
                &[Some(1), None, None, None],
                Some(&[Some(1), Some(3), None, None]),
            ),
            report(
                "b",
                &[Some(1), Some(2), Some(4), None],
                Some(&[Some(1), Some(2), None, None]),
            ),
        ];
        let rule = ShipRule::of(&tie).unwrap();
        assert_eq!(rule.worst, ("b".to_owned(), 1));
        assert!(!rule.passes(), "a tie does not beat BM25");

        // a gains three, b loses two: passes.
        let gain = [
            report(
                "a",
                &[None, None, None, None],
                Some(&[Some(1), Some(2), Some(3), None]),
            ),
            report(
                "b",
                &[Some(1), Some(2), None, None],
                Some(&[None, None, None, None]),
            ),
        ];
        let rule = ShipRule::of(&gain).unwrap();
        assert_eq!(rule.worst, ("b".to_owned(), 2));
        assert!(rule.passes());

        // b loses three: fails, even with a pooled gain.
        let drop = [
            report("a", &[None; 4], Some(&[Some(1), Some(2), Some(3), Some(4)])),
            report("b", &[Some(1), Some(2), Some(3), None], Some(&[None; 4])),
        ];
        let rule = ShipRule::of(&drop).unwrap();
        assert_eq!(rule.worst, ("b".to_owned(), 3));
        assert!(rule.hybrid > rule.bm25);
        assert!(!rule.passes());

        // A rank past the top 10 is a miss.
        let deep = [report("a", &[Some(11)], Some(&[Some(10)]))];
        assert!(ShipRule::of(&deep).unwrap().passes());

        // Any repository without hybrid: not checked.
        let skipped = [
            report("a", &[Some(1)], Some(&[Some(1)])),
            report("b", &[Some(1)], None),
        ];
        assert!(ShipRule::of(&skipped).is_none());
    }

    #[test]
    fn the_scorecard_pools_every_query_and_shows_the_index_runs() {
        let reports = [
            report("a", &[Some(1), None], Some(&[Some(1), Some(2)])),
            report("b", &[Some(2), None], Some(&[Some(1), None])),
        ];
        let card = scorecard(
            &reports,
            &[("c".to_owned(), "cannot clone\nmore".to_owned())],
            &[],
            &[],
        );
        assert!(card.contains("4 queries over 2 repositories"), "{card}");
        assert!(
            card.contains("| a | 2 | 0.50 | 1.00 | 1.00 | 0.50 | 0.75 | 0.75 |"),
            "{card}"
        );
        // Pooled: BM25 2/4, MRR (1 + 0.5) / 4; hybrid 3/4, (1 + 0.5 + 1) / 4.
        assert!(
            card.contains("| **pooled** | 4 | 0.50 | 0.75 | 0.75 | 0.38 | 0.62 | 0.62 |"),
            "{card}"
        );
        assert!(card.contains("Ship rule: PASS: pooled hybrid Recall@10 0.75 beats BM25's 0.50; largest drop 0 queries (at most 2 allowed)"), "{card}");
        assert!(
            card.contains("| a | 3 | 1.0s | 1.0 MiB | 2.0s | 3.0 MiB | 3.0x |"),
            "{card}"
        );
        assert!(card.contains("- c: cannot clone\n"), "{card}");
    }

    fn committed(engine: &str, repo: &str, ranks: &[Option<usize>], stale: bool) -> Committed {
        Committed {
            engine: engine.into(),
            repo: repo.into(),
            version: format!("{engine} 1.0"),
            date: "2026-12-12".into(),
            queries_sha256: String::new(),
            outcomes: arm(ranks).outcomes,
            stale,
        }
    }

    #[test]
    fn comparators_sit_beside_the_arms_and_are_labelled_committed() {
        let mut a = report("a", &[Some(1), None], Some(&[Some(1), Some(2)]));
        a.comparators
            .insert(BM25_FILES.to_owned(), arm(&[None, Some(3)]));
        let mut b = report("b", &[Some(2), None], Some(&[Some(1), None]));
        b.comparators_skipped = Some("cannot clone u".to_owned());
        let card = scorecard(
            &[a, b],
            &[],
            &[
                committed("semble", "a", &[Some(1), Some(1)], false),
                committed("semble", "b", &[None, Some(11)], true),
            ],
            &[],
        );
        assert!(
            card.contains("| Repository | Queries | codecite BM25 | codecite hybrid | plain BM25 (files) | semble (committed) |"),
            "{card}"
        );
        assert!(
            card.contains("| a | 2 | 0.50 | 1.00 | 0.50 | 1.00 |"),
            "{card}"
        );
        assert!(
            card.contains("| b | 2 | 0.50 | 0.50 | - | 0.00 (stale) |"),
            "{card}"
        );
        // b has no plain BM25, so it isn't pooled; semble is: 2 of 4, and
        // b's report is stale.
        assert!(
            card.contains("| **pooled** | 4 | 0.50 | 0.75 | - | 0.50 (stale) |"),
            "{card}"
        );
        assert!(
            card.contains("Plain BM25 skipped: b: cannot clone u."),
            "{card}"
        );
        assert!(
            card.contains("- semble: committed, semble 1.0 on 2026-12-12; stale for b: their queries changed since."),
            "{card}"
        );
    }

    #[test]
    fn a_committed_report_is_stale_when_its_queries_changed() {
        let dir = tempfile::tempdir().unwrap();
        let (describe, comparators) = (dir.path().join("d"), dir.path().join("c"));
        fs::create_dir_all(describe.join("a")).unwrap();
        fs::create_dir_all(&comparators).unwrap();
        fs::write(describe.join("a/queries.toml"), "q").unwrap();
        let report = |sha: &str| {
            format!(
                r#"{{"engine":"zoekt","repo":"a","version":"z","date":"d","queries_sha256":"{sha}","all":{{"queries":0,"recall_at_1":0,"recall_at_10":0,"mrr":0}},"outcomes":[]}}"#
            )
        };
        fs::write(comparators.join("a-zoekt.json"), report(&sha256(b"q"))).unwrap();
        fs::write(comparators.join("notes.txt"), "not a report").unwrap();
        let (found, unreadable) = read_committed(&comparators, &describe);
        assert_eq!(found.len(), 1);
        assert!(!found[0].stale);
        assert!(unreadable.is_empty());
        fs::write(describe.join("a/queries.toml"), "q2").unwrap();
        assert!(read_committed(&comparators, &describe).0[0].stale);
        let (none, unreadable) = read_committed(&dir.path().join("none"), &describe);
        assert!(none.is_empty() && unreadable.is_empty());
    }

    #[test]
    fn an_unreadable_committed_report_is_skipped_and_said_to_be() {
        let dir = tempfile::tempdir().unwrap();
        let comparators = dir.path().join("c");
        fs::create_dir_all(&comparators).unwrap();
        fs::write(comparators.join("a-zoekt.json"), "{not json").unwrap();
        // A report missing a required field.
        fs::write(
            comparators.join("a-semble.json"),
            r#"{"engine":"semble","repo":"a"}"#,
        )
        .unwrap();
        let (found, unreadable) = read_committed(&comparators, dir.path());
        assert!(found.is_empty());
        assert_eq!(unreadable.len(), 2, "{unreadable:?}");
        assert!(
            unreadable
                .iter()
                .all(|u| u.contains("a-zoekt.json") || u.contains("a-semble.json"))
        );
        let card = scorecard(&[report("a", &[Some(1)], None)], &[], &found, &unreadable);
        assert!(card.contains("Committed report skipped: "), "{card}");
        assert!(card.contains("a-zoekt.json"), "{card}");
    }

    #[test]
    fn the_pooled_row_of_a_committed_tool_says_when_any_report_is_stale() {
        let card = scorecard(
            &[report("a", &[Some(1)], None), report("b", &[Some(1)], None)],
            &[],
            &[
                committed("zoekt", "a", &[Some(1)], false),
                committed("zoekt", "b", &[None], true),
            ],
            &[],
        );
        assert!(
            card.contains("| **pooled** | 2 | 1.00 | - | - | 0.50 (stale) |"),
            "{card}"
        );
    }

    /// A git repository of two files, and a manifest naming it at its
    /// commit, served so a partial clone works.
    fn source_repo(root: &Path) -> (String, String) {
        let source = root.join("source");
        fs::create_dir_all(&source).unwrap();
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&source)
                .args([
                    "-c",
                    "user.name=b",
                    "-c",
                    "user.email=b@example.com",
                    "-c",
                    "commit.gpgsign=false",
                ])
                .args(args)
                .env_remove("GIT_DIR")
                .env_remove("GIT_WORK_TREE")
                .env_remove("GIT_INDEX_FILE")
                .output()
                .unwrap();
            assert!(out.status.success(), "git {args:?}: {out:?}");
            String::from_utf8(out.stdout).unwrap()
        };
        git(&["init", "-q"]);
        fs::write(source.join("refresh.py"), "def refresh(token): pass\n").unwrap();
        fs::write(source.join("other.py"), "x = 1\n").unwrap();
        git(&["add", "."]);
        git(&["commit", "-q", "-m", "one"]);
        git(&["config", "uploadpack.allowFilter", "true"]);
        git(&["config", "uploadpack.allowAnySHA1InWant", "true"]);
        let commit = git(&["rev-parse", "HEAD"]).trim().to_owned();
        let manifest = format!(
            "name = \"history-s\"\n[[source]]\nkind = \"git\"\nurl = \"file://{}\"\ncommit = \"{commit}\"\n",
            source.display()
        );
        (manifest, commit)
    }

    fn query(text: &str, answer: &str) -> Query {
        Query {
            id: "q".into(),
            class: "describe".into(),
            text: text.into(),
            answers: vec![answer.into()],
            source: None,
        }
    }

    #[test]
    fn plain_bm25_clones_the_pin_and_ranks_its_files() {
        let dir = tempfile::tempdir().unwrap();
        let (manifest, _) = source_repo(dir.path());
        let clones = dir.path().join("clones");
        let q = query("refresh the token", "refresh.py");
        let arm = files_arm(&clones, "s", &manifest, &[&q]).unwrap();
        assert_eq!(arm.outcomes[0].rank, Some(1));
        assert!(clones.join("s").is_dir());
        // The clone is kept and reused.
        let again = files_arm(&clones, "s", &manifest, &[&q]).unwrap();
        assert_eq!(again.outcomes[0].rank, Some(1));
    }

    #[test]
    fn plain_bm25_refuses_a_commit_before_running_git() {
        let dir = tempfile::tempdir().unwrap();
        let (manifest, commit) = source_repo(dir.path());
        let bad = manifest.replace(&commit, "--output=x");
        let clones = dir.path().join("clones");
        let err = files_arm(&clones, "s", &bad, &[]).err().unwrap();
        assert!(
            format!("{err:#}").contains("is not a commit hash"),
            "{err:#}"
        );
        assert!(!clones.exists(), "nothing was cloned");
    }

    #[test]
    fn the_git_source_gives_the_url_and_commit() {
        let manifest = "name = \"x\"\n[[source]]\nkind = \"git\"\nurl = \"https://e/x\"\ncommit = \"abc1234\"\n";
        assert_eq!(
            git_source(manifest).unwrap(),
            ("https://e/x".to_owned(), "abc1234".to_owned())
        );
        assert!(git_source("name = \"x\"\n").is_err());
    }

    #[test]
    fn the_model_comes_from_the_version_line() {
        assert_eq!(
            model_of("codecite 0.0.1 (embeddings: bge-small-en-v1.5@5c38ec7)").as_deref(),
            Some("bge-small-en-v1.5@5c38ec7")
        );
        assert_eq!(model_of("codecite 0.0.1"), None);
    }

    #[test]
    fn only_the_corpus_and_its_side_files_count_toward_its_size() {
        let dir = tempfile::tempdir().unwrap();
        for (name, len) in [
            ("x.db", 10),
            ("x.db-wal", 5),
            ("x.db.lock", 100),
            ("xy.db", 100),
        ] {
            fs::write(dir.path().join(name), vec![0; len]).unwrap();
        }
        assert_eq!(corpus_bytes(dir.path(), "x").unwrap(), 15);
    }
}
