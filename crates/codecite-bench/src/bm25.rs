//! A comparator, not a baseline the gate reads: plain BM25 over whole files
//! of a pinned commit, the baseline of SWE-bench and most retrieval papers.
//! Every text file is one document, its path and its text; there is no
//! chunking, no role weight and no name boost, so codecite's lead over it is
//! what those add.

use std::collections::HashMap;
use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context as _, bail};
use unicode_normalization::UnicodeNormalization as _;
use unicode_normalization::char::is_combining_mark;

use crate::grep::check_commit;

/// Pyserini's defaults, which SWE-bench's BM25 baseline ran with.
const K1: f64 = 0.9;
const B: f64 = 0.4;

/// How many leading bytes the binary sniff reads: git's own limit, as
/// codecite's walker.
const SNIFF: usize = 8000;

/// The words of `text` as FTS5's `unicode61` tokenizer splits them with
/// its default `remove_diacritics=1`, the tokenizer codecite's index uses:
/// runs of letters and digits, lowercased, accents folded away ("ç" is
/// "c"). `_` and every other symbol separate words.
pub(crate) fn tokens(text: &str) -> std::vec::IntoIter<String> {
    let folded: String = if text.is_ascii() {
        text.to_owned()
    } else {
        // Decomposed, then without the combining marks: the base letters.
        text.nfd().filter(|&c| !is_combining_mark(c)).collect()
    };
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect::<Vec<_>>()
        .into_iter()
}

/// Fetches every blob of `commit` that the repository at `git_dir`, a
/// partial clone, lacks, in one request, as git's own lazy fetch does for
/// a batch: reading them one by one would fetch each on its own. Returns
/// how many it fetched; none when the clone has them all.
pub(crate) fn fetch_missing(git_dir: &Path, commit: &str) -> anyhow::Result<usize> {
    check_commit(commit)?;
    let listed = Command::new("git")
        .arg("-C")
        .arg(git_dir)
        .args([
            "rev-list",
            "--objects",
            "--no-walk",
            "--missing=print",
            commit,
        ])
        .output()
        .context("running git rev-list")?;
    if !listed.status.success() {
        bail!(
            "git rev-list failed: {}",
            String::from_utf8_lossy(&listed.stderr).trim()
        );
    }
    let missing: String = String::from_utf8_lossy(&listed.stdout)
        .lines()
        .filter_map(|l| l.strip_prefix('?'))
        .map(|oid| format!("{oid}\n"))
        .collect();
    let count = missing.lines().count();
    if count == 0 {
        return Ok(0);
    }
    let mut child = Command::new("git")
        .arg("-C")
        .arg(git_dir)
        .args([
            "-c",
            "fetch.negotiationAlgorithm=noop",
            "fetch",
            "-q",
            "origin",
            "--no-tags",
            "--no-write-fetch-head",
            "--recurse-submodules=no",
            "--filter=blob:none",
            "--stdin",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("running git fetch")?;
    child
        .stdin
        .take()
        .context("git fetch's stdin")?
        .write_all(missing.as_bytes())?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!(
            "git fetch of {count} missing blobs failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(count)
}

/// An inverted index of one commit's text files.
pub struct FileIndex {
    commit: String,
    paths: Vec<String>,
    lengths: Vec<u32>,
    average: f64,
    /// term -> (document, term frequency)
    postings: HashMap<String, Vec<(u32, u32)>>,
}

impl FileIndex {
    /// Indexes every blob of `commit` in the repository at `git_dir` that
    /// isn't binary (a NUL in its first 8000 bytes) or a symlink. A partial
    /// clone fetches the blobs it lacks first, in one request.
    pub fn build(git_dir: &Path, commit: &str) -> anyhow::Result<FileIndex> {
        check_commit(commit)?;
        fetch_missing(git_dir, commit)?;
        let tree = Command::new("git")
            .arg("-C")
            .arg(git_dir)
            .args(["ls-tree", "-r", "-z", commit])
            .output()
            .context("running git ls-tree")?;
        if !tree.status.success() {
            bail!(
                "git ls-tree failed: {}",
                String::from_utf8_lossy(&tree.stderr).trim()
            );
        }
        // `<mode> blob <oid>\t<path>`, NUL-terminated.
        let mut blobs: Vec<(String, String)> = Vec::new();
        for entry in tree.stdout.split(|&b| b == 0).filter(|e| !e.is_empty()) {
            let entry = String::from_utf8_lossy(entry);
            let Some((meta, path)) = entry.split_once('\t') else {
                continue;
            };
            let mut meta = meta.split(' ');
            let (Some(mode), Some(kind), Some(oid)) = (meta.next(), meta.next(), meta.next())
            else {
                continue;
            };
            if kind == "blob" && mode != "120000" {
                blobs.push((oid.to_owned(), path.to_owned()));
            }
        }
        let texts = cat_blobs(git_dir, blobs.iter().map(|(oid, _)| oid.as_str()))?;
        let mut index = FileIndex {
            commit: commit.to_owned(),
            paths: Vec::new(),
            lengths: Vec::new(),
            average: 0.0,
            postings: HashMap::new(),
        };
        for ((_, path), bytes) in blobs.into_iter().zip(texts) {
            if bytes[..bytes.len().min(SNIFF)].contains(&0) {
                continue;
            }
            index.add(path, &String::from_utf8_lossy(&bytes));
        }
        let total: u64 = index.lengths.iter().map(|&l| u64::from(l)).sum();
        index.average = total as f64 / index.lengths.len().max(1) as f64;
        Ok(index)
    }

    fn add(&mut self, path: String, text: &str) {
        let doc = self.paths.len() as u32;
        let mut counts: HashMap<String, u32> = HashMap::new();
        let mut length = 0;
        for token in tokens(&path).chain(tokens(text)) {
            *counts.entry(token).or_default() += 1;
            length += 1;
        }
        for (term, tf) in counts {
            self.postings.entry(term).or_default().push((doc, tf));
        }
        self.paths.push(path);
        self.lengths.push(length);
    }

    /// The files that hold any of the query's words, best first and at most
    /// `depth`, each cited as `bm25files@<commit>:<path>#L1`. Each distinct
    /// word counts once; ties go to the path.
    pub fn rank(&self, text: &str, depth: u32) -> Vec<String> {
        let n = self.paths.len() as f64;
        let mut scores: HashMap<u32, f64> = HashMap::new();
        let mut seen = Vec::new();
        for term in tokens(text) {
            if seen.contains(&term) {
                continue;
            }
            let Some(postings) = self.postings.get(&term) else {
                seen.push(term);
                continue;
            };
            let df = postings.len() as f64;
            // Lucene's IDF, never negative.
            let idf = (1.0 + (n - df + 0.5) / (df + 0.5)).ln();
            for &(doc, tf) in postings {
                let tf = f64::from(tf);
                let norm = 1.0 - B + B * f64::from(self.lengths[doc as usize]) / self.average;
                *scores.entry(doc).or_default() += idf * tf * (K1 + 1.0) / (tf + K1 * norm);
            }
            seen.push(term);
        }
        let mut ranked: Vec<(u32, f64)> = scores.into_iter().collect();
        ranked.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| self.paths[a.0 as usize].cmp(&self.paths[b.0 as usize]))
        });
        ranked
            .into_iter()
            .take(depth as usize)
            .map(|(doc, _)| format!("bm25files@{}:{}#L1", self.commit, self.paths[doc as usize]))
            .collect()
    }
}

/// The contents of each blob in `oids`, in order, through one
/// `git cat-file --batch`.
fn cat_blobs<'a>(
    git_dir: &Path,
    oids: impl Iterator<Item = &'a str>,
) -> anyhow::Result<Vec<Vec<u8>>> {
    let input: String = oids.map(|oid| format!("{oid}\n")).collect();
    let count = input.lines().count();
    let mut child = Command::new("git")
        .arg("-C")
        .arg(git_dir)
        .args(["cat-file", "--batch"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("running git cat-file")?;
    let mut stdin = child.stdin.take().context("git cat-file's stdin")?;
    // Written from another thread, so a full stdout pipe can't stall both.
    let writer = std::thread::spawn(move || stdin.write_all(input.as_bytes()));
    let mut out = BufReader::new(child.stdout.take().context("git cat-file's stdout")?);
    let mut blobs = Vec::with_capacity(count);
    let mut header = String::new();
    for _ in 0..count {
        header.clear();
        out.read_line(&mut header)?;
        // `<oid> blob <size>`, or `<oid> missing`.
        let size: usize = match header.trim_end().rsplit_once(' ') {
            Some((_, size)) if header.contains(" blob ") => size.parse()?,
            _ => bail!("git cat-file: {}", header.trim()),
        };
        let mut blob = vec![0; size + 1];
        out.read_exact(&mut blob)?;
        blob.pop(); // the newline after each object
        blobs.push(blob);
    }
    writer
        .join()
        .map_err(|_| anyhow::anyhow!("writing to git cat-file panicked"))??;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!(
            "git cat-file failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    Ok(blobs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn git(dir: &Path, args: &[&str]) -> String {
        let output = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args([
                "-c",
                "user.name=bench",
                "-c",
                "user.email=bench@example.com",
            ])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .output()
            .unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
        String::from_utf8(output.stdout).unwrap()
    }

    #[test]
    fn words_split_as_unicode61_does() {
        let words: Vec<String> = tokens("refresh_token = RefreshToken(ç, 42)").collect();
        assert_eq!(words, ["refresh", "token", "refreshtoken", "c", "42"]);
        // `remove_diacritics`, codecite's default, folds accents away.
        let words: Vec<String> = tokens("Façade Über naïve").collect();
        assert_eq!(words, ["facade", "uber", "naive"]);
    }

    /// A repository of three files, its commit, and a partial clone of it
    /// with none of their blobs.
    fn partial_clone(root: &Path) -> (std::path::PathBuf, String) {
        let source = root.join("source");
        std::fs::create_dir(&source).unwrap();
        git(&source, &["init", "-q"]);
        for (name, text) in [
            ("a.py", "refresh token\n"),
            ("b.py", "rotate\n"),
            ("c.md", "docs\n"),
        ] {
            std::fs::write(source.join(name), text).unwrap();
        }
        git(&source, &["add", "."]);
        git(&source, &["commit", "-q", "-m", "one"]);
        git(&source, &["config", "uploadpack.allowFilter", "true"]);
        git(
            &source,
            &["config", "uploadpack.allowAnySHA1InWant", "true"],
        );
        let commit = git(&source, &["rev-parse", "HEAD"]).trim().to_owned();
        let url = format!("file://{}", source.display());
        git(
            root,
            &[
                "clone",
                "-q",
                "--filter=blob:none",
                "--no-checkout",
                &url,
                "clone",
            ],
        );
        (root.join("clone"), commit)
    }

    #[test]
    fn a_partial_clone_fetches_its_missing_blobs_in_one_go() {
        let dir = tempfile::tempdir().unwrap();
        let (clone, commit) = partial_clone(dir.path());
        assert_eq!(fetch_missing(&clone, &commit).unwrap(), 3);
        assert_eq!(
            fetch_missing(&clone, &commit).unwrap(),
            0,
            "all present now"
        );
        let index = FileIndex::build(&clone, &commit).unwrap();
        assert_eq!(index.paths.len(), 3);
        assert_eq!(
            index.rank("refresh", 10),
            [format!("bm25files@{commit}:a.py#L1")]
        );
    }

    #[test]
    fn files_rank_by_bm25_over_path_and_text() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        git(root, &["init", "-q"]);
        std::fs::create_dir(root.join("src")).unwrap();
        std::fs::write(
            root.join("src/refresh.py"),
            "def rotate(token):\n    pass\n",
        )
        .unwrap();
        std::fs::write(
            root.join("b.py"),
            "token token token\n".repeat(3) + &"other words here\n".repeat(20),
        )
        .unwrap();
        std::fs::write(root.join("c.py"), "nothing to see\n").unwrap();
        std::fs::write(root.join("blob.bin"), b"refresh\0token").unwrap();
        git(root, &["add", "."]);
        git(root, &["commit", "-q", "-m", "one"]);
        let commit = git(root, &["rev-parse", "HEAD"]).trim().to_owned();

        let index = FileIndex::build(root, &commit).unwrap();
        assert_eq!(index.paths.len(), 3, "the binary is skipped");
        let ranked = index.rank("Refresh the token", 10);
        // The short file holding both words, one of them in its path, beats
        // the long one that repeats one; c.py holds neither and is left out.
        assert_eq!(
            ranked,
            [
                format!("bm25files@{commit}:src/refresh.py#L1"),
                format!("bm25files@{commit}:b.py#L1"),
            ]
        );
        assert_eq!(index.rank("Refresh the token", 1).len(), 1);
        assert!(index.rank("absent", 10).is_empty());
        assert!(FileIndex::build(root, "--output=x").is_err());
    }
}
