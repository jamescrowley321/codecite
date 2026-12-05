//! The manifest's license settings: `[policy] license`, and each source's
//! `use` and `license`. Every other key belongs to the index crate.

use std::collections::BTreeSet;
use std::fmt;
use std::io;
use std::path::Path;

use serde::Deserialize;

use crate::license::{detect_license, forbids_adapting};

/// How agents may use a source (`use` in the manifest).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LicenseClass {
    /// May adapt code, keeping attribution and the license notice.
    Adapt,
    /// Describe the approach in your own words; never copy code.
    ApproachOnly,
    /// Normative text: quote it exactly with its pinned citation.
    Quote,
    /// Not indexed.
    Excluded,
}

impl LicenseClass {
    /// The value the manifest writes as the source's `use`.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Adapt => "adapt",
            Self::ApproachOnly => "approach_only",
            Self::Quote => "quote",
            Self::Excluded => "excluded",
        }
    }
}

/// Finds a checkout's license: its SPDX expression, when a license file matched.
pub type Detector = fn(&Path) -> io::Result<Option<String>>;

/// The manifest's license settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Policy {
    /// Whether the manifest opted in with `[policy] license = true`.
    pub license: bool,
    /// The `(kind, name)` of every `[[source]]` entry marked
    /// `use = "excluded"`.
    excluded: BTreeSet<(String, String)>,
}

/// Why a manifest's license settings are refused. A source is named as
/// the index names it in errors: `` `name` ``, `` `url` `` or `` `path` ``,
/// the first it gives, else `#n`, its place in the manifest.
///
/// `Display` is written by hand: thiserror treats a field named `source` as
/// the error's cause, and these are names, not errors.
#[derive(Debug, PartialEq, Eq)]
pub enum PolicyError {
    /// Sources set `use` or `license` without the opt-in.
    NotOptedIn {
        /// Every such source, in manifest order.
        sources: Vec<String>,
    },

    /// A source says `use = "excluded"` but has no `name`, which is how the
    /// index knows which source to skip.
    ExcludedUnnamed {
        /// The source.
        source: String,
    },

    /// A source says `use = "adapt"`, but its `license` can't be met
    /// without a copyleft or source-available license.
    AdaptForbidden {
        /// The source.
        source: String,
        /// The license as written.
        license: String,
        /// The licenses in it that forbid adapting.
        forbidding: Vec<String>,
    },

    /// A source's `use`, `license`, `name` or `kind` is not a value the
    /// policy reads, such as an unknown `use`.
    Source {
        /// The source.
        source: String,
        /// What is wrong with it.
        message: String,
    },

    /// The manifest is not valid TOML for these keys, or `[policy]` holds
    /// a key it doesn't know.
    Toml(String),
}

impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotOptedIn { sources } => write!(
                f,
                "{} {}: `use` and `license` need `[policy] license = true` in the manifest, or remove them",
                if sources.len() == 1 {
                    "source"
                } else {
                    "sources"
                },
                sources.join(", ")
            ),
            Self::ExcludedUnnamed { source } => write!(
                f,
                "source {source}: `use = \"excluded\"` needs a `name`, so the index knows which source to skip"
            ),
            Self::AdaptForbidden {
                source,
                license,
                forbidding,
            } => write!(
                f,
                "source {source}: `use` is \"adapt\", but `license` {license:?} needs {}, which keeps code from being adapted; use \"approach_only\", or leave `license` out for a source you hold the rights to",
                forbidding.join(", ")
            ),
            Self::Source { source, message } => write!(f, "source {source}: {message}"),
            Self::Toml(message) => write!(f, "manifest: {message}"),
        }
    }
}

impl std::error::Error for PolicyError {}

#[derive(Deserialize)]
struct RawManifest {
    #[serde(default)]
    policy: Option<PolicyTable>,
    /// Each source is read on its own, so an error can name it.
    #[serde(default)]
    source: Vec<toml::Table>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyTable {
    #[serde(default)]
    license: bool,
}

/// The keys of a `[[source]]` the policy reads; the index crate reads the
/// rest.
#[derive(Deserialize)]
struct RawSource {
    /// `git` when the manifest leaves it out, as the index reads it.
    #[serde(default = "git")]
    kind: String,
    name: Option<String>,
    #[serde(rename = "use")]
    class: Option<LicenseClass>,
    license: Option<String>,
}

fn git() -> String {
    "git".to_owned()
}

/// Names a source in errors as the index crate's manifest parser does:
/// `` `name` ``, `` `url` `` or `` `path` ``, the first that holds a string,
/// else `#n` (1-based).
fn label(index: usize, table: &toml::Table) -> String {
    ["name", "url", "path"]
        .into_iter()
        .find_map(|key| table.get(key)?.as_str())
        .map_or_else(|| format!("#{}", index + 1), |s| format!("`{s}`"))
}

impl Policy {
    /// Reads the license settings from a manifest's text, ignoring every
    /// other key.
    ///
    /// # Errors
    ///
    /// [`PolicyError`]: every source that sets `use` or `license` without
    /// the opt-in, together; else the first source the opt-in refuses.
    pub fn from_manifest(text: &str) -> Result<Policy, PolicyError> {
        let raw: RawManifest =
            toml::from_str(text).map_err(|e| PolicyError::Toml(e.to_string()))?;
        let license = raw.policy.is_some_and(|p| p.license);
        let mut sources = Vec::with_capacity(raw.source.len());
        for (i, table) in raw.source.into_iter().enumerate() {
            let label = label(i, &table);
            let source = RawSource::deserialize(table).map_err(|e| PolicyError::Source {
                source: label.clone(),
                // toml ends its message with a newline and puts the key on its own line.
                message: e.to_string().trim_end().replace('\n', " "),
            })?;
            if source.class.is_some() || source.license.is_some() {
                sources.push((label, source));
            }
        }
        if !license && !sources.is_empty() {
            return Err(PolicyError::NotOptedIn {
                sources: sources.into_iter().map(|(label, _)| label).collect(),
            });
        }
        let mut excluded = BTreeSet::new();
        for (label, s) in sources {
            if s.class == Some(LicenseClass::Adapt)
                && let Some(text) = s.license.as_deref()
                && let Some(forbidding) = forbids_adapting(text)
            {
                return Err(PolicyError::AdaptForbidden {
                    source: label,
                    license: text.to_owned(),
                    forbidding,
                });
            }
            if s.class == Some(LicenseClass::Excluded) {
                let Some(name) = s.name else {
                    return Err(PolicyError::ExcludedUnnamed { source: label });
                };
                excluded.insert((s.kind, name));
            }
        }
        Ok(Policy { license, excluded })
    }

    /// The `(kind, name)` of each source whose class is `Excluded`, for
    /// the index to skip. Versions of a document share a kind and a name,
    /// so excluding one skips them all; a source of another kind with the
    /// same name is not skipped.
    pub fn skipped(&self) -> BTreeSet<(String, String)> {
        self.excluded.clone()
    }

    /// A license detector, only when the manifest opted in.
    pub fn detector(&self) -> Option<Detector> {
        self.license.then_some(detect_spdx as Detector)
    }
}

fn detect_spdx(dir: &Path) -> io::Result<Option<String>> {
    Ok(detect_license(dir)?.spdx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skip(kind: &str, name: &str) -> (String, String) {
        (kind.to_owned(), name.to_owned())
    }

    const BASE: &str = "[[source]]\nname = \"a\"\nkind = \"local\"\npath = \".\"\n";

    #[test]
    fn no_policy_table_and_no_use_is_off() {
        let p = Policy::from_manifest(BASE).unwrap();
        assert!(!p.license);
        assert!(p.skipped().is_empty());
        assert!(p.detector().is_none());
    }

    #[test]
    fn use_without_policy_is_refused() {
        let err = Policy::from_manifest(&format!("{BASE}use = \"quote\"\n")).unwrap_err();
        assert_eq!(
            err,
            PolicyError::NotOptedIn {
                sources: vec!["`a`".into()]
            }
        );
        assert!(err.to_string().contains("[policy] license = true"), "{err}");
    }

    #[test]
    fn license_without_policy_is_refused() {
        let err = Policy::from_manifest(&format!("{BASE}license = \"MIT\"\n")).unwrap_err();
        assert!(matches!(err, PolicyError::NotOptedIn { .. }), "{err:?}");
    }

    #[test]
    fn excluded_sources_are_skipped() {
        let text = format!("[policy]\nlicense = true\n{BASE}use = \"excluded\"\n");
        let p = Policy::from_manifest(&text).unwrap();
        assert_eq!(p.skipped(), BTreeSet::from([skip("local", "a")]));
    }

    #[test]
    fn excluded_wins_over_a_same_named_version() {
        let text = "[policy]\nlicense = true\n\
            [[source]]\nname = \"rfc\"\nuse = \"excluded\"\n\
            [[source]]\nname = \"rfc\"\nuse = \"quote\"\n";
        let p = Policy::from_manifest(text).unwrap();
        assert_eq!(p.skipped(), BTreeSet::from([skip("git", "rfc")]));
    }

    #[test]
    fn excluded_without_a_name_is_refused() {
        // The index skips sources by name, so an unnamed excluded source
        // would be indexed.
        let text = "[policy]\nlicense = true\n\
            [[source]]\nurl = \"https://example.com/lib.git\"\nuse = \"excluded\"\n";
        let err = Policy::from_manifest(text).unwrap_err();
        assert_eq!(
            err,
            PolicyError::ExcludedUnnamed {
                source: "`https://example.com/lib.git`".into()
            }
        );
        assert!(err.to_string().contains("`name`"), "{err}");
    }

    #[test]
    fn adapt_forbidden_license_is_refused() {
        let text = format!(
            "[policy]\nlicense = true\n{BASE}license = \"MIT AND GPL-3.0-only\"\nuse = \"adapt\"\n"
        );
        let err = Policy::from_manifest(&text).unwrap_err();
        assert!(
            matches!(&err, PolicyError::AdaptForbidden { source, forbidding, .. }
                if source == "`a`" && *forbidding == ["GPL-3.0-only"]),
            "{err:?}"
        );
        assert_eq!(
            err.to_string(),
            "source `a`: `use` is \"adapt\", but `license` \"MIT AND GPL-3.0-only\" needs \
             GPL-3.0-only, which keeps code from being adapted; use \"approach_only\", or \
             leave `license` out for a source you hold the rights to"
        );

        // A license that names a copyleft id beside other text is refused too.
        let text = format!(
            "[policy]\nlicense = true\n{BASE}license = \"GPL-3.0-only AND IETF Trust\"\nuse = \"adapt\"\n"
        );
        assert!(matches!(
            Policy::from_manifest(&text),
            Err(PolicyError::AdaptForbidden { .. })
        ));
    }

    #[test]
    fn detector_only_when_opted_in() {
        let on = Policy::from_manifest("[policy]\nlicense = true\n").unwrap();
        assert!(on.detector().is_some());
        let off = Policy::from_manifest("[policy]\nlicense = false\n").unwrap();
        assert!(off.detector().is_none());
    }

    #[test]
    fn every_source_without_the_opt_in_is_named_in_one_error() {
        let text = "[[source]]\nname = \"a\"\nuse = \"quote\"\n\
            [[source]]\nname = \"b\"\n\
            [[source]]\nurl = \"https://example.com/lib.git\"\nlicense = \"MIT\"\n\
            [[source]]\nkind = \"local\"\npath = \"/src/app\"\nuse = \"adapt\"\n\
            [[source]]\nuse = \"quote\"\n";
        let err = Policy::from_manifest(text).unwrap_err();
        assert_eq!(
            err,
            PolicyError::NotOptedIn {
                sources: vec![
                    "`a`".into(),
                    "`https://example.com/lib.git`".into(),
                    "`/src/app`".into(),
                    "#5".into(),
                ]
            }
        );
        assert_eq!(
            err.to_string(),
            "sources `a`, `https://example.com/lib.git`, `/src/app`, #5: `use` and `license` \
             need `[policy] license = true` in the manifest, or remove them"
        );
    }

    #[test]
    fn one_source_without_the_opt_in_reads_in_the_singular() {
        let err = Policy::from_manifest(&format!("{BASE}use = \"quote\"\n")).unwrap_err();
        assert_eq!(
            err.to_string(),
            "source `a`: `use` and `license` need `[policy] license = true` in the manifest, \
             or remove them"
        );
    }

    #[test]
    fn excluded_without_a_name_is_labelled_by_its_path_or_place() {
        let text = "[policy]\nlicense = true\n\
            [[source]]\nkind = \"local\"\npath = \"/src/app\"\nuse = \"excluded\"\n";
        assert_eq!(
            Policy::from_manifest(text).unwrap_err(),
            PolicyError::ExcludedUnnamed {
                source: "`/src/app`".into()
            }
        );
        let text = "[policy]\nlicense = true\n[[source]]\nuse = \"excluded\"\n";
        assert_eq!(
            Policy::from_manifest(text).unwrap_err(),
            PolicyError::ExcludedUnnamed {
                source: "#1".into()
            }
        );
    }

    #[test]
    fn an_unknown_use_names_its_source() {
        let text = "[policy]\nlicense = true\n\
            [[source]]\nkind = \"local\"\nname = \"me\"\npath = \"/a\"\nuse = \"copy\"\n";
        let err = Policy::from_manifest(text).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("source `me`: unknown variant `copy`"),
            "{err}"
        );
        // Without the opt-in too: the typo is reported, not the opt-in.
        let err = Policy::from_manifest(&format!("{BASE}use = \"copy\"\n")).unwrap_err();
        assert!(
            err.to_string()
                .starts_with("source `a`: unknown variant `copy`"),
            "{err}"
        );
    }

    #[test]
    fn an_unknown_key_in_the_policy_table_is_refused() {
        let err = Policy::from_manifest("[policy]\nlicence = true\n").unwrap_err();
        assert!(matches!(err, PolicyError::Toml(_)), "{err:?}");
        assert!(err.to_string().contains("licence"), "{err}");
    }

    #[test]
    fn the_skip_set_keeps_each_source_kind_apart() {
        // A git source and a document may share a name; excluding one
        // never skips the other.
        let text = "[policy]\nlicense = true\n\
            [[source]]\nname = \"x\"\nurl = \"u\"\nuse = \"excluded\"\n\
            [[source]]\nkind = \"document\"\nname = \"x\"\nurl = \"d\"\nuse = \"quote\"\n\
            [[source]]\nkind = \"guidance\"\nname = \"g\"\npath = \"/r.md\"\nuse = \"excluded\"\n";
        let p = Policy::from_manifest(text).unwrap();
        assert_eq!(
            p.skipped(),
            BTreeSet::from([skip("git", "x"), skip("guidance", "g")])
        );
    }
}
