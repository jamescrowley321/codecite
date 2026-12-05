//! Licensing lives in `codecite-policy` alone: no other crate's source or
//! tests name a license class, outside the allowlist below.

use std::fs;
use std::path::{Path, PathBuf};

/// What would show a license class reaching a crate other than
/// `codecite-policy`.
const NEEDLES: [&str; 3] = ["license_class", "LicenseClass", "APPROACH_ONLY"];

/// Paths under `crates/` that may name a license class, and why.
const ALLOWED: [&str; 3] = [
    // The crate that owns licensing.
    "codecite-policy",
    // Old migrations created the columns that 0019 drops.
    "codecite-core/migrations",
    // Its old-schema fixtures fill the class column, NOT NULL before
    // version 17, and it includes 0017 by name.
    "codecite-core/src/store.rs",
];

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

#[test]
fn no_license_reaches_the_core() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut scanned = Vec::new();
    for krate in fs::read_dir(crates).unwrap() {
        let krate = krate.unwrap().path();
        for dir in ["src", "tests"] {
            files(&krate.join(dir), &mut scanned);
        }
    }
    let this = Path::new(file!()).file_name().unwrap();
    scanned.retain(|path| {
        let relative = path.strip_prefix(crates).unwrap();
        // This file names what it looks for.
        path.file_name() != Some(this)
            && !ALLOWED.iter().any(|allowed| relative.starts_with(allowed))
    });
    assert!(!scanned.is_empty());
    let hits: Vec<String> = scanned
        .iter()
        .filter_map(|path| {
            let text = String::from_utf8_lossy(&fs::read(path).unwrap()).into_owned();
            NEEDLES
                .iter()
                .find(|needle| text.contains(**needle))
                .map(|needle| format!("{}: {needle}", path.display()))
        })
        .collect();
    assert!(hits.is_empty(), "{hits:#?}");
}
