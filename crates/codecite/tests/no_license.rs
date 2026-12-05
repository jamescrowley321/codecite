//! Licensing lives in `codecite-policy` alone: no other crate's source or
//! tests name a license class.

use std::fs;
use std::path::{Path, PathBuf};

/// What would show a license class reaching a crate other than
/// `codecite-policy`. Split so this file doesn't match itself.
const NEEDLES: [&str; 3] = [
    concat!("license", "_class"),
    concat!("License", "Class"),
    concat!("APPROACH", "_ONLY"),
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
        if krate.file_name().is_some_and(|n| n == "codecite-policy") {
            continue;
        }
        for dir in ["src", "tests"] {
            files(&krate.join(dir), &mut scanned);
        }
    }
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
