//! Indexing the git work tree you are in, without a manifest: finds the
//! tree's root, reads its optional `.codecite.toml`, and builds a
//! one-source [`Manifest`](crate::Manifest) for [`index_corpus`](crate::index_corpus).

use std::path::{Path, PathBuf};

use crate::WalkError;
use crate::walk::git;

/// Why the current directory can't be indexed without a manifest.
#[derive(Debug, thiserror::Error)]
pub enum RepoError {
    /// The directory is not inside a git repository at all.
    #[error(
        "{path}: not inside a git work tree: run `codecite index` inside a repository, or name a corpus (`codecite index <corpus>`) to read its manifest"
    )]
    NotARepository {
        /// The directory `codecite index` ran in.
        path: PathBuf,
    },

    /// The directory is in a repository with no work tree: a bare
    /// repository, or inside a `.git` directory.
    #[error(
        "{path} has no work tree (a bare repository or a .git directory): run `codecite index` in a checkout"
    )]
    NoWorkTree {
        /// The directory `codecite index` ran in.
        path: PathBuf,
    },

    /// Running git failed for another reason.
    #[error(transparent)]
    Walk(#[from] WalkError),
}

/// The canonical root of the git work tree holding `dir`.
///
/// A linked worktree and a submodule each have their own root, so indexing
/// inside one indexes that tree, never the checkout it hangs off.
pub fn work_tree_root(dir: &Path) -> Result<PathBuf, RepoError> {
    let dir = git::canonical(dir)?;
    let flags = match git::run(
        &dir,
        &["rev-parse", "--is-bare-repository", "--is-inside-git-dir"],
    ) {
        Ok(out) => out,
        Err(WalkError::Git { stderr, .. }) if stderr.contains("not a git repository") => {
            return Err(RepoError::NotARepository { path: dir });
        }
        Err(e) => return Err(e.into()),
    };
    if String::from_utf8_lossy(&flags)
        .lines()
        .any(|line| line.trim() == "true")
    {
        return Err(RepoError::NoWorkTree { path: dir });
    }
    let top = git::run(&dir, &["rev-parse", "--show-toplevel"])?;
    let top = PathBuf::from(String::from_utf8_lossy(&top).trim_end());
    Ok(git::canonical(&top)?)
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::process::Command;

    use super::*;
    use crate::test_repo::Repo;

    fn committed() -> Repo {
        let repo = Repo::new();
        repo.write("src/lib.rs", "pub fn one() {}\n");
        repo.commit_all(&["."]);
        repo
    }

    fn canon(path: &Path) -> PathBuf {
        fs::canonicalize(path).unwrap()
    }

    #[test]
    fn a_subdirectory_finds_the_root() {
        let repo = committed();
        let root = work_tree_root(&repo.path().join("src")).unwrap();
        assert_eq!(root, canon(repo.path()));
    }

    #[test]
    fn a_linked_worktree_is_its_own_root() {
        let repo = committed();
        let parent = tempfile::tempdir().unwrap();
        let linked = parent.path().join("linked");
        repo.git(&["worktree", "add", "-q", linked.to_str().unwrap()]);
        assert!(linked.join(".git").is_file());
        let root = work_tree_root(&linked.join("src")).unwrap();
        assert_eq!(root, canon(&linked));
    }

    #[test]
    fn a_submodule_is_its_own_root() {
        let inner = committed();
        let outer = committed();
        outer.git(&[
            "-c",
            "protocol.file.allow=always",
            "submodule",
            "add",
            "-q",
            inner.path().to_str().unwrap(),
            "vendor/inner",
        ]);
        let sub = outer.path().join("vendor/inner");
        let root = work_tree_root(&sub.join("src")).unwrap();
        assert_eq!(root, canon(&sub));
    }

    #[test]
    fn a_bare_repository_has_no_work_tree() {
        let dir = tempfile::tempdir().unwrap();
        let status = Command::new("git")
            .args(["init", "-q", "--bare"])
            .arg(dir.path())
            .status()
            .unwrap();
        assert!(status.success());
        let err = work_tree_root(dir.path()).unwrap_err();
        assert!(matches!(err, RepoError::NoWorkTree { .. }), "{err}");
        assert!(err.to_string().contains("has no work tree"), "{err}");
    }

    #[test]
    fn a_git_directory_has_no_work_tree() {
        let repo = committed();
        let err = work_tree_root(&repo.path().join(".git/refs")).unwrap_err();
        assert!(matches!(err, RepoError::NoWorkTree { .. }), "{err}");
    }

    #[test]
    fn a_plain_directory_is_not_a_repository() {
        let dir = tempfile::tempdir().unwrap();
        let err = work_tree_root(dir.path()).unwrap_err();
        assert!(matches!(err, RepoError::NotARepository { .. }), "{err}");
        assert!(err.to_string().contains("codecite index <corpus>"), "{err}");
    }
}
