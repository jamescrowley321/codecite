//! `codecite add`: appends git sources to a corpus manifest, each pinned at
//! its remote's current commit, keeping every comment and the layout of
//! what the manifest already says.

use std::fs;
use std::io::{self, ErrorKind, Write as _};
use std::path::Path;

use crate::{Clones, Error, GitSource, Manifest, Source, remote_head};

/// Finds the license in a checkout, as an SPDX expression; the same shape
/// as `codecite_policy::Detector`, which `codecite add` passes under the
/// license policy.
pub type Detector = fn(&Path) -> io::Result<Option<String>>;

/// One URL [`add_sources`] handled.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Added {
    /// The repository URL as given.
    pub url: String,
    /// The pinned commit; for a skipped URL, the manifest's pin.
    pub commit: String,
    /// The SPDX ID of the license the detector found in the checkout.
    /// `None` with no detector, when it recognised no license, and for a
    /// skipped URL.
    pub license: Option<String>,
    /// Already in the manifest, so left as it was.
    pub skipped: bool,
}

/// Adds each URL in `urls` to the manifest at `path` as a git source, pinned
/// at the remote's current commit. With `detect`, each source gets the
/// `license` it finds in the checkout, when it finds one.
///
/// A missing manifest is created for `corpus`. A URL already in the manifest
/// is skipped. The checkouts go through `clones`, so the next index run finds
/// them. A failure on any URL writes nothing.
pub fn add_sources(
    path: &Path,
    corpus: &str,
    urls: &[String],
    clones: &Clones,
    detect: Option<Detector>,
) -> crate::Result<Vec<Added>> {
    let mut text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == ErrorKind::NotFound => format!("name = {}\n", quote(corpus)),
        Err(err) => return Err(err.into()),
    };
    let manifest = Manifest::parse(&text)?;
    if manifest.name != corpus {
        return Err(Error::WrongCorpus {
            path: path.to_owned(),
            expected: corpus.to_owned(),
            found: manifest.name,
        });
    }

    // What the manifest already pins, by URL; each URL added joins it, so a
    // URL given twice is added once.
    let mut present: Vec<Added> = manifest
        .sources
        .iter()
        .filter_map(|source| match source {
            Source::Git(git) => Some(Added {
                url: git.url.clone(),
                commit: git.commit.clone(),
                license: None,
                skipped: true,
            }),
            _ => None,
        })
        .collect();
    let mut added = Vec::with_capacity(urls.len());
    for url in urls {
        if let Some(pinned) = present.iter().find(|p| &p.url == url) {
            added.push(Added {
                skipped: true,
                ..pinned.clone()
            });
            continue;
        }
        let commit = remote_head(url)?;
        let license = {
            // The checkout holds the clone's lock until it drops at the end
            // of this block.
            let checkout = clones.checkout(&GitSource {
                name: None,
                url: url.clone(),
                commit: commit.clone(),
                include: Vec::new(),
                exclude: Vec::new(),
                scip: None,
                scip_sha256: None,
                roles: Default::default(),
                include_generated: false,
                max_file_size: None,
            })?;
            // Only the SPDX ID goes in the manifest; a `use` is left for
            // the owner to set if they want one.
            match detect {
                Some(detect) => detect(checkout.path())?,
                None => None,
            }
        };
        if !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&source_table(url, &commit, license.as_deref()));
        let entry = Added {
            url: url.clone(),
            commit,
            license,
            skipped: false,
        };
        present.push(entry.clone());
        added.push(entry);
    }
    if added.iter().all(|a| a.skipped) && path.exists() {
        return Ok(added);
    }

    // Never write a manifest `index` would refuse.
    Manifest::parse(&text)?;
    write_atomically(path, &text)?;
    Ok(added)
}

/// The `[[source]]` table for one git source, after a blank line.
fn source_table(url: &str, commit: &str, license: Option<&str>) -> String {
    let mut table = format!(
        "\n[[source]]\nkind = \"git\"\nurl = {}\ncommit = {}\n",
        quote(url),
        quote(commit)
    );
    if let Some(spdx) = license {
        table.push_str(&format!("license = {}\n", quote(spdx)));
    }
    table
}

/// `s` as a TOML string, escaped so any URL stays valid TOML.
fn quote(s: &str) -> String {
    toml::Value::String(s.to_owned()).to_string()
}

/// Replaces `path` with `text` through a temporary file in the same
/// directory and a rename, so a reader sees the old file or the new one.
fn write_atomically(path: &Path, text: &str) -> crate::Result<()> {
    let dir = match path.parent() {
        Some(dir) if !dir.as_os_str().is_empty() => dir,
        _ => Path::new("."),
    };
    fs::create_dir_all(dir)?;
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    file.write_all(text.as_bytes())?;
    file.as_file().sync_all()?;
    file.persist(path).map_err(|err| err.error)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_repo::{Remote, Repo};

    const MIT: &str = "MIT License\n";

    /// A detector that finds MIT in every checkout.
    fn finds_mit(_: &Path) -> std::io::Result<Option<String>> {
        Ok(Some("MIT".into()))
    }

    /// A remote whose default branch holds `files`; returns it and its head.
    fn remote(files: &[(&str, &str)]) -> (Remote, String) {
        let repo = Repo::new();
        let mut paths = Vec::new();
        for (name, contents) in files {
            repo.write(name, contents);
            paths.push(*name);
        }
        repo.commit_all(&paths);
        let remote = Remote::new();
        let commit = repo.push(&remote, "main");
        remote.set_head("main");
        (remote, commit)
    }

    struct Setup {
        dir: tempfile::TempDir,
        clones: Clones,
    }

    impl Setup {
        fn new() -> Self {
            let dir = tempfile::tempdir().unwrap();
            let clones = Clones::new(dir.path().join("repos"));
            Setup { dir, clones }
        }

        fn manifest(&self) -> std::path::PathBuf {
            self.dir.path().join("corpora/demo.toml")
        }

        fn add(&self, urls: &[String]) -> crate::Result<Vec<Added>> {
            add_sources(&self.manifest(), "demo", urls, &self.clones, None)
        }

        fn add_detecting(&self, urls: &[String]) -> crate::Result<Vec<Added>> {
            add_sources(
                &self.manifest(),
                "demo",
                urls,
                &self.clones,
                Some(finds_mit),
            )
        }
    }

    fn git_sources(manifest: &Manifest) -> Vec<&GitSource> {
        manifest
            .sources
            .iter()
            .filter_map(|s| match s {
                Source::Git(git) => Some(git),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn add_creates_a_missing_manifest_with_pinned_sources() {
        let (mit, mit_commit) = remote(&[("LICENSE", MIT), ("a.rs", "fn a() {}\n")]);
        let (bare, bare_commit) = remote(&[("a.rs", "fn a() {}\n")]);
        let setup = Setup::new();

        let added = setup.add(&[mit.url(), bare.url()]).unwrap();

        assert_eq!(
            added,
            [
                Added {
                    url: mit.url(),
                    commit: mit_commit.clone(),
                    license: None,
                    skipped: false,
                },
                Added {
                    url: bare.url(),
                    commit: bare_commit.clone(),
                    license: None,
                    skipped: false,
                },
            ]
        );
        let manifest = Manifest::load(&setup.manifest()).unwrap();
        assert_eq!(manifest.name, "demo");
        let git = git_sources(&manifest);
        assert_eq!(git.len(), 2);
        assert_eq!(
            (git[0].url.as_str(), git[0].commit.as_str()),
            (mit.url().as_str(), mit_commit.as_str())
        );
        assert_eq!(git[1].commit, bare_commit);
        // The clone is where the next index run looks for it.
        assert!(setup.clones.path(&mit.url()).join("LICENSE").is_file());
    }

    #[test]
    fn add_without_a_detector_writes_no_license() {
        let (mit, _) = remote(&[("LICENSE", MIT)]);
        let setup = Setup::new();

        let added = setup.add(&[mit.url()]).unwrap();

        assert_eq!(added[0].license, None);
        let text = fs::read_to_string(setup.manifest()).unwrap();
        assert!(
            !text
                .lines()
                .any(|l| l.starts_with("license") || l.starts_with("use")),
            "{text}"
        );
    }

    #[test]
    fn add_with_a_detector_writes_its_license() {
        let (mit, _) = remote(&[("LICENSE", MIT)]);
        let setup = Setup::new();

        let added = setup.add_detecting(&[mit.url()]).unwrap();

        assert_eq!(added[0].license.as_deref(), Some("MIT"));
        let text = fs::read_to_string(setup.manifest()).unwrap();
        assert!(text.ends_with("license = \"MIT\"\n"), "{text}");
        // `add` proposes no `use`: the owner sets one only to restrict how
        // agents may use a source.
        assert!(!text.lines().any(|l| l.starts_with("use")), "{text}");
        // The index parser takes the key it leaves to the policy.
        assert_eq!(git_sources(&Manifest::parse(&text).unwrap()).len(), 1);
    }

    #[test]
    fn add_keeps_an_existing_manifest_byte_for_byte() {
        let (mit, _) = remote(&[("LICENSE", MIT)]);
        let setup = Setup::new();
        let before = "# Hand-written notes.\nname = \"demo\"\n\n[[source]]\n\
                      kind = \"document\"   # a spec\nname = \"rfc\"\n\
                      url = \"https://example.com/rfc.txt\"\n\
                      sha256 = \"0000000000000000000000000000000000000000000000000000000000000000\"\n\
                      current = true\nuse = \"quote\"\n";
        fs::create_dir_all(setup.manifest().parent().unwrap()).unwrap();
        fs::write(setup.manifest(), before).unwrap();

        setup.add(&[mit.url()]).unwrap();

        let after = fs::read_to_string(setup.manifest()).unwrap();
        assert!(after.starts_with(before), "{after}");
        assert!(after[before.len()..].starts_with("\n[[source]]\nkind = \"git\"\n"));
        assert_eq!(Manifest::parse(&after).unwrap().sources.len(), 2);
    }

    #[test]
    fn add_skips_a_url_already_in_the_manifest() {
        let (mit, commit) = remote(&[("LICENSE", MIT)]);
        let setup = Setup::new();
        setup.add(&[mit.url()]).unwrap();
        let before = fs::read_to_string(setup.manifest()).unwrap();

        let added = setup.add(&[mit.url()]).unwrap();

        assert_eq!(
            added,
            [Added {
                url: mit.url(),
                commit,
                license: None,
                skipped: true,
            }]
        );
        assert_eq!(fs::read_to_string(setup.manifest()).unwrap(), before);
    }

    #[test]
    fn add_writes_nothing_when_one_url_fails() {
        let (mit, _) = remote(&[("LICENSE", MIT)]);
        let setup = Setup::new();
        let missing = format!("file://{}/nowhere", setup.dir.path().display());

        assert!(setup.add(&[mit.url(), missing.clone()]).is_err());
        assert!(!setup.manifest().exists());

        fs::create_dir_all(setup.manifest().parent().unwrap()).unwrap();
        fs::write(setup.manifest(), "name = \"demo\"\n").unwrap();
        assert!(setup.add(&[mit.url(), missing]).is_err());
        assert_eq!(
            fs::read_to_string(setup.manifest()).unwrap(),
            "name = \"demo\"\n"
        );
    }

    #[test]
    fn add_refuses_a_manifest_for_another_corpus() {
        let (mit, _) = remote(&[("LICENSE", MIT)]);
        let setup = Setup::new();
        fs::create_dir_all(setup.manifest().parent().unwrap()).unwrap();
        fs::write(setup.manifest(), "name = \"other\"\n").unwrap();

        let err = setup.add(&[mit.url()]).unwrap_err();

        assert!(
            matches!(&err, Error::WrongCorpus { expected, found, .. }
                if expected == "demo" && found == "other"),
            "{err:?}"
        );
    }

    #[test]
    fn add_takes_a_repeated_url_once() {
        let (mit, _) = remote(&[("LICENSE", MIT)]);
        let setup = Setup::new();

        let added = setup.add(&[mit.url(), mit.url()]).unwrap();

        assert_eq!(added.len(), 2);
        assert!(!added[0].skipped && added[1].skipped);
        let manifest = Manifest::load(&setup.manifest()).unwrap();
        assert_eq!(git_sources(&manifest).len(), 1);
    }
}
