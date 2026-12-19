//! `rg` as grep's prefilter on an unchanged local checkout (#462).
//!
//! For each local source with a freshness record, `rg --files-with-matches`
//! runs on its checkout while the source's change check
//! ([`Snapshot::check`]) runs on a thread of its own. A source the check
//! calls unchanged has, file for file, the text the index stored, so a file
//! rg doesn't list holds no matching line and grep can skip it. Grep still
//! answers from the stored text, with its own matcher: rg only decides what
//! to skip. A source that changed, or whose rg failed, is scanned whole.
//!
//! That is only right if rg lists every file whose stored text has a
//! matching line, so rg runs with nothing of its own that could hide one:
//! no config file, no ignore rules (the index decides the scope), no
//! binary detection and no BOM sniffing. Grep drops a `\r` before each
//! line break, and rg can't be made to agree on every pattern (its CRLF
//! mode also changes what `.` and a class match on a lone `\r`), so rg also
//! lists every file holding a `\r`, which is then never skipped: in a file
//! with none, rg's lines are grep's lines exactly. A pattern a whole-file
//! searcher reads differently from grep's line at a time is never
//! prefiltered. `tests::rg_lists_every_file_the_stored_scan_matches`
//! checks the superset on every pattern and text shape that tells them
//! apart.
//!
//! The scan never waits for rg: it starts at once and applies the filter
//! from the document it reaches when rg and the check are both back. A grep
//! that fills its limit first drops the [`Pending`], which kills rg.

use std::collections::{HashMap, HashSet};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};

use crate::freshness::Snapshot;

/// What rg found for every unchanged local source it covers: the paths, from
/// each source's root, of the files that hold a match.
#[derive(Debug, Default)]
pub(super) struct Prefilter {
    listed: HashMap<i64, HashSet<String>>,
}

impl Prefilter {
    /// Whether grep may skip `path` of source `source_id`: rg covered the
    /// source and didn't list the file.
    pub(super) fn skips(&self, source_id: i64, path: &str) -> bool {
        self.listed
            .get(&source_id)
            .is_some_and(|listed| !listed.contains(path))
    }

    /// Whether rg covered any source.
    pub(super) fn covers_any(&self) -> bool {
        !self.listed.is_empty()
    }
}

/// A local source as the prefilter needs it, read before the thread starts.
pub(super) struct LocalSource {
    pub(super) id: i64,
    pub(super) root: PathBuf,
    pub(super) head: String,
    pub(super) files: Vec<u8>,
    pub(super) dirs: Vec<u8>,
    pub(super) untracked: Vec<u8>,
    pub(super) git_state: String,
}

/// The query as rg takes it.
pub(super) struct RgQuery<'a> {
    pub(super) pattern: &'a str,
    pub(super) fixed: bool,
    pub(super) ignore_case: bool,
}

/// A prefilter on its way: rg running for each source, and a thread
/// checking the sources. Dropping it kills every rg still running.
pub(super) struct Pending {
    ready: mpsc::Receiver<Prefilter>,
    children: Arc<Mutex<Vec<Child>>>,
}

impl Pending {
    /// The prefilter, if rg and the check are both back.
    pub(super) fn try_take(&self) -> Option<Prefilter> {
        self.ready.try_recv().ok()
    }

    /// The prefilter, waiting for it; `None` if the thread gave up.
    #[cfg(test)]
    pub(super) fn wait(&self) -> Option<Prefilter> {
        self.ready.recv().ok()
    }
}

impl Drop for Pending {
    fn drop(&mut self) {
        let mut children = self.children.lock().unwrap_or_else(|p| p.into_inner());
        for child in children.iter_mut() {
            // Already exited is fine; either way it is reaped.
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// Whether a pattern can be prefiltered: one rg reads as grep does, line by
/// line. `\A`, `\z` and the flags that change what `^`, `$` and `.` mean
/// read differently over a whole file.
pub(super) fn prefilterable(query: &RgQuery<'_>) -> bool {
    query.fixed
        || !["\\A", "\\z", "(?-m", "(?s", "(?R", "(?-R"]
            .iter()
            .any(|token| query.pattern.contains(token))
}

/// Starts rg on every source and the thread that checks them, or returns
/// `None` when there is nothing to prefilter.
pub(super) fn start(
    rg: &Path,
    query: &RgQuery<'_>,
    corpus: &Path,
    sources: Vec<LocalSource>,
) -> Option<Pending> {
    if sources.is_empty() || !prefilterable(query) {
        return None;
    }
    let children = Arc::new(Mutex::new(Vec::new()));
    let mut running = Vec::new();
    for source in sources {
        // A source rg can't start on is scanned whole.
        let Ok(mut child) = command(rg, query, &source.root).spawn() else {
            continue;
        };
        let Some(stdout) = child.stdout.take() else {
            let _ = child.kill();
            let _ = child.wait();
            continue;
        };
        let mut guard = children.lock().unwrap_or_else(|p| p.into_inner());
        running.push((guard.len(), stdout, source));
        guard.push(child);
    }
    if running.is_empty() {
        return None;
    }
    let (tx, ready) = mpsc::channel();
    let corpus = corpus.to_path_buf();
    let shared = Arc::clone(&children);
    std::thread::spawn(move || {
        let mut prefilter = Prefilter::default();
        for (slot, mut stdout, source) in running {
            if !unchanged(&corpus, &source) {
                continue;
            }
            let mut out = Vec::new();
            if stdout.read_to_end(&mut out).is_err() {
                continue;
            }
            // rg exits 0 when it listed a file and 1 when none matched;
            // anything else (an error, or killed) leaves the source whole.
            let status = {
                let mut guard = shared.lock().unwrap_or_else(|p| p.into_inner());
                guard[slot].wait()
            };
            if !status.is_ok_and(|s| matches!(s.code(), Some(0 | 1))) {
                continue;
            }
            prefilter.listed.insert(source.id, listed_paths(&out));
        }
        // The grep may be done already; then nobody is listening.
        let _ = tx.send(prefilter);
    });
    Some(Pending { ready, children })
}

/// rg as the prefilter runs it, at `root`.
fn command(rg: &Path, query: &RgQuery<'_>, root: &Path) -> Command {
    let mut cmd = Command::new(rg);
    cmd.current_dir(root)
        .args([
            "--files-with-matches",
            "--null",
            "--no-messages",
            "--no-config",
            "--no-ignore",
            "--hidden",
            "--text",
            "--encoding=none",
            "--glob=!.git",
        ])
        .env_remove("RIPGREP_CONFIG_PATH")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    if query.fixed {
        cmd.arg("--fixed-strings");
    }
    if query.ignore_case {
        cmd.arg("--ignore-case");
    } else {
        cmd.arg("--case-sensitive");
    }
    // A second pattern, a literal carriage return, lists every file whose
    // lines grep reads differently from rg: those are never skipped.
    cmd.arg("--regexp")
        .arg(query.pattern)
        .arg("--regexp")
        .arg("\r")
        .arg("--")
        .arg(".");
    cmd
}

/// Whether the source's checkout is unchanged since its index run. Anything
/// that keeps the check from saying so (a record that doesn't decode, a
/// checkout it can't read) counts as changed.
fn unchanged(corpus: &Path, source: &LocalSource) -> bool {
    let Ok(snapshot) = Snapshot::decode(
        corpus,
        source.head.clone(),
        &source.files,
        &source.dirs,
        &source.untracked,
        source.git_state.clone(),
    ) else {
        return false;
    };
    matches!(snapshot.check(&source.root), Ok(None))
}

/// The paths in rg's `--null` list, without the `./` it puts before each.
fn listed_paths(out: &[u8]) -> HashSet<String> {
    out.split(|&b| b == 0)
        .filter(|path| !path.is_empty())
        .filter_map(|path| std::str::from_utf8(path).ok())
        .map(|path| path.strip_prefix("./").unwrap_or(path).to_owned())
        .collect()
}

/// `rg` on `PATH`, found once per process; `None` when there is none.
pub(super) fn rg_on_path() -> Option<&'static Path> {
    static RG: OnceLock<Option<PathBuf>> = OnceLock::new();
    RG.get_or_init(|| {
        let path = std::env::var_os("PATH")?;
        std::env::split_paths(&path)
            .map(|dir| dir.join("rg"))
            .find(|candidate| is_executable(candidate))
    })
    .as_deref()
}

fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        path.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::store::read::file_lines;

    /// rg for a test, or `None` (and a note) when it isn't installed.
    pub(crate) fn rg() -> Option<&'static Path> {
        let rg = rg_on_path();
        if rg.is_none() {
            eprintln!("rg is not on PATH: skipping the prefilter half of this test");
        }
        rg
    }

    #[test]
    fn skips_only_unlisted_files_of_covered_sources() {
        let mut prefilter = Prefilter::default();
        prefilter
            .listed
            .insert(1, HashSet::from(["src/a.rs".to_owned()]));
        assert!(!prefilter.skips(1, "src/a.rs"));
        assert!(prefilter.skips(1, "src/b.rs"));
        assert!(!prefilter.skips(2, "src/b.rs"));
        assert!(prefilter.covers_any());
        assert!(!Prefilter::default().covers_any());
    }

    #[test]
    fn whole_file_patterns_are_never_prefiltered() {
        let q = |pattern, fixed| RgQuery {
            pattern,
            fixed,
            ignore_case: false,
        };
        for pattern in [r"\Afn", r"x\z", "(?-m)^x", "(?s)a.b", "(?R)x$"] {
            assert!(!prefilterable(&q(pattern, false)), "{pattern}");
        }
        assert!(prefilterable(&q(r"\Afn", true)));
        assert!(prefilterable(&q(r"^fn \w+$", false)));
    }

    #[test]
    fn listed_paths_drop_rg_prefix() {
        let paths = listed_paths(b"./src/a.rs\0./b c.md\0");
        assert_eq!(
            paths,
            HashSet::from(["src/a.rs".to_owned(), "b c.md".to_owned()])
        );
    }

    /// Every text of up to `len` characters from `alphabet`.
    fn texts(alphabet: &[&str], len: usize) -> Vec<String> {
        let mut out = vec![String::new()];
        let mut level = vec![String::new()];
        for _ in 0..len {
            level = level
                .iter()
                .flat_map(|t| alphabet.iter().map(move |c| format!("{t}{c}")))
                .collect();
            out.extend(level.iter().cloned());
        }
        out
    }

    /// The superset rg's list must be: on every pattern and text shape that
    /// tells a whole-file searcher from grep's line at a time, each file
    /// whose text grep's own matcher finds a line in is one rg lists.
    #[test]
    fn rg_lists_every_file_the_stored_scan_matches() {
        let Some(rg) = rg() else { return };
        let dir = tempfile::tempdir().unwrap();
        let mut corpus = texts(&["x", "\r", "\n", " ", "é"], 4);
        corpus.extend(
            [
                "\u{feff}x\n",
                "\u{feff}\n",
                "fn validate() {}\r\n",
                "a\0b\nx\n",
                "MAÑANA\n",
                "Straße\r\n",
                "x\r\r\n",
                "tab\tx\n",
            ]
            .map(str::to_owned),
        );
        let files: Vec<(String, String)> = corpus
            .into_iter()
            .enumerate()
            .map(|(i, text)| (format!("f{i:04}.txt"), text))
            .collect();
        for (name, text) in &files {
            std::fs::write(dir.path().join(name), text).unwrap();
        }
        let patterns = [
            ("x", false, false),
            ("^x", false, false),
            ("x$", false, false),
            ("^$", false, false),
            ("^ *$", false, false),
            (r"x\s*$", false, false),
            (r"\s$", false, false),
            (r"\bx\b", false, false),
            (r"\Bx", false, false),
            (".", false, false),
            ("^.$", false, false),
            ("[[:cntrl:]]", false, false),
            (r"\x0D", false, false),
            ("é", false, false),
            ("É", false, true),
            ("mañana", false, true),
            ("STRASSE", false, true),
            ("\u{feff}", false, false),
            ("^\u{feff}", false, false),
            (r"\p{Cf}", false, false),
            ("x x", true, false),
            ("é ", true, false),
            ("a.b", true, false),
            ("^x", true, false),
            (r"\Ax", true, false),
            ("\t", false, false),
            ("b$", false, false),
        ];
        let mut missed = Vec::new();
        for (pattern, fixed, ignore_case) in patterns {
            let query = RgQuery {
                pattern,
                fixed,
                ignore_case,
            };
            assert!(prefilterable(&query));
            let out = command(rg, &query, dir.path()).output().unwrap();
            // rg refusing a pattern is safe: the source is scanned whole.
            if !matches!(out.status.code(), Some(0 | 1)) {
                continue;
            }
            let listed = listed_paths(&out.stdout);
            let source = if fixed {
                regex::escape(pattern)
            } else {
                pattern.to_owned()
            };
            let re = regex::RegexBuilder::new(&source)
                .case_insensitive(ignore_case)
                .build()
                .unwrap();
            for (name, text) in &files {
                let matched = file_lines(text).into_iter().any(|line| re.is_match(line));
                if matched && !listed.contains(name) {
                    missed.push(format!(
                        "{pattern:?} (fixed {fixed}, -i {ignore_case}): {text:?}"
                    ));
                }
            }
        }
        assert!(
            missed.is_empty(),
            "rg missed {} files:\n{}",
            missed.len(),
            missed.join("\n")
        );
    }
}
