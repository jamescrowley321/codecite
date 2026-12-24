//! Indexing the git work tree you are in, without a manifest: finds the
//! tree's root, reads its optional `.codecite.toml`, and builds a
//! one-source [`Manifest`](crate::Manifest) for [`index_corpus`](crate::index_corpus).

use std::path::{Path, PathBuf};

use codecite_core::{DEFAULT_MAX_AGE_DAYS, Retrieval, RoleGlobs, escape_controls, is_corpus_name};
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
        "{}: not inside a git work tree: run `codecite index` inside a repository, or name a corpus (`codecite index <corpus>`) to read its manifest",
        shown(.path)
    )]
    NotARepository {
        /// The directory `codecite index` ran in.
        path: PathBuf,
    },

    /// The directory is in a repository with no work tree: a bare
    /// repository, or inside a `.git` directory.
    #[error(
        "{} has no work tree (a bare repository or a .git directory): run `codecite index` in a checkout",
        shown(.path)
    )]
    NoWorkTree {
        /// The directory `codecite index` ran in.
        path: PathBuf,
    },

    /// `.codecite.toml` couldn't be read.
    #[error("reading {}: {source}", shown(.path))]
    ConfigRead {
        /// The settings file.
        path: PathBuf,
        /// What the read reported.
        source: std::io::Error,
    },

    /// `.codecite.toml` is a symlink, which could point outside the tree.
    #[error(
        "{} is a symlink: a repository's settings file must be a regular file in it",
        shown(.path)
    )]
    ConfigSymlink {
        /// The settings file.
        path: PathBuf,
    },

    /// `.codecite.toml` is not a regular file (a directory, a FIFO).
    #[error("{} is not a regular file", shown(.path))]
    ConfigNotFile {
        /// The settings file.
        path: PathBuf,
    },

    /// `.codecite.toml` is larger than any real one.
    #[error("{} is larger than {MAX_MANIFEST_SIZE} bytes", shown(.path))]
    ConfigTooLarge {
        /// The settings file.
        path: PathBuf,
    },

    /// `.codecite.toml` is not valid TOML, or has a key codecite doesn't know.
    #[error("{}: {}", shown(.path), escape_controls(.message))]
    Config {
        /// The settings file.
        path: PathBuf,
        /// What the parser reported.
        message: String,
    },

    /// `.codecite.toml` asks for a SCIP index, which a repository can't do.
    #[error(
        "{}: `{key}` is not allowed here: SCIP indexers are turned on in per-user config, never by the repository being indexed",
        shown(.path)
    )]
    Scip {
        /// The settings file.
        path: PathBuf,
        /// The SCIP key it sets.
        key: &'static str,
    },

    /// A `[roles]` glob in `.codecite.toml` doesn't compile.
    #[error(
        "{}: bad `{role}` role glob: {}",
        shown(.path),
        escape_controls(.message)
    )]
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
        "{}: the directory name `{}` can't name a corpus (use only ASCII letters, digits, `-`, `_` and `.`, not starting with `.`): set `name` in {CONFIG_FILE}",
        shown(.root),
        escape_controls(.name)
    )]
    DirName {
        /// The work tree's root.
        root: PathBuf,
        /// Its directory name.
        name: String,
    },

    /// `name` in `.codecite.toml` can't name a corpus.
    #[error(
        "{}: `name = \"{}\"` can't name a corpus: use only ASCII letters, digits, `-`, `_` and `.`, not starting with `.`",
        shown(.path),
        escape_controls(.name)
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

/// A path for an error message, with the control and invisible characters
/// a repository's directory names could hold escaped.
fn shown(path: &Path) -> String {
    escape_controls(&path.display().to_string())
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
    let top = git::path_line(git::run(&dir, &["rev-parse", "--show-toplevel"])?);
    Ok(git::canonical(&top)?)
}

/// The main checkout of the repository whose linked worktree is at `root`,
/// or `None` when `root` is the main checkout itself, or the repository's
/// main tree is bare.
pub fn main_checkout(root: &Path) -> Result<Option<PathBuf>, RepoError> {
    let git_dir = git::path_line(git::run(root, &["rev-parse", "--absolute-git-dir"])?);
    let common = git::path_line(git::run(root, &["rev-parse", "--git-common-dir"])?);
    // `--git-common-dir` may print a path relative to `root`.
    if git::canonical(&git_dir)? == git::canonical(&root.join(common))? {
        return Ok(None);
    }
    // The first entry is always the main tree; `bare` follows it when it
    // has no work tree.
    let list = git::run(root, &["worktree", "list", "--porcelain"])?;
    let mut lines = list.split(|&b| b == b'\n');
    let main = match lines
        .next()
        .and_then(|line| line.strip_prefix(b"worktree "))
    {
        // A quoted path (one holding a newline) is not worth decoding: such
        // a main checkout has no usable name to collide with.
        Some(path) if !path.starts_with(b"\"") => git::path_line(path.to_vec()),
        _ => return Ok(None),
    };
    let bare = lines
        .take_while(|line| !line.is_empty())
        .any(|line| line == b"bare");
    Ok((!bare).then_some(main))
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
    /// Where the corpus name came from.
    pub named_by: NamedBy,
}

impl RepoCorpus {
    /// Finds the work tree holding `dir`, reads its `.codecite.toml`, and
    /// builds a manifest with one local source: the whole tree, named after
    /// the corpus, with no SCIP index.
    ///
    /// The corpus is named by `name` in `.codecite.toml`, or else by the
    /// root directory's name; either must be a valid corpus name. A linked
    /// worktree whose directory has the main checkout's name adds a short
    /// hash of its root, so worktrees of one repository never share a
    /// corpus with its main checkout.
    pub fn discover(dir: &Path) -> Result<Self, RepoError> {
        let root = work_tree_root(dir)?;
        let (config, text) = RepoConfig::load(&root)?;
        let config_path = text.is_some().then(|| root.join(CONFIG_FILE));
        let (name, named_by) = match config.name {
            Some(name) if is_corpus_name(&name) => (name, NamedBy::Config),
            Some(name) => {
                return Err(RepoError::ConfigName {
                    path: root.join(CONFIG_FILE),
                    name,
                });
            }
            None => {
                let name = dir_name(&root);
                if !is_corpus_name(&name) {
                    return Err(RepoError::DirName { root, name });
                }
                // A linked worktree whose directory has the main checkout's
                // name would take the main checkout's corpus: it gets its
                // own, the name plus a short hash of its root, the same on
                // every run from it.
                match main_checkout(&root)? {
                    Some(main) if dir_name(&main) == name => (
                        format!("{name}-{}", root_hash(&root)),
                        NamedBy::Worktree { main },
                    ),
                    _ => (name, NamedBy::Directory),
                }
            }
        };
        let manifest = Manifest {
            name: name.clone(),
            max_age_days: DEFAULT_MAX_AGE_DAYS,
            retrieval: config.retrieval,
            max_results: config.max_results,
            freshness_check: config.freshness_check,
            sources: vec![Source::Local(LocalSource {
                name: Some(name),
                path: root.clone(),
                include: config.include,
                exclude: config.exclude,
                scip: None,
                scip_sha256: None,
                roles: config.roles,
                include_generated: config.include_generated,
                max_file_size: config.max_file_size,
            })],
            sha256: crate::fetch::hex(&Sha256::digest(text.unwrap_or_default())),
        };
        Ok(RepoCorpus {
            root,
            config_path,
            manifest,
            named_by,
        })
    }
}

/// A directory's own name, lossily as text.
fn dir_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// The first 8 hex digits of the sha256 of `root`'s bytes.
fn root_hash(root: &Path) -> String {
    #[cfg(unix)]
    let bytes = {
        use std::os::unix::ffi::OsStrExt as _;
        root.as_os_str().as_bytes().to_vec()
    };
    #[cfg(not(unix))]
    let bytes = root.to_string_lossy().into_owned().into_bytes();
    crate::fetch::hex(&Sha256::digest(bytes))[..8].to_owned()
}

/// Where a work tree's corpus name came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NamedBy {
    /// The root directory's name.
    Directory,
    /// `name` in `.codecite.toml`.
    Config,
    /// The root directory's name plus a hash of the root: the tree is a
    /// linked worktree whose directory has the same name as `main`'s.
    Worktree {
        /// The repository's main checkout.
        main: PathBuf,
    },
}

/// The settings `.codecite.toml` may hold; every field is optional.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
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
    /// The size in bytes above which a file is skipped; `None` keeps the
    /// walk's default ([`crate::DEFAULT_MAX_FILE_SIZE`]).
    #[serde(default, deserialize_with = "crate::walk::deserialize_file_size")]
    pub max_file_size: Option<u64>,
    /// How search ranks the corpus, as a manifest's `retrieval`: `bm25`
    /// (the default), `hybrid` or `dense`.
    #[serde(default)]
    pub retrieval: Retrieval,
    /// The most results one call returns, as a manifest's `max_results`:
    /// from 1 to 500, 50 when left out.
    #[serde(
        default = "default_max_results",
        deserialize_with = "crate::manifest::deserialize_max_results"
    )]
    pub max_results: u32,
    /// Whether a query checks the checkout for a change since the index
    /// run, as a manifest's `freshness_check`: `true` when left out.
    #[serde(default = "crate::manifest::default_freshness_check")]
    pub freshness_check: bool,
}

fn default_max_results() -> u32 {
    codecite_core::DEFAULT_MAX_RESULTS
}

impl Default for RepoConfig {
    /// What a work tree with no `.codecite.toml` gets.
    fn default() -> Self {
        RepoConfig {
            name: None,
            include: Vec::new(),
            exclude: Vec::new(),
            roles: RoleGlobs::default(),
            include_generated: false,
            max_file_size: None,
            retrieval: Retrieval::default(),
            max_results: default_max_results(),
            freshness_check: true,
        }
    }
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
        // Parsed again from the text, not the table, so a wrong field or
        // type error carries its position.
        let config: Self = toml::from_str(text).map_err(|e| toml_error(text, &e))?;
        crate::manifest::check_roles(&config.roles)
            .map_err(|(role, message)| ParseError::RoleGlob(role, message))?;
        Ok(config)
    }
}

/// A TOML error as its message and position only: toml's own `Display`
/// quotes the offending line, and the file's text is not ours to print.
/// Serde's type errors quote a string value (`invalid type: string "…"`),
/// so double-quoted text is dropped from the message too; a field name
/// (``unknown field `nmae` ``) is kept, since it says what to fix.
fn toml_error(text: &str, e: &toml::de::Error) -> ParseError {
    let message = without_quoted(e.message().trim_end());
    let message = message.as_str();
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

/// `message` without its double-quoted strings (as `{:?}` writes them,
/// with `\"` inside) or the space before each.
fn without_quoted(message: &str) -> String {
    let mut out = String::with_capacity(message.len());
    let mut chars = message.chars();
    while let Some(c) = chars.next() {
        if c != '"' {
            out.push(c);
            continue;
        }
        if out.ends_with(' ') {
            out.pop();
        }
        while let Some(c) = chars.next() {
            match c {
                '\\' => {
                    chars.next();
                }
                '"' => break,
                _ => {}
            }
        }
    }
    out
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

    /// Whether `dir` is inside some git repository already, as when the
    /// system temp dir is inside a checkout; a test that needs a directory
    /// outside every repository skips then.
    fn inside_a_repository(dir: &Path) -> bool {
        Command::new("git")
            .arg("-C")
            .arg(dir)
            .arg("rev-parse")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .output()
            .is_ok_and(|out| out.status.success())
    }

    #[test]
    fn a_plain_directory_is_not_a_repository() {
        let dir = tempfile::tempdir().unwrap();
        if inside_a_repository(dir.path()) {
            eprintln!("skipped: the temp dir is inside a git repository");
            return;
        }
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
        assert_eq!(config.max_results, 50);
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
        assert_eq!(config.retrieval, Retrieval::Bm25);
        assert_eq!(read.as_deref(), Some(text));
    }

    #[test]
    fn freshness_check_is_read() {
        assert!(load_text("").unwrap().freshness_check);
        assert!(
            !load_text("freshness_check = false\n")
                .unwrap()
                .freshness_check
        );
        assert!(load_text("freshness_check = \"no\"\n").is_err());
    }

    #[test]
    fn max_results_is_read_and_checked() {
        assert_eq!(load_text("max_results = 120\n").unwrap().max_results, 120);
        assert_eq!(load_text("max_results = 1\n").unwrap().max_results, 1);
        for n in ["0", "501", "-2"] {
            let err = load_text(&format!("max_results = {n}\n")).unwrap_err();
            assert!(matches!(err, RepoError::Config { .. }), "{err}");
            let message = err.to_string();
            assert!(
                message.contains(&format!("`max_results` must be from 1 to 500, got {n}")),
                "{message}"
            );
        }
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
                include: Vec::new(),
                exclude: Vec::new(),
                scip: None,
                scip_sha256: None,
                roles: RoleGlobs::default(),
                include_generated: false,
                max_file_size: None,
            })]
        );
    }

    #[test]
    fn discover_takes_the_config() {
        let repo = named("mine");
        let text = "name = \"other\"\nretrieval = \"hybrid\"\nmax_results = 80\ninclude = [\"src/**\"]\nexclude = [\"vendor/**\"]\n\n[roles]\ndocs = [\"notes/**\"]\n";
        repo.write(CONFIG_FILE, text);
        let corpus = RepoCorpus::discover(repo.path()).unwrap();
        assert_eq!(corpus.manifest.name, "other");
        assert_eq!(corpus.manifest.retrieval, Retrieval::Hybrid);
        assert_eq!(corpus.manifest.max_results, 80);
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
    fn max_file_size_reaches_the_local_source() {
        let size =
            |repo: &Repo| match &RepoCorpus::discover(repo.path()).unwrap().manifest.sources[..] {
                [Source::Local(local)] => local.max_file_size,
                other => panic!("{other:?}"),
            };
        let repo = named("mine");
        assert_eq!(size(&repo), None);
        repo.write(CONFIG_FILE, "max_file_size = \"2 MiB\"\n");
        assert_eq!(size(&repo), Some(2 * 1024 * 1024));
        repo.write(CONFIG_FILE, "max_file_size = \"2 mb\"\n");
        let err = RepoCorpus::discover(repo.path()).unwrap_err();
        assert!(err.to_string().contains("max_file_size"), "{err}");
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
            None,
            &crate::WalkOptions::default(),
            &crate::Fetcher::new(dir.path().join("cache")),
            &crate::Clones::new(dir.path().join("repos")),
            &std::collections::BTreeSet::new(),
        )
        .unwrap();
        assert_eq!(summary.written, 1, "{summary:?}");
        let conn = rusqlite::Connection::open(&db).unwrap();
        let path: String = conn
            .query_row("SELECT d.path FROM document d", [], |row| row.get(0))
            .unwrap();
        assert_eq!(path, "src/lib.rs");
    }

    #[test]
    fn the_main_checkout_of_a_linked_worktree() {
        let repo = named("mine");
        assert_eq!(main_checkout(&canon(repo.path())).unwrap(), None);
        let parent = tempfile::tempdir().unwrap();
        let linked = parent.path().join("linked");
        repo.git(&["worktree", "add", "-q", linked.to_str().unwrap()]);
        assert_eq!(
            main_checkout(&canon(&linked)).unwrap(),
            Some(canon(repo.path()))
        );
    }

    #[test]
    fn a_worktree_with_the_main_checkouts_name_gets_its_own_corpus() {
        let repo = named("mine");
        let name = dir_name(repo.path());
        let parent = tempfile::tempdir().unwrap();
        let linked = parent.path().join(&name);
        repo.git(&["worktree", "add", "-q", linked.to_str().unwrap()]);

        let main = RepoCorpus::discover(repo.path()).unwrap();
        assert_eq!(main.manifest.name, name);
        assert_eq!(main.named_by, NamedBy::Directory);

        let wt = RepoCorpus::discover(&linked).unwrap();
        let expected = format!("{name}-{}", root_hash(&canon(&linked)));
        assert_eq!(wt.manifest.name, expected);
        assert!(is_corpus_name(&wt.manifest.name));
        assert_eq!(
            wt.named_by,
            NamedBy::Worktree {
                main: canon(repo.path())
            }
        );
        // The same on every run.
        assert_eq!(
            RepoCorpus::discover(&linked).unwrap().manifest.name,
            expected
        );

        // A worktree with a name of its own keeps it.
        let other = parent.path().join("other-wt");
        repo.git(&["worktree", "add", "-q", other.to_str().unwrap()]);
        let other = RepoCorpus::discover(&other).unwrap();
        assert_eq!(other.manifest.name, "other-wt");
        assert_eq!(other.named_by, NamedBy::Directory);
    }

    #[test]
    fn repository_text_in_an_error_has_its_controls_escaped() {
        let repo = named("mine");
        repo.write(CONFIG_FILE, "name = \"x\\n::error::forged\\u001b[2J\"\n");
        let err = RepoCorpus::discover(repo.path()).unwrap_err();
        assert!(matches!(err, RepoError::ConfigName { .. }), "{err}");
        let msg = err.to_string();
        assert!(!msg.contains('\n') && !msg.contains('\u{1b}'), "{msg}");
        assert!(msg.contains("x\\u{a}::error::forged\\u{1b}[2J"), "{msg}");

        let err = load_text("\"\\u001b]0;title\\u0007\" = 1\n").unwrap_err();
        let msg = err.to_string();
        assert!(!msg.contains('\u{1b}') && !msg.contains('\u{7}'), "{msg}");
        assert!(msg.contains("\\u{1b}]0;title\\u{7}"), "{msg}");
    }

    #[test]
    fn a_type_error_names_the_place_not_the_value() {
        let err = load_text("name = \"ok\"\ninclude = \"sk-do-not-print\"\n").unwrap_err();
        assert!(matches!(err, RepoError::Config { .. }), "{err}");
        let msg = err.to_string();
        assert!(!msg.contains("sk-do-not-print"), "{msg}");
        assert!(msg.contains("line 2, column"), "{msg}");
        assert!(msg.contains("invalid type: string"), "{msg}");
    }

    #[test]
    fn without_quoted_drops_quoted_strings() {
        assert_eq!(
            without_quoted(r#"invalid type: string "a \"b\" c", expected a sequence"#),
            "invalid type: string, expected a sequence"
        );
        assert_eq!(
            without_quoted("unknown field `nmae`, expected `name`"),
            "unknown field `nmae`, expected `name`"
        );
    }

    #[test]
    fn an_oversized_config_is_an_error() {
        let padding = "#".repeat(MAX_MANIFEST_SIZE as usize + 1);
        let err = load_text(&padding).unwrap_err();
        assert!(matches!(err, RepoError::ConfigTooLarge { .. }), "{err}");
    }
}
