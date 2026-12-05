//! Licensing lives in `codecite-policy` alone: no other crate's source or
//! tests name a license class, outside the exemptions below.

use std::fs;
use std::path::{Path, PathBuf};

/// What would show a license class reaching a crate other than
/// `codecite-policy`.
const NEEDLES: [&str; 3] = ["license_class", "LicenseClass", "APPROACH_ONLY"];

/// The crate that owns licensing, scanned not at all.
const POLICY_CRATE: &str = "codecite-policy";

/// The file whose tests build old-schema corpus files, which fill the class
/// column (NOT NULL before version 17): only its text before its test
/// module is scanned.
const OLD_SCHEMA_FIXTURES: &str = "codecite-core/src/store.rs";

/// Where [`OLD_SCHEMA_FIXTURES`]'s test module starts.
const TEST_MODULE: &str = "#[cfg(test)]\nmod tests {";

/// Every file under `dir`, recursively.
fn files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files(&path, out);
        } else {
            out.push(path);
        }
    }
}

/// The text of `path` the scan reads: all of it, but for
/// [`OLD_SCHEMA_FIXTURES`], whose test module is left out, and without the
/// lines that include a migration by file name, since an old migration's
/// name says which column it changed.
fn scanned_text(relative: &Path, path: &Path) -> String {
    let text = String::from_utf8_lossy(&fs::read(path).unwrap()).into_owned();
    let text = if relative == Path::new(OLD_SCHEMA_FIXTURES) {
        let (production, _) = text
            .split_once(TEST_MODULE)
            .expect("store.rs has a test module");
        production.to_owned()
    } else {
        text
    };
    text.lines()
        .filter(|line| !line.contains("include_str!(\"../migrations/"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The needle each file's scanned text holds, as `<path>: <needle>`.
fn hits(text_of: impl Fn(&Path, &Path) -> String) -> Vec<String> {
    let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let crates = manifest_dir.parent().unwrap();
    // This file names what it looks for.
    let this = manifest_dir.join("tests").join("no_license.rs");
    let mut scanned = Vec::new();
    for krate in fs::read_dir(crates).unwrap() {
        let krate = krate.unwrap().path();
        for dir in ["src", "tests"] {
            files(&krate.join(dir), &mut scanned);
        }
    }
    scanned.retain(|path| {
        *path != this && !path.strip_prefix(crates).unwrap().starts_with(POLICY_CRATE)
    });
    assert!(
        scanned
            .iter()
            .any(|path| path.ends_with(OLD_SCHEMA_FIXTURES)),
        "{OLD_SCHEMA_FIXTURES} is not scanned"
    );
    scanned
        .iter()
        .filter_map(|path| {
            let text = text_of(path.strip_prefix(crates).unwrap(), path);
            NEEDLES
                .iter()
                .find(|needle| text.contains(**needle))
                .map(|needle| format!("{}: {needle}", path.display()))
        })
        .collect()
}

#[test]
fn no_license_reaches_the_core() {
    let hits = hits(scanned_text);
    assert!(hits.is_empty(), "{hits:#?}");
}

#[test]
fn the_old_schema_fixtures_are_exempt_only_in_the_test_module() {
    // Read whole, store.rs's fixtures are a hit: the exemption is what
    // keeps them out, so the rest of the file is still scanned.
    let hits = hits(|relative, path| {
        if relative == Path::new(OLD_SCHEMA_FIXTURES) {
            fs::read_to_string(path).unwrap()
        } else {
            scanned_text(relative, path)
        }
    });
    assert_eq!(hits.len(), 1, "{hits:#?}");
    assert!(hits[0].contains("store.rs"), "{hits:#?}");
}
