//! The manifest's license settings: `[policy] license`, and each source's
//! `use` and `license`. Every other key belongs to the index crate.

use std::collections::{BTreeMap, BTreeSet};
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
    /// The value written in the manifest and stored in `source.license_class`.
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

/// One source's license settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SourcePolicy {
    /// The license as the manifest writes it.
    pub license: Option<String>,
    /// The source's `use`.
    pub class: Option<LicenseClass>,
}

/// The manifest's license settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Policy {
    /// Whether the manifest opted in with `[policy] license = true`.
    pub license: bool,
    /// Each named source's settings, by name. Versions of a document share
    /// a name, and the last one's settings are the ones kept here.
    pub sources: BTreeMap<String, SourcePolicy>,
    /// The names any `[[source]]` entry marks `use = "excluded"`.
    excluded: BTreeSet<String>,
}

/// Why a manifest's license settings are refused.
///
/// `Display` is written by hand: thiserror treats a field named `source` as
/// the error's cause, and these are names, not errors.
#[derive(Debug, PartialEq, Eq)]
pub enum PolicyError {
    /// A source sets `use` or `license` without the opt-in.
    NotOptedIn {
        /// The source's name.
        source: String,
    },

    /// A source says `use = "excluded"` but has no `name`, which is how the
    /// index knows which source to skip.
    ExcludedUnnamed {
        /// The source's place in the manifest, as `#<n>`.
        source: String,
    },

    /// A source says `use = "adapt"`, but its `license` can't be met
    /// without a copyleft or source-available license.
    AdaptForbidden {
        /// The source's name.
        source: String,
        /// The license as written.
        license: String,
        /// The licenses in it that forbid adapting.
        forbidding: Vec<String>,
    },

    /// The manifest is not valid TOML for these keys.
    Toml(String),
}

impl fmt::Display for PolicyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotOptedIn { source } => write!(
                f,
                "source {source}: `use` and `license` need `[policy] license = true` in the manifest"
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
            Self::Toml(message) => write!(f, "manifest: {message}"),
        }
    }
}

impl std::error::Error for PolicyError {}

#[derive(Deserialize)]
struct RawManifest {
    #[serde(default)]
    policy: Option<PolicyTable>,
    #[serde(default)]
    source: Vec<RawSource>,
}

#[derive(Deserialize)]
struct PolicyTable {
    #[serde(default)]
    license: bool,
}

#[derive(Deserialize)]
struct RawSource {
    name: Option<String>,
    #[serde(rename = "use")]
    class: Option<LicenseClass>,
    license: Option<String>,
}

impl Policy {
    /// Reads the license settings from a manifest's text, ignoring every
    /// other key.
    pub fn from_manifest(text: &str) -> Result<Policy, PolicyError> {
        let raw: RawManifest =
            toml::from_str(text).map_err(|e| PolicyError::Toml(e.to_string()))?;
        let license = raw.policy.is_some_and(|p| p.license);
        let mut sources = BTreeMap::new();
        let mut excluded = BTreeSet::new();
        for (i, s) in raw.source.into_iter().enumerate() {
            let label = s.name.clone().unwrap_or_else(|| format!("#{}", i + 1));
            if s.class.is_none() && s.license.is_none() {
                continue;
            }
            if !license {
                return Err(PolicyError::NotOptedIn { source: label });
            }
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
            if s.class == Some(LicenseClass::Excluded) && s.name.is_none() {
                return Err(PolicyError::ExcludedUnnamed { source: label });
            }
            if let Some(name) = s.name {
                if s.class == Some(LicenseClass::Excluded) {
                    excluded.insert(name.clone());
                }
                sources.insert(
                    name,
                    SourcePolicy {
                        license: s.license,
                        class: s.class,
                    },
                );
            }
        }
        Ok(Policy {
            license,
            sources,
            excluded,
        })
    }

    /// The names of sources whose class is `Excluded`: a name is skipped
    /// when any entry with it is excluded, so another version of the same
    /// document never lets it back in.
    pub fn skipped(&self) -> BTreeSet<String> {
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

    const BASE: &str = "name = \"x\"\n[[source]]\nname = \"a\"\nkind = \"local\"\npath = \".\"\n";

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
        assert_eq!(err, PolicyError::NotOptedIn { source: "a".into() });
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
        assert_eq!(p.skipped(), BTreeSet::from(["a".to_owned()]));
    }

    #[test]
    fn excluded_wins_over_a_same_named_version() {
        let text = "[policy]\nlicense = true\n\
            [[source]]\nname = \"rfc\"\nuse = \"excluded\"\n\
            [[source]]\nname = \"rfc\"\nuse = \"quote\"\n";
        let p = Policy::from_manifest(text).unwrap();
        assert_eq!(p.skipped(), BTreeSet::from(["rfc".to_owned()]));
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
                source: "#1".into()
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
                if source == "a" && *forbidding == ["GPL-3.0-only"]),
            "{err:?}"
        );
        assert_eq!(
            err.to_string(),
            "source a: `use` is \"adapt\", but `license` \"MIT AND GPL-3.0-only\" needs \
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
}
