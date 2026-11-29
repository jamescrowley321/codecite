//! Indexing the git work tree you are in, without a manifest: finds the
//! tree's root, reads its optional `.codecite.toml`, and builds a
//! one-source [`Manifest`](crate::Manifest) for [`index_corpus`](crate::index_corpus).

use std::path::{Path, PathBuf};

use codecite_core::{DEFAULT_MAX_AGE_DAYS, RoleGlobs, is_corpus_name};
use serde::Deserialize;
use sha2::{Digest, Sha256};

use crate::walk::git;
use crate::{LocalSource, MAX_MANIFEST_SIZE, Manifest, Source, WalkError};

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

    /// `.codecite.toml` is a symlink, which could point outside the tree.
    #[error("{path} is a symlink: a repository's settings file must be a regular file in it")]
    ConfigSymlink {
        /// The settings file.
        path: PathBuf,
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

    /// The work tree's directory name can't name a corpus.
    #[error(
        "{root}: the directory name `{name}` can't name a corpus (use only ASCII letters, digits, `-`, `_` and `.`, not starting with `.`): set `name` in {CONFIG_FILE}"
    )]
    DirName {
        /// The work tree's root.
        root: PathBuf,
        /// Its directory name.
        name: String,
    },

    /// `name` in `.codecite.toml` can't name a corpus.
    #[error(
        "{path}: `name = \"{name}\"` can't name a corpus: use only ASCII letters, digits, `-`, `_` and `.`, not starting with `.`"
    )]
    ConfigName {
        /// The settings file.
        path: PathBuf,
        /// The name it sets.
        name: String,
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

/// A corpus defined by a git work tree rather than a manifest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RepoCorpus {
    /// The work tree's canonical root.
    pub root: PathBuf,
    /// The `.codecite.toml` read, if there was one.
    pub config_path: Option<PathBuf>,
    /// The one-source manifest [`index_corpus`](crate::index_corpus) indexes.
    pub manifest: Manifest,
}

impl RepoCorpus {
    /// Finds the work tree holding `dir`, reads its `.codecite.toml`, and
    /// builds a manifest with one local source: the whole tree, named after
    /// the corpus, with no license, no class and no SCIP index.
    ///
    /// The corpus is named by `name` in `.codecite.toml`, or else by the
    /// root directory's name; either must be a valid corpus name.
    pub fn discover(dir: &Path) -> Result<Self, RepoError> {
        let root = work_tree_root(dir)?;
        let (config, text) = RepoConfig::load(&root)?;
        let config_path = text.is_some().then(|| root.join(CONFIG_FILE));
        let name = match config.name {
            Some(name) if is_corpus_name(&name) => name,
            Some(name) => {
                return Err(RepoError::ConfigName {
                    path: root.join(CONFIG_FILE),
                    name,
                });
            }
            None => {
                let name = root
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if !is_corpus_name(&name) {
                    return Err(RepoError::DirName { root, name });
                }
                name
            }
        };
        let manifest = Manifest {
            name: name.clone(),
            max_age_days: DEFAULT_MAX_AGE_DAYS,
            sources: vec![Source::Local(LocalSource {
                name: Some(name),
                path: root.clone(),
                license: None,
                license_class: None,
                include: config.include,
                exclude: config.exclude,
                scip: None,
                scip_sha256: None,
                roles: config.roles,
                include_generated: config.include_generated,
            })],
            sha256: crate::fetch::hex(&Sha256::digest(text.unwrap_or_default())),
        };
        Ok(RepoCorpus {
            root,
            config_path,
            manifest,
        })
    }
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
    /// Index lockfiles, minified files and files `.gitattributes` marks
    /// generated or vendored, which are skipped by default.
    #[serde(default)]
    pub include_generated: bool,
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
        // `symlink_metadata` doesn't follow a link: a cloned repository's
        // `.codecite.toml` must not make codecite read a file outside it.
        let meta = match std::fs::symlink_metadata(&path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                return Ok((Self::default(), None));
            }
            Err(e) => return Err(read_err(e)),
        };
        if meta.file_type().is_symlink() {
            return Err(RepoError::ConfigSymlink { path });
        }
        // Checked before opening, so a FIFO never blocks the open.
        if !meta.is_file() {
            return Err(RepoError::ConfigNotFile { path });
        }
        let file = std::fs::File::open(&path).map_err(read_err)?;
        // The path could have been swapped for a link between the check
        // and the open; the file opened must be the one checked.
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            let opened = file.metadata().map_err(read_err)?;
            if (opened.dev(), opened.ino()) != (meta.dev(), meta.ino()) {
                return Err(RepoError::ConfigSymlink { path });
            }
        }
        let mut text = String::new();
        file.take(MAX_MANIFEST_SIZE + 1)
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
        let table: toml::Table = toml::from_str(text).map_err(|e| toml_error(text, &e))?;
        for key in ["scip", "scip_sha256"] {
            if table.contains_key(key) {
                return Err(ParseError::Scip(key));
            }
        }
        let config: Self = table
            .try_into()
            .map_err(|e: toml::de::Error| toml_error(text, &e))?;
        crate::manifest::check_roles(&config.roles)
            .map_err(|(role, message)| ParseError::RoleGlob(role, message))?;
        Ok(config)
    }
}

/// A TOML error as its message and position only: toml's own `Display`
/// quotes the offending line, and the file's text is not ours to print.
fn toml_error(text: &str, e: &toml::de::Error) -> ParseError {
    let message = e.message().trim_end();
    ParseError::Toml(match e.span() {
        Some(span) => {
            let before = &text[..span.start.min(text.len())];
            let line = before.matches('\n').count() + 1;
            let column = before.len() - before.rfind('\n').map_or(0, |i| i + 1) + 1;
            format!("line {line}, column {column}: {message}")
        }
        None => message.to_owned(),
    })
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

    #[cfg(unix)]
    #[test]
    fn a_symlinked_config_is_refused_unread() {
        let outside = tempfile::tempdir().unwrap();
        let secret = outside.path().join("credentials");
        fs::write(&secret, "token = sk-do-not-print\n").unwrap();
        let dir = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(&secret, dir.path().join(CONFIG_FILE)).unwrap();
        let err = RepoConfig::load(dir.path()).unwrap_err();
        assert!(matches!(err, RepoError::ConfigSymlink { .. }), "{err}");
        assert!(!err.to_string().contains("sk-do-not-print"), "{err}");
    }

    #[test]
    fn a_parse_error_names_the_line_not_the_text() {
        let err = load_text("name = \"ok\"\nsecret = sk-do-not-print\n").unwrap_err();
        assert!(matches!(err, RepoError::Config { .. }), "{err}");
        let message = err.to_string();
        assert!(!message.contains("sk-do-not-print"), "{message}");
        assert!(message.contains("line 2, column"), "{message}");
    }

    fn named(prefix: &str) -> Repo {
        let repo = Repo::named(prefix);
        repo.write("src/lib.rs", "pub fn one() {}\n");
        repo.commit_all(&["."]);
        repo
    }

    fn dir_name(path: &Path) -> String {
        canon(path)
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .to_owned()
    }

    #[test]
    fn discover_names_the_corpus_after_the_root() {
        let repo = named("mine");
        let corpus = RepoCorpus::discover(&repo.path().join("src")).unwrap();
        let name = dir_name(repo.path());
        assert!(name.starts_with("mine"), "{name}");
        assert_eq!(corpus.root, canon(repo.path()));
        assert_eq!(corpus.config_path, None);
        assert_eq!(corpus.manifest.name, name);
        assert_eq!(corpus.manifest.max_age_days, DEFAULT_MAX_AGE_DAYS);
        assert_eq!(
            corpus.manifest.sha256,
            crate::fetch::hex(&Sha256::digest(""))
        );
        assert_eq!(
            corpus.manifest.sources,
            [Source::Local(LocalSource {
                name: Some(name),
                path: canon(repo.path()),
                license: None,
                license_class: None,
                include: Vec::new(),
                exclude: Vec::new(),
                scip: None,
                scip_sha256: None,
                roles: RoleGlobs::default(),
                include_generated: false,
            })]
        );
    }

    #[test]
    fn discover_takes_the_config() {
        let repo = named("mine");
        let text = "name = \"other\"\ninclude = [\"src/**\"]\nexclude = [\"vendor/**\"]\n\n[roles]\ndocs = [\"notes/**\"]\n";
        repo.write(CONFIG_FILE, text);
        let corpus = RepoCorpus::discover(repo.path()).unwrap();
        assert_eq!(corpus.manifest.name, "other");
        assert_eq!(
            corpus.config_path,
            Some(canon(repo.path()).join(CONFIG_FILE))
        );
        assert_eq!(
            corpus.manifest.sha256,
            crate::fetch::hex(&Sha256::digest(text))
        );
        let [Source::Local(local)] = corpus.manifest.sources.as_slice() else {
            panic!("{:?}", corpus.manifest.sources);
        };
        assert_eq!(local.name.as_deref(), Some("other"));
        assert_eq!(local.include, ["src/**"]);
        assert_eq!(local.exclude, ["vendor/**"]);
        assert_eq!(local.roles.docs, Some(vec!["notes/**".to_owned()]));
    }

    #[test]
    fn an_unusable_directory_name_asks_for_a_config_name() {
        // `Repo::new` makes a `.tmp…` directory: hidden, so not a name.
        for repo in [named("has space"), Repo::new()] {
            let err = RepoCorpus::discover(repo.path()).unwrap_err();
            assert!(matches!(err, RepoError::DirName { .. }), "{err}");
            let msg = err.to_string();
            assert!(msg.contains(&dir_name(repo.path())), "{msg}");
            assert!(msg.contains("set `name` in .codecite.toml"), "{msg}");
        }
    }

    #[test]
    fn include_generated_reaches_the_local_source() {
        let generated =
            |repo: &Repo| match &RepoCorpus::discover(repo.path()).unwrap().manifest.sources[..] {
                [Source::Local(local)] => local.include_generated,
                other => panic!("{other:?}"),
            };
        let repo = named("mine");
        assert!(!generated(&repo));
        repo.write(CONFIG_FILE, "include_generated = true\n");
        assert!(generated(&repo));
    }

    #[test]
    fn a_config_name_must_be_a_corpus_name() {
        let repo = named("mine");
        repo.write(CONFIG_FILE, "name = \"../up\"\n");
        let err = RepoCorpus::discover(repo.path()).unwrap_err();
        assert!(matches!(err, RepoError::ConfigName { .. }), "{err}");
        assert!(err.to_string().contains("../up"), "{err}");
    }

    #[test]
    fn the_discovered_manifest_indexes_the_tree() {
        let repo = named("mine");
        let corpus = RepoCorpus::discover(repo.path()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("mine.db");
        let mut store = codecite_core::Store::open_read_write(&db).unwrap();
        let summary = crate::index_corpus(
            &mut store,
            &corpus.manifest,
            &crate::WalkOptions::default(),
            &crate::Fetcher::new(dir.path().join("cache")),
            &crate::Clones::new(dir.path().join("repos")),
            None,
        )
        .unwrap();
        assert_eq!(summary.written, 1, "{summary:?}");
        let conn = rusqlite::Connection::open(&db).unwrap();
        let (path, class): (String, Option<String>) = conn
            .query_row(
                "SELECT d.path, s.license_class FROM document d JOIN source s ON s.id = d.source_id",
                [],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!(path, "src/lib.rs");
        assert_eq!(class, None);
    }

    #[test]
    fn an_oversized_config_is_an_error() {
        let padding = "#".repeat(MAX_MANIFEST_SIZE as usize + 1);
        let err = load_text(&padding).unwrap_err();
        assert!(matches!(err, RepoError::ConfigTooLarge { .. }), "{err}");
    }
}
