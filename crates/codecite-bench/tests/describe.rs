//! `codecite-bench --describe`: a two-query fixture scored by the BM25,
//! dense and hybrid arms, against a stand-in `codecite` that answers each
//! arm differently, and once more with the real binary and model.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

/// A stand-in for `codecite`. `--version` names a build, with the model
/// when `FAKE_FEATURE` is set. `index` writes a corpus file recording the
/// manifest's `retrieval`, refusing a manifest that still has a `use` key
/// and, unless `FAKE_FEATURE` is set, one whose `retrieval` embeds, as a
/// build without the feature does. `search` ranks by the mode the corpus
/// records, so each arm answers only on a corpus indexed for it, and each
/// arm ranks differently. With `FAKE_FALLBACK` set, an embedded corpus is
/// searched by BM25 with the note the real one prints when its model
/// can't be loaded.
const FAKE: &str = r#"#!/bin/sh
set -eu
case "$1" in
--version)
  if [ -n "${FAKE_FEATURE:-}" ]; then
    echo "codecite 0.0.1 (embeddings: fake-model@1234567)"
  else
    echo "codecite 0.0.1"
  fi
  exit 0
  ;;
esac
data="$XDG_DATA_HOME/codecite"
case "$1" in
index)
  manifest="$4"
  if grep -q '^use' "$manifest"; then echo "error: a source sets use" >&2; exit 1; fi
  mkdir -p "$data"
  mode="$(sed -n 's/^retrieval = "\(.*\)"$/\1/p' "$manifest")"
  if [ "$mode" = hybrid ] || [ "$mode" = dense ]; then
    if [ -z "${FAKE_FEATURE:-}" ]; then
      echo "error: corpus \`$2\` sets \`retrieval = \"$mode\"\`, but this codecite was built without the \`embeddings\` feature; install one built with \`--features embeddings\`, or set \`retrieval = \"bm25\"\`" >&2
      exit 1
    fi
    printf '%-6s vectors chunks' "$mode" >"$data/$2.db"
    echo "indexed corpus \`$2\`"
    echo "chunks: 3 written"
    echo "embeddings: embedded 3, reused 0, embedding 0.01s"
  else
    printf 'chunks' >"$data/$2.db"
    echo "indexed corpus \`$2\`"
    echo "chunks: 3 written"
  fi
  ;;
search)
  corpus="$7"
  text="$8"
  arm="$(cut -c1-6 "$data/$corpus.db" | tr -d ' ')"
  case "$arm" in hybrid | dense) ;; *) arm=bm25 ;; esac
  if [ "$arm" != bm25 ] && [ -n "${FAKE_FALLBACK:-}" ]; then
    echo "codecite: loading the embedding model: gone; searching by BM25 alone" >&2
    arm=bm25
  fi
  c() { printf '{"citation":"fake@0123abcd:%s#L1"}' "$1"; }
  case "$arm:$text" in
  bm25:first*) out="$(c a.rs)" ;;
  bm25:second*) out="$(c c.rs),$(c c.rs),$(c b.rs)" ;;
  dense:first*) out="$(c c.rs)" ;;
  dense:second*) out="$(c b.rs)" ;;
  hybrid:first*) out="$(c d.rs),$(c a.rs)" ;;
  hybrid:second*) out="$(c b.rs)" ;;
  esac
  printf '{"results":[%s]}\n' "$out"
  ;;
esac
"#;

/// The fixture: one repository, `fake`, with two describe queries, its
/// manifest in a history directory, and the stand-in binary.
struct Fixture {
    tmp: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        fs::create_dir_all(root.join("describe/fake")).unwrap();
        fs::create_dir_all(root.join("history/fake")).unwrap();
        fs::write(
            root.join("describe/fake/queries.toml"),
            r#"corpus = "fake"

[[query]]
id = "fake-d01"
class = "describe"
text = "first: what turns the thing on"
answers = ["a.rs"]

[[query]]
id = "fake-d02"
class = "describe"
text = "second: what turns it off again"
answers = ["b.rs"]
"#,
        )
        .unwrap();
        fs::write(
            root.join("history/fake/manifest.toml"),
            r#"# A frozen manifest.
name = "fake"

[[source]]
kind = "git"
name = "fake"
url = "https://example.com/fake"
commit = "0123abcd0123abcd0123abcd0123abcd0123abcd"
use = "adapt"
"#,
        )
        .unwrap();
        let fake = root.join("codecite");
        fs::write(&fake, FAKE).unwrap();
        use std::os::unix::fs::PermissionsExt as _;
        fs::set_permissions(&fake, fs::Permissions::from_mode(0o755)).unwrap();
        Fixture { tmp }
    }

    fn path(&self, rel: &str) -> PathBuf {
        self.tmp.path().join(rel)
    }

    fn run(&self, codecite: &Path, vars: &[(&str, &str)]) -> Output {
        self.run_with(codecite, vars, &[])
    }

    fn run_with(&self, codecite: &Path, vars: &[(&str, &str)], args: &[&str]) -> Output {
        Command::new(env!("CARGO_BIN_EXE_codecite-bench"))
            .args(["--describe".as_ref(), self.path("describe").as_os_str()])
            .args(["--manifests".as_ref(), self.path("history").as_os_str()])
            .args(["--codecite".as_ref(), codecite.as_os_str()])
            .args(args)
            .env_remove("FAKE_FEATURE")
            .env_remove("FAKE_FALLBACK")
            .envs(vars.iter().copied())
            .output()
            .unwrap()
    }

    fn report(&self) -> serde_json::Value {
        serde_json::from_slice(&fs::read(self.path("describe/results/fake.json")).unwrap()).unwrap()
    }

    fn scorecard(&self) -> String {
        fs::read_to_string(self.path("describe/results/scorecard.md")).unwrap()
    }
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// The first answer's rank of each query in `arm`, in query order.
fn ranks(report: &serde_json::Value, arm: &str) -> Vec<Option<u64>> {
    report["arms"][arm]["outcomes"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["rank"].as_u64())
        .collect()
}

#[test]
fn each_arm_scores_the_two_queries() {
    let fixture = Fixture::new();
    let output = fixture.run(&fixture.path("codecite"), &[("FAKE_FEATURE", "1")]);
    assert!(output.status.success(), "{}", stderr(&output));

    let report = fixture.report();
    assert_eq!(report["repo"], "fake");
    // BM25 finds a.rs first and b.rs second (c.rs's two chunks count once).
    // Each arm ranks its own way, so an arm run on a corpus indexed for
    // another shows here.
    assert_eq!(ranks(&report, "bm25"), [Some(1), Some(2)]);
    assert_eq!(ranks(&report, "dense"), [None, Some(1)]);
    assert_eq!(ranks(&report, "hybrid"), [Some(2), Some(1)]);
    let tops = |arm: &str| -> Vec<String> {
        report["arms"][arm]["outcomes"]
            .as_array()
            .unwrap()
            .iter()
            .map(|o| o["top"].as_str().unwrap().to_owned())
            .collect()
    };
    assert_eq!(
        tops("bm25"),
        ["fake@0123abcd:a.rs#L1", "fake@0123abcd:c.rs#L1"]
    );
    assert_eq!(
        tops("dense"),
        ["fake@0123abcd:c.rs#L1", "fake@0123abcd:b.rs#L1"]
    );
    assert_eq!(
        tops("hybrid"),
        ["fake@0123abcd:d.rs#L1", "fake@0123abcd:b.rs#L1"]
    );
    assert_eq!(report["arms"]["hybrid"]["scores"]["mrr"], 0.75);
    // The build that ran: its version, its model and the binary's hash.
    let build = &report["build"];
    assert_eq!(
        build["version"],
        "codecite 0.0.1 (embeddings: fake-model@1234567)"
    );
    assert_eq!(build["model"], "fake-model@1234567");
    assert_eq!(build["sha256"].as_str().unwrap().len(), 64);
    assert_eq!(report["arms"]["bm25"]["scores"]["recall_at_10"], 1.0);
    assert_eq!(report["arms"]["bm25"]["scores"]["mrr"], 0.75);
    assert_eq!(report["arms"]["dense"]["scores"]["recall_at_10"], 0.5);
    assert!(report["skipped"].is_null());
    // Both index runs are measured: the embedded corpus is the larger.
    let plain = &report["index"]["bm25"];
    let embedded = &report["index"]["embeddings"];
    assert_eq!(plain["bytes"], 6);
    assert_eq!(embedded["bytes"], 21);
    assert!(plain["seconds"].as_f64().unwrap() >= 0.0);
    assert_eq!(plain["chunks"], "chunks: 3 written");
    assert_eq!(
        embedded["embeddings"],
        "embeddings: embedded 3, reused 0, embedding 0.01s"
    );

    let card = fixture.scorecard();
    assert!(card.contains("fake-model@1234567"), "{card}");
    assert!(
        card.contains("| fake | 2 | 1.00 | 0.50 | 1.00 | 0.75 | 0.50 | 0.75 |"),
        "{card}"
    );
    assert!(
        card.contains("| **pooled** | 2 | 1.00 | 0.50 | 1.00 |"),
        "{card}"
    );
    // Hybrid ties BM25, so it does not beat it: the rule fails.
    assert!(card.contains("Ship rule: FAIL"), "{card}");
    assert!(card.contains("largest drop 0 queries"), "{card}");
    // stdout is the scorecard too.
    assert_eq!(String::from_utf8_lossy(&output.stdout), card);
}

/// An embedded arm whose model can't be loaded would score BM25 under its
/// name: the repository fails instead.
#[test]
fn an_embedded_arm_that_falls_back_to_bm25_fails() {
    let fixture = Fixture::new();
    let output = fixture.run(
        &fixture.path("codecite"),
        &[("FAKE_FEATURE", "1"), ("FAKE_FALLBACK", "1")],
    );
    assert!(!output.status.success());
    let err = stderr(&output);
    assert!(err.contains("hybrid arm"), "{err}");
    assert!(err.contains("fell back to BM25"), "{err}");
    assert!(!fixture.path("describe/results/fake.json").exists());
}

#[test]
fn without_the_feature_dense_and_hybrid_are_skipped() {
    let fixture = Fixture::new();
    let output = fixture.run(&fixture.path("codecite"), &[]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(stderr(&output).contains("skipped"), "{}", stderr(&output));

    let report = fixture.report();
    assert_eq!(ranks(&report, "bm25"), [Some(1), Some(2)]);
    assert!(report["arms"]["dense"].is_null());
    assert!(report["arms"]["hybrid"].is_null());
    assert!(report["index"]["embeddings"].is_null());
    assert_eq!(report["build"]["version"], "codecite 0.0.1");
    assert!(report["build"]["model"].is_null());
    assert!(
        report["skipped"].as_str().unwrap().contains("embeddings"),
        "{report}"
    );
    let card = fixture.scorecard();
    assert!(
        card.contains("| fake | 2 | 1.00 | skipped | skipped | 0.75 |"),
        "{card}"
    );
    assert!(card.contains("Ship rule: not checked"), "{card}");
}

/// With `--embedded`, the embedded corpus lives on in that directory, so a
/// later run re-indexes it and reuses its vectors; with `--cached-only` a
/// repository whose embedded corpus isn't there yet skips dense and hybrid
/// rather than embed it from scratch, which is what CI does on a cold cache.
#[test]
fn a_cached_embedded_corpus_is_reused_and_a_cold_one_skipped() {
    let fixture = Fixture::new();
    let embedded = fixture.path("embedded");
    let dir = embedded.to_str().unwrap();
    let feature = [("FAKE_FEATURE", "1")];

    // Cold: nothing cached, so nothing is embedded and nothing is written.
    let output = fixture.run_with(
        &fixture.path("codecite"),
        &feature,
        &["--embedded", dir, "--cached-only"],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let report = fixture.report();
    assert_eq!(ranks(&report, "bm25"), [Some(1), Some(2)]);
    assert!(report["arms"]["hybrid"].is_null(), "{report:#}");
    assert!(report["index"]["embeddings"].is_null(), "{report:#}");
    assert!(
        report["skipped"]
            .as_str()
            .unwrap()
            .contains("no cached embedded corpus"),
        "{report:#}"
    );
    assert!(!embedded.join("fake").exists());
    let card = fixture.scorecard();
    assert!(
        card.contains("| fake | 2 | 1.00 | skipped | skipped |"),
        "{card}"
    );
    assert!(card.contains("Ship rule: not checked"), "{card}");

    // Warming: the embedded corpus is built in the directory and kept.
    let output = fixture.run_with(&fixture.path("codecite"), &feature, &["--embedded", dir]);
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(embedded.join("fake/codecite/fake.db").is_file());
    let report = fixture.report();
    assert_eq!(ranks(&report, "hybrid"), [Some(2), Some(1)]);
    assert_eq!(report["index"]["embeddings"]["cached"], false);

    // Warm: the cached corpus is re-indexed and every arm scored.
    let output = fixture.run_with(
        &fixture.path("codecite"),
        &feature,
        &["--embedded", dir, "--cached-only"],
    );
    assert!(output.status.success(), "{}", stderr(&output));
    let report = fixture.report();
    assert!(report["skipped"].is_null(), "{report:#}");
    assert_eq!(ranks(&report, "dense"), [None, Some(1)]);
    assert_eq!(ranks(&report, "hybrid"), [Some(2), Some(1)]);
    assert_eq!(report["index"]["embeddings"]["cached"], true);
    let card = fixture.scorecard();
    assert!(card.contains("(re-index of a cached corpus)"), "{card}");
    assert!(card.contains("Ship rule: FAIL"), "{card}");
}

#[test]
fn cached_only_needs_an_embedded_directory() {
    let fixture = Fixture::new();
    let output = fixture.run_with(&fixture.path("codecite"), &[], &["--cached-only"]);
    assert!(!output.status.success());
    // Refused by clap for the missing `--embedded`, not for another reason.
    assert!(
        stderr(&output).contains("--embedded"),
        "{}",
        stderr(&output)
    );
    assert!(!fixture.path("describe/results").exists());
}

/// Reports from two builds are not pooled into a ship-rule verdict.
#[test]
fn reports_from_different_builds_are_flagged() {
    let fixture = Fixture::new();
    let output = fixture.run(&fixture.path("codecite"), &[("FAKE_FEATURE", "1")]);
    assert!(output.status.success(), "{}", stderr(&output));
    // A second repository, scored by another build of the stand-in.
    fs::create_dir_all(fixture.path("describe/other")).unwrap();
    fs::create_dir_all(fixture.path("history/other")).unwrap();
    for (from, to) in [
        ("describe/fake/queries.toml", "describe/other/queries.toml"),
        ("history/fake/manifest.toml", "history/other/manifest.toml"),
    ] {
        fs::copy(fixture.path(from), fixture.path(to)).unwrap();
    }
    let other = fixture.path("other-codecite");
    fs::write(&other, format!("{FAKE}# another build\n")).unwrap();
    use std::os::unix::fs::PermissionsExt as _;
    fs::set_permissions(&other, fs::Permissions::from_mode(0o755)).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_codecite-bench"))
        .args(["--describe".as_ref(), fixture.path("describe").as_os_str()])
        .args(["--manifests".as_ref(), fixture.path("history").as_os_str()])
        .args(["--codecite".as_ref(), other.as_os_str()])
        .args(["--repo", "other"])
        .env("FAKE_FEATURE", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", stderr(&output));
    let card = fixture.scorecard();
    assert!(
        card.contains("| fake |") && card.contains("| other |"),
        "{card}"
    );
    assert!(card.contains("different codecite builds"), "{card}");
    assert!(card.contains("Ship rule: not checked"), "{card}");
}

#[test]
fn a_repository_that_fails_is_reported_and_fails_the_run() {
    let fixture = Fixture::new();
    // A corpus line that isn't the manifest's name.
    let queries = fixture.path("describe/fake/queries.toml");
    let text = fs::read_to_string(&queries).unwrap();
    fs::write(
        &queries,
        text.replace("corpus = \"fake\"", "corpus = \"other\""),
    )
    .unwrap();
    let output = fixture.run(&fixture.path("codecite"), &[("FAKE_FEATURE", "1")]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("fake"), "{}", stderr(&output));
    assert!(!fixture.path("describe/results/fake.json").exists());
    assert!(
        fixture.scorecard().contains("fake: "),
        "{}",
        fixture.scorecard()
    );
}

/// With a `codecite` built with the `embeddings` feature (`CODECITE_BIN`)
/// and a filled model cache (`CODECITE_EMBED_MODEL_DIR`), each arm runs for
/// real over a three-file local repository.
#[test]
#[ignore = "needs CODECITE_BIN (built with --features embeddings) and CODECITE_EMBED_MODEL_DIR"]
fn the_real_binary_scores_each_arm() {
    let bin = PathBuf::from(std::env::var_os("CODECITE_BIN").expect("CODECITE_BIN"));
    let models = PathBuf::from(
        std::env::var_os("CODECITE_EMBED_MODEL_DIR").expect("CODECITE_EMBED_MODEL_DIR"),
    );
    let fixture = Fixture::new();
    let repo = fixture.path("work");
    fs::create_dir_all(&repo).unwrap();
    for (path, text) in [
        (
            "retry.rs",
            "/// Sleeps twice as long before each new attempt.\npub fn backoff(delay: u64) -> u64 {\n    delay * 2\n}\n",
        ),
        (
            "render.rs",
            "/// Draws the page header.\npub fn header(title: &str) -> String {\n    format!(\"<h1>{title}</h1>\")\n}\n",
        ),
        (
            "parse.rs",
            "/// Reads a number from its decimal digits.\npub fn number(digits: &str) -> u64 {\n    digits.parse().unwrap_or(0)\n}\n",
        ),
    ] {
        fs::write(repo.join(path), text).unwrap();
    }
    for args in [
        &["init", "-q"][..],
        &["add", "."],
        &[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "commit",
            "-q",
            "-m",
            "init",
        ],
    ] {
        let ok = Command::new("git")
            .current_dir(&repo)
            .args(args)
            .status()
            .unwrap();
        assert!(ok.success(), "git {args:?}");
    }
    fs::write(
        fixture.path("history/fake/manifest.toml"),
        format!(
            "name = \"fake\"\n\n[[source]]\nkind = \"local\"\nname = \"fake\"\npath = {:?}\n",
            repo.to_str().unwrap()
        ),
    )
    .unwrap();
    fs::write(
        fixture.path("describe/fake/queries.toml"),
        r#"corpus = "fake"

[[query]]
id = "fake-d01"
class = "describe"
text = "wait longer when it fails"
answers = ["retry.rs"]

[[query]]
id = "fake-d02"
class = "describe"
text = "turn text into an integer"
answers = ["parse.rs"]
"#,
    )
    .unwrap();
    let cache = fixture.path("cache");
    fs::create_dir_all(cache.join("codecite")).unwrap();
    std::os::unix::fs::symlink(
        models.canonicalize().unwrap(),
        cache.join("codecite/models"),
    )
    .unwrap();
    let output = fixture.run(&bin, &[("XDG_CACHE_HOME", cache.to_str().unwrap())]);
    assert!(output.status.success(), "{}", stderr(&output));
    let report = fixture.report();
    for arm in ["bm25", "dense", "hybrid"] {
        assert_eq!(ranks(&report, arm).len(), 2, "{arm}: {report:#}");
    }
    assert_eq!(ranks(&report, "dense")[0], Some(1), "{report:#}");
    // Three short vectors fit in pages the corpus file already has.
    let index = &report["index"];
    assert!(
        index["embeddings"]["bytes"].as_u64() >= index["bm25"]["bytes"].as_u64(),
        "{index:#}"
    );
}
