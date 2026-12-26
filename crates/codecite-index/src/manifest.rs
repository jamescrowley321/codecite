//! Corpus manifests: the committed TOML file that says what a corpus indexes,
//! and at which commit or hash. The license keys (`[policy]`, and a
//! source's `use` and `license`) belong to `codecite-policy`; this parser
//! takes them and keeps nothing of them.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use codecite_core::{
    DEFAULT_MAX_RESULTS, MAX_RESULTS_CEILING, Retrieval, RoleGlobs, RoleRules, RuleScope,
    SectionNumber,
};
use serde::Deserialize;
use sha2::{Digest, Sha256};

/// A parsed and validated corpus manifest (`corpora/<name>.toml`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manifest {
    /// The corpus name.
    pub name: String,
    /// How many days an index stays fresh before queries refuse it.
    pub max_age_days: u32,
    /// How search ranks the corpus (`retrieval`): `bm25`, the default,
    /// or `hybrid` or `dense`, which make `codecite index` embed every
    /// chunk too. The index run records it in the corpus.
    pub retrieval: Retrieval,
    /// The most results one call on the corpus returns (`max_results`),
    /// from 1 to [`MAX_RESULTS_CEILING`]; [`DEFAULT_MAX_RESULTS`] when the
    /// manifest leaves it out. The index run records it in the corpus.
    pub max_results: u32,
    /// Whether a query checks the corpus's local checkouts for a change
    /// since the index run and says so (`freshness_check`); `true` when
    /// the manifest leaves it out. The index run records it in the corpus.
    pub freshness_check: bool,
    /// The sources, in manifest order.
    pub sources: Vec<Source>,
    /// The sha256 of the manifest's text, in hex, which each index run
    /// records as `meta.manifest_hash`.
    pub sha256: String,
}

/// One `[[source]]` entry.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Source {
    /// A git repository fetched at a pinned commit (`kind = "git"`, the default).
    Git(GitSource),
    /// A working tree read in place (`kind = "local"`).
    Local(LocalSource),
    /// A document fetched by URL and pinned by its hash (`kind = "document"`).
    Document(DocumentSource),
    /// A Markdown document of rules, read from a file or fetched and pinned
    /// by its hash (`kind = "guidance"`).
    Guidance(GuidanceSource),
}

/// A git repository pinned to one commit.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GitSource {
    /// The name results cite; `None` until the index pipeline derives one.
    pub name: Option<String>,
    /// The repository URL.
    pub url: String,
    /// The pinned commit: 40 lowercase hex digits.
    pub commit: String,
    /// Globs of paths to index; empty means everything.
    #[serde(default)]
    pub include: Vec<String>,
    /// Globs of paths to skip.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// A SCIP index of the repository at `commit`, with a leading `~`
    /// expanded; [`Manifest::load`] resolves a relative one against the
    /// manifest's directory.
    pub scip: Option<PathBuf>,
    /// The sha256 the SCIP index must have: 64 lowercase hex digits.
    pub scip_sha256: Option<String>,
    /// Globs that replace the path conventions giving files the test,
    /// example and docs roles (`[source.roles]`); the default keeps them.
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
}

/// A working tree indexed in place, without fetching.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LocalSource {
    /// The name results cite; `None` until the index pipeline derives one.
    pub name: Option<String>,
    /// The working tree's root, with a leading `~` expanded.
    pub path: PathBuf,
    /// Globs of paths to index; empty means everything.
    #[serde(default)]
    pub include: Vec<String>,
    /// Globs of paths to skip.
    #[serde(default)]
    pub exclude: Vec<String>,
    /// A SCIP index of the working tree, with a leading `~` expanded;
    /// [`Manifest::load`] resolves a relative one against the manifest's
    /// directory.
    pub scip: Option<PathBuf>,
    /// The sha256 the SCIP index must have: 64 lowercase hex digits.
    pub scip_sha256: Option<String>,
    /// Globs that replace the path conventions giving files the test,
    /// example and docs roles (`[source.roles]`); the default keeps them.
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
}

/// A document (a spec, an RFC) fetched by URL and pinned by its hash.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DocumentSource {
    /// The document's name; versions of one document share it.
    pub name: String,
    /// Where the document is fetched from.
    pub url: String,
    /// The pinned content hash: 64 lowercase hex digits.
    pub sha256: String,
    /// Whether this is the version queries cite by default.
    #[serde(default)]
    pub current: bool,
    /// Other names citations use for this document.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// The document that replaces this one.
    pub obsoleted_by: Option<String>,
    /// A document that amends this one.
    pub updated_by: Option<String>,
    /// How the page is split. `None` splits it at its own headings like a
    /// file in a repository; `Some(Adapter::Spec)` reads it as an IETF or
    /// OpenID specification, split into numbered sections and steps.
    #[serde(default)]
    pub adapter: Option<Adapter>,
}

/// A document adapter (`adapter` in the manifest): a reader that splits a
/// page by a layout it knows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Adapter {
    /// An IETF RFC or OpenID specification, split into numbered sections
    /// and the steps of their numbered lists (`adapter = "spec"`).
    Spec,
}

// Written by hand rather than derived so that an unknown adapter's error
// names the `adapter` key: serde's derived message names only the value.
impl<'de> Deserialize<'de> for Adapter {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = String::deserialize(deserializer)?;
        match value.as_str() {
            "spec" => Ok(Self::Spec),
            other => Err(serde::de::Error::custom(format!(
                "`adapter` must be `spec`, got {other:?}"
            ))),
        }
    }
}

/// A team's rules: a Markdown document whose headings are rules, each
/// governing the files its scope matches. It is read from `path`, a file on
/// this machine whose hash is taken at each run and checked against
/// `sha256` when that is given, or fetched from `url` and pinned by
/// `sha256` as a document is.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GuidanceSource {
    /// The name its rules' citations use.
    pub name: String,
    /// A Markdown file on this machine, with a leading `~` expanded.
    pub path: Option<PathBuf>,
    /// Where the document is fetched from, with `sha256`.
    pub url: Option<String>,
    /// The pinned content hash: 64 lowercase hex digits. Required with
    /// `url`; with `path`, an optional pin that a changed file fails.
    pub sha256: Option<String>,
    /// Other names citations use for this document.
    #[serde(default)]
    pub aliases: Vec<String>,
    /// The scope of every rule that has none of its own.
    #[serde(default)]
    pub scope: RuleScope,
    /// Scopes by rule number, which win over a rule's own comment.
    #[serde(default)]
    pub rules: BTreeMap<String, RuleScope>,
}

impl GuidanceSource {
    /// A fetched guidance document as the document source the fetcher
    /// takes, or `None` when it is read from `path`.
    pub fn as_document(&self) -> Option<DocumentSource> {
        Some(DocumentSource {
            name: self.name.clone(),
            url: self.url.clone()?,
            sha256: self.sha256.clone()?,
            current: true,
            aliases: self.aliases.clone(),
            obsoleted_by: None,
            updated_by: None,
            adapter: None,
        })
    }
}

impl Source {
    /// The source's `kind`, as the manifest writes it.
    pub fn kind(&self) -> &'static str {
        match self {
            Source::Git(_) => "git",
            Source::Local(_) => "local",
            Source::Document(_) => "document",
            Source::Guidance(_) => "guidance",
        }
    }

    /// The source's name, when the manifest gives one.
    pub fn name(&self) -> Option<&str> {
        match self {
            Source::Git(git) => git.name.as_deref(),
            Source::Local(local) => local.name.as_deref(),
            Source::Document(doc) => Some(&doc.name),
            Source::Guidance(rules) => Some(&rules.name),
        }
    }
}

/// Why a manifest was rejected. Every per-source variant names the source.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum ManifestError {
    /// The file is not valid TOML, or its top level has a missing or unknown key.
    #[error("invalid manifest: {0}")]
    Toml(#[from] toml::de::Error),

    /// The manifest sets `embeddings`, which `retrieval` replaced.
    #[error(
        "`embeddings` is no longer a manifest field: set `retrieval = \"hybrid\"` to embed \
         the chunks and fuse them with BM25 (what `embeddings = true` did), \
         `retrieval = \"dense\"` to rank by the embeddings alone, or remove it for BM25"
    )]
    Embeddings,

    /// `max_results` is outside 1 to [`MAX_RESULTS_CEILING`].
    #[error("`max_results` must be from 1 to {MAX_RESULTS_CEILING}, got {0}")]
    MaxResults(i64),

    /// A source has an unknown kind, a missing or unknown key, or a value of
    /// the wrong type.
    #[error("source {source_name}: {message}")]
    Source {
        /// The source's label: its name, URL or path, else its position.
        source_name: String,
        /// What serde rejected.
        message: String,
    },

    /// A `path` starts with `~` but there is no home directory to expand it to.
    #[error("source {source_name}: `path` starts with `~` but the home directory is unknown")]
    NoHome {
        /// The source's label: its name, URL or path, else its position.
        source_name: String,
    },

    /// A field has a value of the right type but the wrong form.
    #[error("source {source_name}: `{field}` must be {expected}, got {value:?}")]
    Field {
        /// The source's label: its name, URL or path, else its position.
        source_name: String,
        /// The manifest key.
        field: &'static str,
        /// The form the value must take.
        expected: &'static str,
        /// The value as written.
        value: String,
    },

    /// A guidance source names neither a file nor a pinned URL, or both.
    #[error(
        "source {source_name}: a guidance source needs `path` or `url`, not both, and `url` needs `sha256`"
    )]
    GuidanceOrigin {
        /// The source's label: its name, URL or path, else its position.
        source_name: String,
    },

    /// A scope glob does not compile, or a scope names a language codecite
    /// doesn't detect.
    #[error("source {source_name}: in `{field}`, {message}")]
    Scope {
        /// The source's label: its name, URL or path, else its position.
        source_name: String,
        /// `scope`, or `rules."<number>"`.
        field: String,
        /// What is wrong, naming the glob or language.
        message: String,
    },

    /// A `[source.roles]` glob does not compile.
    #[error("source {source_name}: in `roles.{role}`, {message}")]
    RoleGlob {
        /// The source's label: its name, URL or path, else its position.
        source_name: String,
        /// `test`, `example` or `docs`.
        role: &'static str,
        /// What is wrong, naming the glob.
        message: String,
    },

    /// Several versions of one document are marked current.
    #[error("document `{name}`: {count} versions have `current = true`; mark exactly one")]
    SeveralCurrent {
        /// The document's name.
        name: String,
        /// How many versions are marked current.
        count: usize,
    },

    /// No version of a document is marked current.
    #[error("document `{name}`: no version has `current = true`; mark exactly one")]
    NoCurrent {
        /// The document's name.
        name: String,
    },

    /// One version of a document is pinned twice.
    #[error("document `{name}`: sha256 {sha256} is pinned twice; remove one")]
    DuplicateVersion {
        /// The document's name.
        name: String,
        /// The repeated pin.
        sha256: String,
    },
}

/// The top level before each source is parsed on its own.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawManifest {
    name: String,
    #[serde(default = "default_max_age_days")]
    max_age_days: u32,
    #[serde(default)]
    retrieval: Retrieval,
    max_results: Option<i64>,
    #[serde(default = "default_freshness_check")]
    freshness_check: bool,
    /// The field `retrieval` replaced, taken only to name its successor.
    embeddings: Option<toml::Value>,
    #[serde(default)]
    source: Vec<toml::Table>,
    /// `codecite-policy`'s table, taken and ignored.
    #[serde(default, rename = "policy")]
    _policy: Option<serde::de::IgnoredAny>,
}

fn default_max_age_days() -> u32 {
    codecite_core::DEFAULT_MAX_AGE_DAYS
}

/// `freshness_check` when a manifest or `.codecite.toml` leaves it out.
pub(crate) fn default_freshness_check() -> bool {
    true
}

/// A `.codecite.toml`'s `max_results`, checked as a manifest's is.
pub(crate) fn deserialize_max_results<'de, D>(de: D) -> Result<u32, D::Error>
where
    D: serde::Deserializer<'de>,
{
    max_results(Some(i64::deserialize(de)?)).map_err(serde::de::Error::custom)
}

/// A manifest's `max_results`, checked: [`DEFAULT_MAX_RESULTS`] when left
/// out, else from 1 to [`MAX_RESULTS_CEILING`].
pub(crate) fn max_results(value: Option<i64>) -> Result<u32, ManifestError> {
    match value {
        None => Ok(DEFAULT_MAX_RESULTS),
        Some(n) => u32::try_from(n)
            .ok()
            .filter(|n| (1..=MAX_RESULTS_CEILING).contains(n))
            .ok_or(ManifestError::MaxResults(n)),
    }
}

impl Manifest {
    /// Parses and validates a manifest's TOML text.
    pub fn parse(text: &str) -> Result<Self, ManifestError> {
        let raw: RawManifest = toml::from_str(text)?;
        if raw.embeddings.is_some() {
            return Err(ManifestError::Embeddings);
        }
        let max_results = max_results(raw.max_results)?;
        let home = std::env::home_dir();
        let sources = raw
            .source
            .into_iter()
            .enumerate()
            .map(|(i, table)| parse_source(i, table, home.as_deref()))
            .collect::<Result<Vec<_>, _>>()?;
        check_versions(&sources)?;
        Ok(Manifest {
            name: raw.name,
            max_age_days: raw.max_age_days,
            retrieval: raw.retrieval,
            max_results,
            freshness_check: raw.freshness_check,
            sources,
            sha256: crate::fetch::hex(&Sha256::digest(text)),
        })
    }

    /// Reads and parses the manifest at `path`. A guidance source's
    /// relative `path`, and a relative `scip` index, are resolved against
    /// the manifest's directory, so what they name doesn't depend on where
    /// `codecite index` runs.
    pub fn load(path: &Path) -> crate::Result<Self> {
        let mut manifest = Self::parse(&std::fs::read_to_string(path)?)?;
        let dir = path.parent().unwrap_or(Path::new(""));
        for source in &mut manifest.sources {
            let file = match source {
                Source::Guidance(rules) => rules.path.as_mut(),
                Source::Git(GitSource { scip, .. }) | Source::Local(LocalSource { scip, .. }) => {
                    scip.as_mut()
                }
                Source::Document(_) => None,
            };
            if let Some(file) = file
                && file.is_relative()
            {
                *file = dir.join(&*file);
            }
        }
        Ok(manifest)
    }
}

/// Parses the source at `index` (0-based), defaulting its `kind` to `git`,
/// and checks its pinned commit or hash.
fn parse_source(
    index: usize,
    mut table: toml::Table,
    home: Option<&Path>,
) -> Result<Source, ManifestError> {
    let source_name = label(index, &table);
    // `codecite-policy`'s keys, which the index never reads.
    table.remove("use");
    table.remove("license");
    table.entry("kind").or_insert_with(|| "git".into());
    let mut source = Source::deserialize(table).map_err(|e| ManifestError::Source {
        source_name: source_name.clone(),
        // toml ends its message with a newline and puts the key on its own line.
        message: e.to_string().trim_end().replace('\n', " "),
    })?;
    let bad_field = |field, expected, value: &str| ManifestError::Field {
        source_name: source_name.clone(),
        field,
        expected,
        value: value.to_owned(),
    };
    match &mut source {
        Source::Git(git) if !is_lower_hex(&git.commit, 40) => {
            return Err(bad_field("commit", "40 lowercase hex digits", &git.commit));
        }
        Source::Document(doc) if !is_lower_hex(&doc.sha256, 64) => {
            return Err(bad_field("sha256", "64 lowercase hex digits", &doc.sha256));
        }
        Source::Local(local) => {
            if let Some(path) = local.path.to_str() {
                local.path = expand_home(path, home).ok_or_else(|| ManifestError::NoHome {
                    source_name: source_name.clone(),
                })?;
            }
        }
        Source::Guidance(rules) => {
            match (&rules.path, &rules.url, &rules.sha256) {
                (Some(_), None, _) | (None, Some(_), Some(_)) => {}
                _ => {
                    return Err(ManifestError::GuidanceOrigin {
                        source_name: source_name.clone(),
                    });
                }
            }
            if let Some(sha256) = &rules.sha256
                && !is_lower_hex(sha256, 64)
            {
                return Err(bad_field("sha256", "64 lowercase hex digits", sha256));
            }
            if let Some(path) = rules.path.as_ref().and_then(|p| p.to_str()) {
                rules.path =
                    Some(
                        expand_home(path, home).ok_or_else(|| ManifestError::NoHome {
                            source_name: source_name.clone(),
                        })?,
                    );
            }
            for number in rules.rules.keys() {
                // A rule's number has no appendix letter.
                if number
                    .parse::<SectionNumber>()
                    .ok()
                    .filter(|n| n.appendix().is_none())
                    .map(|n| n.to_string())
                    .as_deref()
                    != Some(number.as_str())
                {
                    return Err(bad_field(
                        "rules",
                        "keyed by rule numbers such as \"3.1\"",
                        number,
                    ));
                }
            }
            let scopes = std::iter::once(("scope".to_owned(), &rules.scope)).chain(
                rules
                    .rules
                    .iter()
                    .map(|(n, scope)| (format!("rules.\"{n}\""), scope)),
            );
            for (field, scope) in scopes {
                scope.check().map_err(|message| ManifestError::Scope {
                    source_name: source_name.clone(),
                    field,
                    message,
                })?;
            }
        }
        _ => {}
    }
    if let Source::Git(GitSource {
        scip, scip_sha256, ..
    })
    | Source::Local(LocalSource {
        scip, scip_sha256, ..
    }) = &source
    {
        match (scip, scip_sha256) {
            (None, Some(_)) => {
                return Err(bad_field(
                    "scip_sha256",
                    "a pin for the index `scip` names",
                    "no `scip`",
                ));
            }
            (_, Some(pin)) if !is_lower_hex(pin, 64) => {
                return Err(bad_field("scip_sha256", "64 lowercase hex digits", pin));
            }
            _ => {}
        }
    }
    if let Source::Git(GitSource { roles, .. }) | Source::Local(LocalSource { roles, .. }) = &source
    {
        check_roles(roles).map_err(|(role, message)| ManifestError::RoleGlob {
            source_name: source_name.clone(),
            role,
            message,
        })?;
    }
    if let Source::Git(GitSource { scip, .. }) | Source::Local(LocalSource { scip, .. }) =
        &mut source
        && let Some(path) = scip.as_ref().and_then(|p| p.to_str())
    {
        *scip = Some(
            expand_home(path, home).ok_or_else(|| ManifestError::NoHome {
                source_name: source_name.clone(),
            })?,
        );
    }
    Ok(source)
}

/// Whether `s` is exactly `len` digits of lowercase hex.
/// Compiles each role's globs on its own, so an error names the role whose
/// glob is bad.
pub(crate) fn check_roles(roles: &RoleGlobs) -> Result<(), (&'static str, String)> {
    let one = [
        (
            "test",
            RoleGlobs {
                test: roles.test.clone(),
                ..RoleGlobs::default()
            },
        ),
        (
            "example",
            RoleGlobs {
                example: roles.example.clone(),
                ..RoleGlobs::default()
            },
        ),
        (
            "docs",
            RoleGlobs {
                docs: roles.docs.clone(),
                ..RoleGlobs::default()
            },
        ),
    ];
    for (role, globs) in one {
        RoleRules::new(&globs).map_err(|e| (role, e.to_string()))?;
    }
    Ok(())
}

pub(crate) fn is_lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// Checks that no document version is pinned twice and that each document
/// name has exactly one version with `current = true`. Names are checked in
/// order, so the first error is stable.
fn check_versions(sources: &[Source]) -> Result<(), ManifestError> {
    let mut current: BTreeMap<&str, usize> = BTreeMap::new();
    let mut pins = HashSet::new();
    for source in sources {
        if let Source::Document(doc) = source {
            if !pins.insert((&doc.name, &doc.sha256)) {
                return Err(ManifestError::DuplicateVersion {
                    name: doc.name.clone(),
                    sha256: doc.sha256.clone(),
                });
            }
            *current.entry(&doc.name).or_default() += usize::from(doc.current);
        }
    }
    for (name, count) in current {
        match count {
            1 => {}
            0 => {
                return Err(ManifestError::NoCurrent {
                    name: name.to_owned(),
                });
            }
            count => {
                return Err(ManifestError::SeveralCurrent {
                    name: name.to_owned(),
                    count,
                });
            }
        }
    }
    Ok(())
}

/// Names a source in errors: `` `name` ``, `` `url` `` or `` `path` ``, the
/// first that holds a string, else `#n` (1-based).
fn label(index: usize, table: &toml::Table) -> String {
    ["name", "url", "path"]
        .into_iter()
        .find_map(|key| table.get(key)?.as_str())
        .map_or_else(|| format!("#{}", index + 1), |s| format!("`{s}`"))
}

/// Expands a leading `~` or `~/` to `home`. Other paths, including `~user/…`,
/// are returned unchanged. `None` when the path needs a home and there is none.
fn expand_home(path: &str, home: Option<&Path>) -> Option<PathBuf> {
    if path == "~" {
        return home.map(Path::to_path_buf);
    }
    match path.strip_prefix("~/") {
        Some(rest) => home.map(|h| h.join(rest)),
        None => Some(PathBuf::from(path)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    const SHA256: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    fn manifest(sources: &str) -> String {
        format!("name = \"test\"\n\n{sources}")
    }

    #[test]
    fn the_manifest_hash_is_the_sha256_of_its_text() {
        let text = manifest("");
        let parsed = Manifest::parse(&text).unwrap();
        assert_eq!(
            parsed.sha256,
            crate::fetch::hex(&Sha256::digest(text.as_bytes()))
        );
        assert_ne!(
            parsed.sha256,
            Manifest::parse(&format!("{text}\n")).unwrap().sha256
        );
    }

    #[test]
    fn parses_all_three_kinds() {
        let text = format!(
            r#"name = "identity"
max_age_days = 7

[[source]]
url = "https://github.com/panva/openid-client"
commit = "{COMMIT}"
include = ["lib/**", "docs/**"]
exclude = ["lib/vendor/**"]

[[source]]
kind = "local"
name = "identity-model"
path = "/srv/identity-model"

[[source]]
kind = "document"
name = "openid-connect-core-1_0"
url = "https://openid.net/specs/openid-connect-core-1_0.html"
sha256 = "{SHA256}"
current = true
aliases = ["OIDC Core", "Core"]
updated_by = "openid-connect-core-1_0-errata2"
"#
        );
        let m = Manifest::parse(&text).unwrap();
        assert_eq!(m.name, "identity");
        assert_eq!(m.max_age_days, 7);
        assert_eq!(m.sources.len(), 3);

        let Source::Git(git) = &m.sources[0] else {
            panic!("{:?}", m.sources[0])
        };
        assert_eq!(git.url, "https://github.com/panva/openid-client");
        assert_eq!(git.commit, COMMIT);
        assert_eq!(git.name, None);
        assert_eq!(git.include, ["lib/**", "docs/**"]);
        assert_eq!(git.exclude, ["lib/vendor/**"]);

        let Source::Local(local) = &m.sources[1] else {
            panic!("{:?}", m.sources[1])
        };
        assert_eq!(local.path, Path::new("/srv/identity-model"));
        assert_eq!(m.sources[1].name(), Some("identity-model"));

        let Source::Document(doc) = &m.sources[2] else {
            panic!("{:?}", m.sources[2])
        };
        assert_eq!(doc.name, "openid-connect-core-1_0");
        assert_eq!(doc.sha256, SHA256);
        assert!(doc.current);
        assert_eq!(doc.aliases, ["OIDC Core", "Core"]);
        assert_eq!(doc.obsoleted_by, None);
        assert_eq!(
            doc.updated_by.as_deref(),
            Some("openid-connect-core-1_0-errata2")
        );
        assert_eq!(doc.adapter, None);
    }

    /// A document source with `extra` lines after its required keys.
    fn document_with(extra: &str) -> Result<Manifest, ManifestError> {
        Manifest::parse(&manifest(&format!(
            "[[source]]\nkind = \"document\"\nname = \"rfc9449\"\nurl = \"u\"\n\
             sha256 = \"{SHA256}\"\ncurrent = true\n{extra}"
        )))
    }

    #[test]
    fn a_document_names_its_adapter() {
        let m = document_with("adapter = \"spec\"\n").unwrap();
        let Source::Document(doc) = &m.sources[0] else {
            panic!("{:?}", m.sources[0])
        };
        assert_eq!(doc.adapter, Some(Adapter::Spec));

        let m = document_with("").unwrap();
        let Source::Document(doc) = &m.sources[0] else {
            panic!("{:?}", m.sources[0])
        };
        assert_eq!(doc.adapter, None);

        // An adapter codecite has no reader for fails the manifest rather
        // than indexing the page generically.
        let err = document_with("adapter = \"openapi\"\n").unwrap_err();
        assert!(matches!(err, ManifestError::Source { .. }), "{err:?}");
        let message = err.to_string();
        assert!(
            message.contains("`adapter` must be `spec`, got \"openapi\""),
            "{message}"
        );
    }

    #[test]
    fn retrieval_names_how_search_ranks() {
        for (text, mode) in [
            ("bm25", Retrieval::Bm25),
            ("hybrid", Retrieval::Hybrid),
            ("dense", Retrieval::Dense),
        ] {
            let m = Manifest::parse(&format!("name = \"m\"\nretrieval = \"{text}\"\n")).unwrap();
            assert_eq!(m.retrieval, mode, "{text}");
        }
        let err = Manifest::parse("name = \"m\"\nretrieval = \"sparse\"\n").unwrap_err();
        let message = err.to_string();
        assert!(message.contains("sparse"), "{message}");
        assert!(message.contains("hybrid"), "{message}");
    }

    #[test]
    fn freshness_check_is_on_unless_turned_off() {
        let m = Manifest::parse("name = \"m\"\n").unwrap();
        assert!(m.freshness_check);
        let m = Manifest::parse("name = \"m\"\nfreshness_check = true\n").unwrap();
        assert!(m.freshness_check);
        let m = Manifest::parse("name = \"m\"\nfreshness_check = false\n").unwrap();
        assert!(!m.freshness_check);
        let err = Manifest::parse("name = \"m\"\nfreshness_check = \"off\"\n").unwrap_err();
        assert!(err.to_string().contains("freshness_check"), "{err}");
    }

    #[test]
    fn max_results_sets_the_cap_from_1_to_500() {
        let m = Manifest::parse("name = \"m\"\n").unwrap();
        assert_eq!(m.max_results, 50);
        for n in [1, 7, 50, 200, 500] {
            let m = Manifest::parse(&format!("name = \"m\"\nmax_results = {n}\n")).unwrap();
            assert_eq!(m.max_results, n);
        }
        for n in ["0", "501", "-1", "4294967297"] {
            let err = Manifest::parse(&format!("name = \"m\"\nmax_results = {n}\n")).unwrap_err();
            assert!(matches!(err, ManifestError::MaxResults(_)), "{n}: {err:?}");
            assert_eq!(
                err.to_string(),
                format!("`max_results` must be from 1 to 500, got {n}")
            );
        }
        // Not a number at all is the TOML's error.
        let err = Manifest::parse("name = \"m\"\nmax_results = \"lots\"\n").unwrap_err();
        assert!(matches!(err, ManifestError::Toml(_)), "{err:?}");
    }

    #[test]
    fn the_old_embeddings_field_names_retrieval() {
        for value in ["true", "false"] {
            let err =
                Manifest::parse(&format!("name = \"m\"\nembeddings = {value}\n")).unwrap_err();
            assert!(matches!(err, ManifestError::Embeddings), "{err:?}");
            let message = err.to_string();
            assert!(message.contains("retrieval = \"hybrid\""), "{message}");
        }
    }

    #[test]
    fn defaults() {
        let m = Manifest::parse("name = \"empty\"").unwrap();
        assert_eq!(m.max_age_days, 30);
        assert_eq!(m.retrieval, Retrieval::Bm25);
        assert_eq!(m.max_results, 50);
        assert!(m.sources.is_empty());

        let m = Manifest::parse(&manifest(&format!(
            "[[source]]\nurl = \"u\"\ncommit = \"{COMMIT}\"\n"
        )))
        .unwrap();
        let Source::Git(git) = &m.sources[0] else {
            panic!()
        };
        assert!(git.include.is_empty() && git.exclude.is_empty());
    }

    #[test]
    fn unknown_keys_are_errors() {
        let err = Manifest::parse("name = \"x\"\nmax_age = 3").unwrap_err();
        assert!(matches!(err, ManifestError::Toml(_)), "{err:?}");
        assert!(err.to_string().contains("unknown field `max_age`"), "{err}");

        // `commit` belongs to git sources, so a document rejects it.
        let err = Manifest::parse(&manifest(&format!(
            "[[source]]\nkind = \"document\"\nname = \"rfc9449\"\nurl = \"u\"\n\
             sha256 = \"{SHA256}\"\ncommit = \"{COMMIT}\"\ncurrent = true\n"
        )))
        .unwrap_err();
        assert_eq!(
            err.to_string(),
            "source `rfc9449`: unknown field `commit`, expected one of `name`, `url`, \
             `sha256`, `current`, `aliases`, `obsoleted_by`, `updated_by`, `adapter`"
        );
    }

    #[test]
    fn source_errors_name_the_source() {
        let err = Manifest::parse(&manifest(
            "[[source]]\nkind = \"svn\"\nurl = \"https://example.com/r\"\n",
        ))
        .unwrap_err();
        assert_eq!(
            err.to_string(),
            "source `https://example.com/r`: unknown variant `svn`, expected one of \
             `git`, `local`, `document`, `guidance` in `kind`"
        );

        let err = Manifest::parse(&manifest(
            "[[source]]\nkind = \"local\"\npath = \"/a\"\n\
             [[source]]\ncommit = \"x\"\n",
        ))
        .unwrap_err();
        assert_eq!(err.to_string(), "source #2: missing field `url`");
    }

    #[test]
    fn expand_home_only_expands_a_leading_tilde() {
        let home = Path::new("/home/u");
        let expand = |p| expand_home(p, Some(home)).unwrap();
        assert_eq!(expand("~"), PathBuf::from("/home/u"));
        assert_eq!(expand("~/repos/x"), PathBuf::from("/home/u/repos/x"));
        assert_eq!(expand("~user/x"), PathBuf::from("~user/x"));
        assert_eq!(expand("a/~/b"), PathBuf::from("a/~/b"));
        assert_eq!(expand("/abs"), PathBuf::from("/abs"));
        assert_eq!(expand_home("~/x", None), None);
        assert_eq!(expand_home("/abs", None), Some(PathBuf::from("/abs")));
    }

    #[test]
    fn manifest_error_converts_into_the_crate_error() {
        let err: crate::Error = Manifest::parse("nope").unwrap_err().into();
        assert!(matches!(
            err,
            crate::Error::Manifest(ManifestError::Toml(_))
        ));
    }

    #[test]
    fn a_scip_index_resolves_against_the_manifests_directory() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("corpora/s.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            format!(
                "name = \"s\"\n\
                 [[source]]\nkind = \"local\"\npath = \"/src/app\"\nscip = \"../app.scip\"\n\
                 [[source]]\nurl = \"https://example.com/r.git\"\ncommit = \"{}\"\nscip = \"/abs/r.scip\"\n\
                 [[source]]\nkind = \"local\"\npath = \"/src/other\"\n",
                "a".repeat(40)
            ),
        )
        .unwrap();
        let m = Manifest::load(&path).unwrap();
        let scips: Vec<Option<PathBuf>> = m
            .sources
            .iter()
            .map(|s| match s {
                Source::Git(g) => g.scip.clone(),
                Source::Local(l) => l.scip.clone(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            scips,
            [
                Some(dir.path().join("corpora/../app.scip")),
                Some(PathBuf::from("/abs/r.scip")),
                None
            ]
        );
        // A pin needs an index, and is 64 lowercase hex digits.
        let local = |extra: &str| {
            Manifest::parse(&format!(
                "name = \"p\"\n[[source]]\nkind = \"local\"\npath = \"/a\"\n{extra}"
            ))
        };
        let err = local(&format!("scip_sha256 = \"{}\"\n", "a".repeat(64))).unwrap_err();
        assert!(err.to_string().contains("scip_sha256"), "{err}");
        let err = local("scip = \"x.scip\"\nscip_sha256 = \"ABC\"\n").unwrap_err();
        assert!(err.to_string().contains("64 lowercase hex digits"), "{err}");
        assert!(
            local(&format!(
                "scip = \"x.scip\"\nscip_sha256 = \"{}\"\n",
                "a".repeat(64)
            ))
            .is_ok()
        );
        // A document has no SCIP index.
        let err = Manifest::parse(
            "name = \"d\"\n[[source]]\nkind = \"document\"\nname = \"x\"\nurl = \"https://x\"\n\
             sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\
             current = true\nscip = \"x.scip\"\n",
        )
        .unwrap_err();
        assert!(err.to_string().contains("scip"), "{err}");
    }

    #[test]
    fn load_reads_a_file() {
        let path =
            std::env::temp_dir().join(format!("codecite-manifest-{}.toml", std::process::id()));
        std::fs::write(&path, "name = \"from-file\"\n").unwrap();
        let m = Manifest::load(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        assert_eq!(m.name, "from-file");

        // A relative guidance path starts at the manifest's directory.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("corpora/g.toml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(
            &path,
            "name = \"g\"\n[[source]]\nkind = \"guidance\"\nname = \"r\"\npath = \"../RULES.md\"\n\
             [[source]]\nkind = \"guidance\"\nname = \"a\"\npath = \"/abs/RULES.md\"\n",
        )
        .unwrap();
        let m = Manifest::load(&path).unwrap();
        let paths: Vec<PathBuf> = m
            .sources
            .iter()
            .map(|s| match s {
                Source::Guidance(g) => g.path.clone().unwrap(),
                _ => unreachable!(),
            })
            .collect();
        assert_eq!(
            paths,
            [
                dir.path().join("corpora/../RULES.md"),
                PathBuf::from("/abs/RULES.md")
            ]
        );

        let err = Manifest::load(Path::new("/nonexistent/codecite.toml")).unwrap_err();
        assert!(matches!(err, crate::Error::Io(_)), "{err:?}");
    }

    fn git(commit: &str) -> String {
        manifest(&format!(
            "[[source]]\nname = \"client\"\nurl = \"u\"\ncommit = \"{commit}\"\n"
        ))
    }

    fn document(name: &str, sha256: &str, current: Option<bool>) -> String {
        let current = current
            .map(|c| format!("current = {c}\n"))
            .unwrap_or_default();
        format!(
            "[[source]]\nkind = \"document\"\nname = \"{name}\"\nurl = \"u\"\n\
             sha256 = \"{sha256}\"\n{current}"
        )
    }

    #[test]
    fn include_generated_defaults_off_and_parses() {
        let generated = |m: &Manifest| match &m.sources[..] {
            [Source::Git(g), Source::Local(l)] => (g.include_generated, l.include_generated),
            other => panic!("{other:?}"),
        };
        let both = |extra: &str| {
            Manifest::parse(&format!(
                "name = \"p\"\n[[source]]\nurl = \"u\"\ncommit = \"{COMMIT}\"\n{extra}\
                 [[source]]\nkind = \"local\"\npath = \"/a\"\n{extra}"
            ))
        };
        assert_eq!(generated(&both("").unwrap()), (false, false));
        assert_eq!(
            generated(&both("include_generated = true\n").unwrap()),
            (true, true)
        );
        let err = both("include_generate = true\n").unwrap_err();
        assert!(
            err.to_string().contains("unknown field `include_generate`"),
            "{err}"
        );
    }

    #[test]
    fn max_file_size_defaults_off_and_parses_bytes_or_units() {
        let sizes = |m: &Manifest| match &m.sources[..] {
            [Source::Git(g), Source::Local(l)] => (g.max_file_size, l.max_file_size),
            other => panic!("{other:?}"),
        };
        let both = |extra: &str| {
            Manifest::parse(&format!(
                "name = \"p\"\n[[source]]\nurl = \"u\"\ncommit = \"{COMMIT}\"\n{extra}\
                 [[source]]\nkind = \"local\"\npath = \"/a\"\n{extra}"
            ))
        };
        assert_eq!(sizes(&both("").unwrap()), (None, None));
        for (value, bytes) in [
            ("4096", 4096),
            ("\"4096\"", 4096),
            ("\"12 B\"", 12),
            ("\"512 KiB\"", 512 * 1024),
            ("\"100MiB\"", 100 * 1024 * 1024),
            ("\"0.5 GiB\"", 512 * 1024 * 1024),
            ("\"100 MB\"", 100_000_000),
            ("\"1GB\"", 1_000_000_000),
            ("\"1.005 KB\"", 1005),
            ("\".5 KB\"", 500),
        ] {
            let m = both(&format!("max_file_size = {value}\n")).unwrap();
            assert_eq!(sizes(&m), (Some(bytes), Some(bytes)), "{value}");
        }
        for value in [
            "0",
            "-1",
            "\"0 MiB\"",
            "\"100 mb\"",
            "\"1.5 GB\"",
            "\"MiB\"",
            "\"1 GiB\"",
            &(crate::MAX_FILE_SIZE_LIMIT + 1).to_string(),
            "1.5",
            "\"1.0005 KB\"",
            "\"1. KB\"",
            "\". KB\"",
            "\"1.2.3 KB\"",
        ] {
            let err = both(&format!("max_file_size = {value}\n")).unwrap_err();
            assert!(err.to_string().contains("max_file_size"), "{value}: {err}");
        }
    }

    #[test]
    fn bad_commits_are_errors() {
        for commit in [
            &COMMIT[..39],
            &format!("{COMMIT}0"),
            &COMMIT.to_uppercase(),
            &format!("{}g", &COMMIT[..39]),
            "main",
        ] {
            let err = Manifest::parse(&git(commit)).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!(
                    "source `client`: `commit` must be 40 lowercase hex digits, got {commit:?}"
                )
            );
        }
        assert!(Manifest::parse(&git(COMMIT)).is_ok());
    }

    #[test]
    fn bad_sha256_is_an_error() {
        for sha in [&SHA256[..63], &SHA256.to_uppercase(), "sha256:abc"] {
            let err =
                Manifest::parse(&manifest(&document("rfc9449", sha, Some(true)))).unwrap_err();
            assert_eq!(
                err.to_string(),
                format!("source `rfc9449`: `sha256` must be 64 lowercase hex digits, got {sha:?}")
            );
        }
    }

    #[test]
    fn several_current_versions_are_an_error() {
        let other = SHA256.replace('0', "f");
        let text = manifest(&format!(
            "{}{}",
            document("rfc7234", SHA256, Some(true)),
            document("rfc7234", &other, Some(true)),
        ));
        let err = Manifest::parse(&text).unwrap_err();
        assert_eq!(
            err.to_string(),
            "document `rfc7234`: 2 versions have `current = true`; mark exactly one"
        );
    }

    #[test]
    fn no_current_version_is_an_error() {
        let other = SHA256.replace('0', "f");
        for text in [
            manifest(&document("core", SHA256, None)),
            manifest(&format!(
                "{}{}",
                document("core", SHA256, Some(false)),
                document("core", &other, None)
            )),
        ] {
            let err = Manifest::parse(&text).unwrap_err();
            assert_eq!(
                err.to_string(),
                "document `core`: no version has `current = true`; mark exactly one"
            );
        }
    }

    #[test]
    fn one_current_version_among_several_is_valid() {
        let other = SHA256.replace('0', "f");
        let m = Manifest::parse(&manifest(&format!(
            "{}{}",
            document("core", SHA256, Some(false)),
            document("core", &other, Some(true)),
        )))
        .unwrap();
        assert_eq!(m.sources.len(), 2);
    }

    #[test]
    fn a_version_pinned_twice_is_an_error() {
        let text = manifest(&format!(
            "{}{}",
            document("core", SHA256, Some(true)),
            document("core", SHA256, Some(false)),
        ));
        let err = Manifest::parse(&text).unwrap_err();
        assert_eq!(
            err.to_string(),
            format!("document `core`: sha256 {SHA256} is pinned twice; remove one")
        );
    }

    #[test]
    fn parses_a_guidance_source() {
        let m = Manifest::parse(&manifest(
            "[[source]]\nkind = \"guidance\"\nname = \"house-rules\"\npath = \"/srv/app/RULES.md\"\n\
             aliases = [\"House Rules\"]\nscope = { languages = [\"python\"] }\n\
             [source.rules.\"3.1\"]\npaths = [\"app/**/handlers/*.py\"]\nimports = [\"requests\"]\n",
        ))
        .unwrap();
        let Source::Guidance(rules) = &m.sources[0] else {
            panic!("{:?}", m.sources[0])
        };
        assert_eq!(rules.path.as_deref(), Some(Path::new("/srv/app/RULES.md")));
        assert_eq!(rules.scope.languages, ["python"]);
        let scope = &rules.rules["3.1"];
        assert_eq!(scope.paths, ["app/**/handlers/*.py"]);
        assert_eq!(scope.imports, ["requests"]);
        assert!(rules.as_document().is_none());
        assert_eq!(m.sources[0].name(), Some("house-rules"));

        let m = Manifest::parse(&manifest(&format!(
            "[[source]]\nkind = \"guidance\"\nname = \"g\"\nurl = \"https://x/R.md\"\nsha256 = \"{SHA256}\"\n"
        )))
        .unwrap();
        let Source::Guidance(rules) = &m.sources[0] else {
            panic!()
        };
        let doc = rules.as_document().unwrap();
        assert_eq!(
            (doc.url.as_str(), doc.sha256.as_str(), doc.current),
            ("https://x/R.md", SHA256, true)
        );
    }

    #[test]
    fn a_guidance_source_needs_one_origin() {
        let want = "source `g`: a guidance source needs `path` or `url`, not both, and `url` needs `sha256`";
        for origin in [
            String::new(),
            "url = \"u\"\n".to_owned(),
            format!("path = \"/a\"\nurl = \"u\"\nsha256 = \"{SHA256}\"\n"),
        ] {
            let err = Manifest::parse(&manifest(&format!(
                "[[source]]\nkind = \"guidance\"\nname = \"g\"\n{origin}"
            )))
            .unwrap_err();
            assert_eq!(err.to_string(), want, "{origin:?}");
        }
        // A file may be pinned too.
        let pinned = Manifest::parse(&manifest(&format!(
            "[[source]]\nkind = \"guidance\"\nname = \"g\"\npath = \"/a\"\nsha256 = \"{SHA256}\"\n"
        )))
        .unwrap();
        let Source::Guidance(rules) = &pinned.sources[0] else {
            panic!()
        };
        assert!(rules.as_document().is_none());
        let err = Manifest::parse(&manifest(
            "[[source]]\nkind = \"guidance\"\nname = \"g\"\nurl = \"u\"\nsha256 = \"abc\"\n",
        ))
        .unwrap_err();
        assert!(
            err.to_string()
                .contains("`sha256` must be 64 lowercase hex digits"),
            "{err}"
        );
    }

    #[test]
    fn guidance_scopes_are_checked() {
        let base = "[[source]]\nkind = \"guidance\"\nname = \"g\"\npath = \"/a\"\n";
        let err = Manifest::parse(&manifest(&format!(
            "{base}scope = {{ paths = [\"a/[\"] }}\n"
        )))
        .unwrap_err();
        assert!(
            err.to_string()
                .starts_with("source `g`: in `scope`, invalid glob \"a/[\""),
            "{err}"
        );
        let err = Manifest::parse(&manifest(&format!(
            "{base}[source.rules.\"2\"]\nlanguages = [\"c#\"]\n"
        )))
        .unwrap_err();
        assert!(
            err.to_string()
                .starts_with("source `g`: in `rules.\"2\"`, unknown language \"c#\""),
            "{err}"
        );
        // Not canonical, and an appendix's number, which no rule has.
        for number in ["03", "A", "A.1"] {
            let err = Manifest::parse(&manifest(&format!("{base}[source.rules.\"{number}\"]\n")))
                .unwrap_err();
            assert!(
                err.to_string()
                    .contains("`rules` must be keyed by rule numbers"),
                "{err}"
            );
        }
        let err = Manifest::parse(&manifest(&format!(
            "{base}[source.rules.\"1\"]\nglobs = []\n"
        )))
        .unwrap_err();
        assert!(err.to_string().contains("unknown field `globs`"), "{err}");
    }

    #[test]
    fn git_and_local_sources_take_role_globs() {
        let m = Manifest::parse(&manifest(&format!(
            "[[source]]\nurl = \"u\"\ncommit = \"{COMMIT}\"\n\
             [source.roles]\ntest = [\"spec/**\", \"**/*_spec.rb\"]\nexample = []\n\
             docs = [\"notes/**\"]\n\
             [[source]]\nkind = \"local\"\npath = \"/a\"\n\
             [source.roles]\nexample = [\"playground/**\"]\n\
             [[source]]\nkind = \"local\"\npath = \"/b\"\n"
        )))
        .unwrap();
        let Source::Git(git) = &m.sources[0] else {
            panic!("{:?}", m.sources[0])
        };
        assert_eq!(
            git.roles,
            RoleGlobs {
                test: Some(vec!["spec/**".into(), "**/*_spec.rb".into()]),
                example: Some(vec![]),
                docs: Some(vec!["notes/**".into()]),
            }
        );
        let Source::Local(local) = &m.sources[1] else {
            panic!("{:?}", m.sources[1])
        };
        assert_eq!(
            local.roles,
            RoleGlobs {
                example: Some(vec!["playground/**".into()]),
                ..RoleGlobs::default()
            }
        );
        let Source::Local(plain) = &m.sources[2] else {
            panic!("{:?}", m.sources[2])
        };
        assert!(plain.roles.is_default());
    }

    #[test]
    fn role_globs_are_checked() {
        let base = "[[source]]\nkind = \"local\"\nname = \"me\"\npath = \"/a\"\n";
        let err = Manifest::parse(&manifest(&format!(
            "{base}[source.roles]\ntests = [\"t/**\"]\n"
        )))
        .unwrap_err();
        assert!(err.to_string().contains("unknown field `tests`"), "{err}");

        let err = Manifest::parse(&manifest(&format!(
            "{base}[source.roles]\nexample = [\"ok/**\"]\ntest = [\"a/[b\"]\n"
        )))
        .unwrap_err();
        assert!(
            err.to_string()
                .starts_with("source `me`: in `roles.test`, invalid role glob \"a/[b\""),
            "{err}"
        );

        let err = Manifest::parse(&manifest(&format!(
            "[[source]]\nkind = \"document\"\nname = \"rfc\"\nurl = \"u\"\n\
             sha256 = \"{SHA256}\"\ncurrent = true\n\
             [source.roles]\ntest = []\n"
        )))
        .unwrap_err();
        assert!(err.to_string().contains("unknown field `roles`"), "{err}");

        let err = Manifest::parse(&manifest(
            "[[source]]\nkind = \"guidance\"\nname = \"g\"\npath = \"/a\"\n\
             [source.roles]\ntest = []\n",
        ))
        .unwrap_err();
        assert!(err.to_string().contains("unknown field `roles`"), "{err}");
    }

    #[test]
    fn use_and_license_keys_are_ignored_by_the_index_parser() {
        // They belong to codecite-policy, which reads the same text.
        let m = Manifest::parse(&format!(
            "name = \"test\"\n[policy]\nlicense = true\n\
             [[source]]\nurl = \"u\"\ncommit = \"{COMMIT}\"\nuse = \"quote\"\nlicense = \"MIT\"\n\
             [[source]]\nkind = \"local\"\npath = \"/a\"\nuse = \"excluded\"\n\
             [[source]]\nkind = \"document\"\nname = \"d\"\nurl = \"u\"\nsha256 = \"{SHA256}\"\n\
             current = true\nlicense = \"IETF Trust\"\n\
             [[source]]\nkind = \"guidance\"\nname = \"g\"\npath = \"/r.md\"\nuse = \"quote\"\n"
        ))
        .unwrap();
        assert_eq!(m.sources.len(), 4);

        // An unknown key is still refused.
        let err = Manifest::parse(&manifest(&format!(
            "[[source]]\nurl = \"u\"\ncommit = \"{COMMIT}\"\nuse = \"quote\"\ncolour = 1\n"
        )))
        .unwrap_err();
        assert!(err.to_string().contains("unknown field `colour`"), "{err}");
    }

    #[test]
    fn the_repositorys_corpora_parse() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../corpora");
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "toml") {
                let text = std::fs::read_to_string(&path).unwrap();
                if let Err(err) = Manifest::parse(&text) {
                    panic!("{}: {err}", path.display());
                }
            }
        }
    }
}
