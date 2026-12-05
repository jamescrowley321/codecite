//! The `git` commands the walk runs against a local checkout.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::WalkError;

/// Runs `git -C <root> <args>` and returns its stdout.
///
/// The command comes from [`codecite_core::git::command`], which keeps the
/// repository's config from running programs and git off the network; the
/// walk runs only commands that read the index, the object store and
/// directory listings, never `status` or `diff`.
pub(crate) fn run(root: &Path, args: &[&str]) -> Result<Vec<u8>, WalkError> {
    let output = codecite_core::git::command(root)
        .args(args)
        .output()
        .map_err(|source| WalkError::GitSpawn { source })?;
    if !output.status.success() {
        return Err(WalkError::Git {
            command: format!("git {}", args.join(" ")),
            stderr: String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        });
    }
    Ok(output.stdout)
}

/// Checks that `root` is the top of a git work tree with at least one commit
/// and returns HEAD's commit.
pub(super) fn head(root: &Path) -> Result<String, WalkError> {
    let root = canonical(root)?;
    let toplevel = match run(&root, &["rev-parse", "--show-toplevel"]) {
        Ok(out) => path_line(out),
        Err(WalkError::Git { .. }) => return Err(WalkError::NotAGitRepo { path: root }),
        Err(e) => return Err(e),
    };
    if canonical(&toplevel)? != root {
        return Err(WalkError::NotRepoRoot {
            path: root,
            toplevel,
        });
    }
    match run(
        &root,
        &["rev-parse", "--verify", "--quiet", "HEAD^{commit}"],
    ) {
        Ok(out) => Ok(String::from_utf8_lossy(&out).trim_end().to_owned()),
        Err(WalkError::Git { .. }) => Err(WalkError::NoHead { path: root }),
        Err(e) => Err(e),
    }
}

/// The path git printed as one line of output: only the newline git adds
/// is dropped, so a name ending in a space or tab keeps it, and on Unix
/// the bytes are taken as they are, so a name that isn't UTF-8 survives.
pub(crate) fn path_line(mut out: Vec<u8>) -> PathBuf {
    if out.last() == Some(&b'\n') {
        out.pop();
    }
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt as _;
        PathBuf::from(std::ffi::OsString::from_vec(out))
    }
    #[cfg(not(unix))]
    {
        PathBuf::from(String::from_utf8_lossy(&out).into_owned())
    }
}

/// `path` with symlinks resolved, so `/var/…` and `/private/var/…` compare equal.
pub(crate) fn canonical(path: &Path) -> Result<PathBuf, WalkError> {
    fs::canonicalize(path).map_err(|source| WalkError::Io {
        path: path.to_owned(),
        source,
    })
}

/// Tracked files plus untracked files git doesn't ignore, sorted, each once.
pub(super) fn files(root: &Path) -> Result<Vec<Result<String, String>>, WalkError> {
    let out = run(
        root,
        &[
            "ls-files",
            "-z",
            "--cached",
            "--others",
            "--exclude-standard",
        ],
    )?;
    let mut paths: Vec<_> = split_paths(&out).collect();
    paths.sort();
    // A file with a merge conflict is listed once per stage.
    paths.dedup();
    Ok(paths)
}

/// Untracked paths git ignores, sorted. A wholly ignored directory is one
/// entry ending in `/`.
pub(super) fn ignored(root: &Path) -> Result<Vec<Result<String, String>>, WalkError> {
    let out = run(
        root,
        &[
            "ls-files",
            "-z",
            "--others",
            "--ignored",
            "--exclude-standard",
            "--directory",
            "--no-empty-directory",
        ],
    )?;
    let mut paths: Vec<_> = split_paths(&out).collect();
    paths.sort();
    Ok(paths)
}

/// Each file in HEAD's tree with its blob id.
pub(super) fn head_blobs(root: &Path) -> Result<HashMap<String, String>, WalkError> {
    let out = run(root, &["ls-tree", "-r", "-z", "--full-tree", "HEAD"])?;
    // Each record is `<mode> <type> <id>\t<path>`.
    Ok(split_paths(&out)
        .filter_map(Result::ok)
        .filter_map(|record| {
            let (meta, path) = record.split_once('\t')?;
            let id = meta.rsplit(' ').next()?;
            Some((path.to_owned(), id.to_owned()))
        })
        .collect())
}

/// Each path staged in the index with its blob id. A path with a merge
/// conflict has no stage-0 entry, so it is absent.
pub(super) fn index_blobs(root: &Path) -> Result<HashMap<String, String>, WalkError> {
    let out = run(root, &["ls-files", "-z", "--stage"])?;
    // Each record is `<mode> <id> <stage>\t<path>`.
    Ok(split_paths(&out)
        .filter_map(Result::ok)
        .filter_map(|record| {
            let (meta, path) = record.split_once('\t')?;
            let mut fields = meta.split(' ');
            let id = fields.nth(1)?;
            (fields.next()? == "0").then(|| (path.to_owned(), id.to_owned()))
        })
        .collect())
}

/// How many paths go on one `hash-object` command line.
const HASH_BATCH: usize = 500;

/// The blob id of each work-tree file in `paths`, in order, hashed as stored
/// on disk (`--no-filters`, so no clean filter runs). Only these paths are
/// opened.
pub(super) fn hash_files(root: &Path, paths: &[&str]) -> Result<Vec<String>, WalkError> {
    let mut ids = Vec::with_capacity(paths.len());
    for batch in paths.chunks(HASH_BATCH) {
        let mut args = vec!["hash-object", "--no-filters", "--"];
        args.extend_from_slice(batch);
        let out = run(root, &args)?;
        ids.extend(String::from_utf8_lossy(&out).lines().map(str::to_owned));
    }
    Ok(ids)
}

/// What `.gitattributes` says about a file through GitHub Linguist's
/// attributes, which many repositories already set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Linguist {
    /// `linguist-generated` is set: skip it.
    Generated,
    /// `linguist-vendored` is set (and `linguist-generated` isn't): skip it.
    Vendored,
    /// One of them is explicitly unset or `false`: index it, and exempt it
    /// from the lockfile and minified rules.
    Exempt,
}

/// The attributes `git check-attr` is asked for, in this order.
const LINGUIST: [&str; 2] = ["linguist-generated", "linguist-vendored"];

/// The Linguist attribute of each path in `paths` that has one; a path
/// whose attributes are unspecified is absent. Batched like
/// [`hash_files`]; check-attr reads `.gitattributes` and never opens the
/// files themselves.
pub(super) fn attributes(
    root: &Path,
    paths: &[&str],
) -> Result<HashMap<String, Linguist>, WalkError> {
    let mut attrs = HashMap::new();
    for batch in paths.chunks(HASH_BATCH) {
        let mut args = vec!["check-attr", "-z"];
        args.extend_from_slice(&LINGUIST);
        args.push("--");
        args.extend_from_slice(batch);
        parse_attributes(&run(root, &args)?, &mut attrs);
    }
    Ok(attrs)
}

/// Parses `check-attr -z` output, records of `<path> NUL <attribute> NUL
/// <info> NUL`, into `attrs`. Each path's records arrive in one output.
fn parse_attributes(out: &[u8], attrs: &mut HashMap<String, Linguist>) {
    // Per path: [generated, vendored], each Some(true) for set or `true`,
    // Some(false) for unset or `false`, None otherwise.
    let mut raw: HashMap<&[u8], [Option<bool>; 2]> = HashMap::new();
    let mut fields = out.split(|&b| b == 0);
    while let (Some(path), Some(attr), Some(info)) = (fields.next(), fields.next(), fields.next()) {
        let Some(slot) = LINGUIST.iter().position(|name| name.as_bytes() == attr) else {
            continue;
        };
        let value = match info {
            b"set" | b"true" => Some(true),
            b"unset" | b"false" => Some(false),
            _ => None,
        };
        raw.entry(path).or_default()[slot] = value;
    }
    for (path, [generated, vendored]) in raw {
        let linguist = match (generated, vendored) {
            (Some(true), _) => Linguist::Generated,
            (_, Some(true)) => Linguist::Vendored,
            (Some(false), _) | (_, Some(false)) => Linguist::Exempt,
            (None, None) => continue,
        };
        // A path that isn't UTF-8 was already skipped by the walk.
        if let Ok(path) = std::str::from_utf8(path) {
            attrs.insert(path.to_owned(), linguist);
        }
    }
}

/// Splits NUL-separated `git -z` output into paths. A path that isn't UTF-8
/// is an `Err` holding its lossy spelling, for the skip report.
pub(super) fn split_paths(out: &[u8]) -> impl Iterator<Item = Result<String, String>> + '_ {
    out.split(|&b| b == 0)
        .filter(|path| !path.is_empty())
        .map(|path| {
            String::from_utf8(path.to_vec())
                .map_err(|e| String::from_utf8_lossy(e.as_bytes()).into_owned())
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_repo::Repo;

    #[test]
    fn path_line_drops_only_the_newline() {
        assert_eq!(
            path_line(b"/src/app \t\n".to_vec()),
            Path::new("/src/app \t")
        );
        assert_eq!(path_line(b"/src/app".to_vec()), Path::new("/src/app"));
    }

    #[cfg(unix)]
    #[test]
    fn path_line_keeps_bytes_that_are_not_utf8() {
        use std::os::unix::ffi::OsStrExt as _;
        let path = path_line(b"/src/a\xffb\n".to_vec());
        assert_eq!(path.as_os_str().as_bytes(), b"/src/a\xffb");
    }

    fn strings(paths: Vec<Result<String, String>>) -> Vec<String> {
        paths.into_iter().map(Result::unwrap).collect()
    }

    #[test]
    fn split_paths_reports_non_utf8_paths_lossily() {
        let out = b"a.rs\0dir/b \xff.rs\0\0";
        let paths: Vec<_> = split_paths(out).collect();
        assert_eq!(
            paths,
            [Ok("a.rs".to_owned()), Err("dir/b \u{fffd}.rs".to_owned())]
        );
    }

    #[test]
    fn parse_attributes_reads_nul_triples() {
        let out = b"a b.js\0linguist-generated\0set\0a b.js\0linguist-vendored\0unspecified\0\
                    new\nline.js\0linguist-generated\0unspecified\0new\nline.js\0linguist-vendored\0true\0\
                    Cargo.lock\0linguist-generated\0unset\0Cargo.lock\0linguist-vendored\0unspecified\0\
                    off.js\0linguist-generated\0false\0off.js\0linguist-vendored\0set\0\
                    plain.rs\0linguist-generated\0unspecified\0plain.rs\0linguist-vendored\0unspecified\0";
        let mut attrs = HashMap::new();
        parse_attributes(out, &mut attrs);
        assert_eq!(attrs["a b.js"], Linguist::Generated);
        assert_eq!(attrs["new\nline.js"], Linguist::Vendored);
        assert_eq!(attrs["Cargo.lock"], Linguist::Exempt);
        // Vendored wins over an explicit "not generated".
        assert_eq!(attrs["off.js"], Linguist::Vendored);
        assert!(!attrs.contains_key("plain.rs"), "{attrs:?}");
    }

    #[test]
    fn head_is_the_checked_out_commit() {
        let repo = Repo::new();
        repo.write("a.rs", "fn a() {}\n");
        repo.commit_all(&["a.rs"]);
        let head = head(repo.path()).unwrap();
        assert!(
            head.len() == 40 && head.bytes().all(|b| b.is_ascii_hexdigit()),
            "{head}"
        );
        let expected = run(repo.path(), &["rev-parse", "HEAD"]).unwrap();
        assert_eq!(head, String::from_utf8(expected).unwrap().trim_end());
    }

    #[test]
    fn head_errors() {
        let plain = tempfile::tempdir().unwrap();
        let err = head(plain.path()).unwrap_err();
        assert!(matches!(err, WalkError::NotAGitRepo { .. }), "{err:?}");

        let repo = Repo::new();
        let err = head(repo.path()).unwrap_err();
        assert!(matches!(err, WalkError::NoHead { .. }), "{err:?}");

        repo.write("src/a.rs", "a\n");
        repo.commit_all(&["src/a.rs"]);
        let err = head(&repo.path().join("src")).unwrap_err();
        assert!(matches!(err, WalkError::NotRepoRoot { .. }), "{err:?}");
        assert!(
            err.to_string().contains("not the top of its git work tree"),
            "{err}"
        );
    }

    #[test]
    fn files_include_tracked_files_that_match_gitignore() {
        let repo = Repo::new();
        repo.write(".gitignore", "target/\n*.log\n");
        repo.write("keep.log", "tracked on purpose\n");
        repo.write("a.rs", "a\n");
        repo.commit_all(&[".gitignore", "keep.log", "a.rs"]);
        repo.write("new.rs", "untracked\n");
        repo.write("debug.log", "ignored\n");
        repo.write("target/debug/app", "ignored\n");

        assert_eq!(
            strings(files(repo.path()).unwrap()),
            [".gitignore", "a.rs", "keep.log", "new.rs"]
        );
        assert_eq!(
            strings(ignored(repo.path()).unwrap()),
            ["debug.log", "target/"]
        );
    }

    #[test]
    fn blob_ids_from_head_the_index_and_the_work_tree() {
        let repo = Repo::new();
        repo.write("a.rs", "a\n");
        repo.write("dir/b.rs", "b\n");
        repo.commit_all(&["."]);
        repo.write("a.rs", "a2\n");
        repo.git(&["add", "a.rs"]);
        repo.write("a.rs", "a3\n");

        let head = head_blobs(repo.path()).unwrap();
        let index = index_blobs(repo.path()).unwrap();
        let work = hash_files(repo.path(), &["a.rs", "dir/b.rs"]).unwrap();
        let id = |rev: &str| {
            let out = run(repo.path(), &["rev-parse", rev]).unwrap();
            String::from_utf8(out).unwrap().trim_end().to_owned()
        };
        assert_eq!(head.len(), 2);
        assert_eq!(head["a.rs"], id("HEAD:a.rs"));
        assert_eq!(head["dir/b.rs"], id("HEAD:dir/b.rs"));
        assert_eq!(index["a.rs"], id(":a.rs"));
        assert_ne!(index["a.rs"], head["a.rs"]);
        assert_eq!(work.len(), 2);
        assert!(work[0] != index["a.rs"] && work[0] != head["a.rs"]);
        assert_eq!(work[1], head["dir/b.rs"]);
    }
}
