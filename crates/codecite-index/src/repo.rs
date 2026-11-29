//! Indexing the git work tree you are in, without a manifest: finds the
//! tree's root, reads its optional `.codecite.toml`, and builds a
//! one-source [`Manifest`](crate::Manifest) for [`index_corpus`](crate::index_corpus).

use std::path::{Path, PathBuf};

use codecite_core::RoleGlobs;
use serde::Deserialize;

use crate::walk::git;
use crate::{MAX_MANIFEST_SIZE, WalkError};

/// The optional settings file at a work tree's root.
pub const CONFIG_FILE: &str = ".codecite.toml";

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

    /// `.codecite.toml` couldn't be read.
    #[error("reading {path}: {source}")]
    ConfigRead {
        /// The settings file.
        path: PathBuf,
        /// What the read reported.
        source: std::io::Error,
    },

    /// `.codecite.toml` is not a regular file (a directory, a FIFO).
    #[error("{path} is not a regular file")]
    ConfigNotFile {
        /// The settings file.
        path: PathBuf,
    },

    /// `.codecite.toml` is larger than any real one.
    #[error("{path} is larger than {MAX_MANIFEST_SIZE} bytes")]
    ConfigTooLarge {
        /// The settings file.
        path: PathBuf,
    },

    /// `.codecite.toml` is not valid TOML, or has a key codecite doesn't know.
    #[error("{path}: {message}")]
    Config {
        /// The settings file.
        path: PathBuf,
        /// What the parser reported.
        message: String,
    },

    /// `.codecite.toml` asks for a SCIP index, which a repository can't do.
    #[error(
        "{path}: `{key}` is not allowed here: SCIP indexers are turned on in per-user config, never by the repository being indexed"
    )]
    Scip {
        /// The settings file.
        path: PathBuf,
        /// The SCIP key it sets.
        key: &'static str,
    },

    /// A `[roles]` glob in `.codecite.toml` doesn't compile.
    #[error("{path}: bad `{role}` role glob: {message}")]
    RoleGlob {
        /// The settings file.
        path: PathBuf,
        /// The role whose glob is bad.
        role: &'static str,
        /// What the glob compiler reported.
        message: String,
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

/// The settings `.codecite.toml` may hold; every field is optional.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepoConfig {
    /// The corpus name; the root directory's name when absent.
    pub name: Option<String>,
    /// Globs of paths to index; empty means everything.
    #[serde(default)]
    pub include: Vec<String>,
    /// Globs of paths to skip.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// Globs that replace the path conventions for the test, example and
    /// docs roles; the default keeps them.
    #[serde(default)]
    pub roles: RoleGlobs,
}

impl RepoConfig {
    /// Reads `.codecite.toml` at `root`, returning the config and the
    /// file's text (`None` when there is no file, which gives the default).
    pub fn load(root: &Path) -> Result<(Self, Option<String>), RepoError> {
        use std::io::Read as _;

        let path = root.join(CONFIG_FILE);
        let read_err = |source| RepoError::ConfigRead {
            path: path.clone(),
            source,
        };
        let meta = match std::fs::metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Self::default(), None));
            }
            Err(e) => return Err(read_err(e)),
        };
        // Checked before opening, so a FIFO never blocks the open.
        if !meta.is_file() {
            return Err(RepoError::ConfigNotFile { path });
        }
        let mut text = String::new();
        std::fs::File::open(&path)
            .map_err(read_err)?
            .take(MAX_MANIFEST_SIZE + 1)
            .read_to_string(&mut text)
            .map_err(read_err)?;
        if text.len() as u64 > MAX_MANIFEST_SIZE {
            return Err(RepoError::ConfigTooLarge { path });
        }
        let config = Self::parse(&text).map_err(|e| match e {
            ParseError::Scip(key) => RepoError::Scip {
                path: path.clone(),
                key,
            },
            ParseError::Toml(message) => RepoError::Config {
                path: path.clone(),
                message,
            },
            ParseError::RoleGlob(role, message) => RepoError::RoleGlob {
                path: path.clone(),
                role,
                message,
            },
        })?;
        Ok((config, Some(text)))
    }

    fn parse(text: &str) -> Result<Self, ParseError> {
        // A SCIP key gets its own message rather than serde's generic
        // unknown-field one, so the user learns where the setting lives.
        let table: toml::Table =
            toml::from_str(text).map_err(|e| ParseError::Toml(e.to_string()))?;
        for key in ["scip", "scip_sha256"] {
            if table.contains_key(key) {
                return Err(ParseError::Scip(key));
            }
        }
        let config: Self = table
            .try_into()
            .map_err(|e: toml::de::Error| ParseError::Toml(e.to_string()))?;
        crate::manifest::check_roles(&config.roles)
            .map_err(|(role, message)| ParseError::RoleGlob(role, message))?;
        Ok(config)
    }
}

/// Why `.codecite.toml`'s text doesn't parse; [`RepoConfig::load`] adds
/// the path.
enum ParseError {
    Scip(&'static str),
    Toml(String),
    RoleGlob(&'static str, String),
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

    fn load_text(text: &str) -> Result<RepoConfig, RepoError> {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(CONFIG_FILE), text).unwrap();
        RepoConfig::load(dir.path()).map(|(config, _)| config)
    }

    #[test]
    fn no_config_file_is_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let (config, text) = RepoConfig::load(dir.path()).unwrap();
        assert_eq!(config, RepoConfig::default());
        assert!(config.roles.is_default());
        assert_eq!(text, None);
    }

    #[test]
    fn config_fields_are_read() {
        let text = "name = \"mine\"\ninclude = [\"src/**\"]\nexclude = [\"vendor/**\"]\n\n[roles]\ntest = [\"checks/**\"]\n";
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join(CONFIG_FILE), text).unwrap();
        let (config, read) = RepoConfig::load(dir.path()).unwrap();
        assert_eq!(config.name.as_deref(), Some("mine"));
        assert_eq!(config.include, ["src/**"]);
        assert_eq!(config.exclude, ["vendor/**"]);
        assert_eq!(config.roles.test, Some(vec!["checks/**".to_owned()]));
        assert_eq!(read.as_deref(), Some(text));
    }

    #[test]
    fn an_unknown_key_is_named() {
        let err = load_text("nmae = \"x\"\n").unwrap_err();
        assert!(matches!(err, RepoError::Config { .. }), "{err}");
        assert!(err.to_string().contains("unknown field `nmae`"), "{err}");
    }

    #[test]
    fn a_scip_key_points_at_per_user_config() {
        for text in ["scip = \"index.scip\"\n", "scip_sha256 = \"00\"\n"] {
            let err = load_text(text).unwrap_err();
            assert!(matches!(err, RepoError::Scip { .. }), "{err}");
            assert!(err.to_string().contains("per-user config"), "{err}");
        }
    }

    #[test]
    fn a_bad_role_glob_names_the_role() {
        let err = load_text("[roles]\nexample = [\"a[\"]\n").unwrap_err();
        assert!(
            matches!(
                err,
                RepoError::RoleGlob {
                    role: "example",
                    ..
                }
            ),
            "{err}"
        );
        assert!(err.to_string().contains("example"), "{err}");
    }

    #[test]
    fn a_config_directory_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join(CONFIG_FILE)).unwrap();
        let err = RepoConfig::load(dir.path()).unwrap_err();
        assert!(matches!(err, RepoError::ConfigNotFile { .. }), "{err}");
    }

    #[test]
    fn an_oversized_config_is_an_error() {
        let padding = "#".repeat(MAX_MANIFEST_SIZE as usize + 1);
        let err = load_text(&padding).unwrap_err();
        assert!(matches!(err, RepoError::ConfigTooLarge { .. }), "{err}");
    }
}
