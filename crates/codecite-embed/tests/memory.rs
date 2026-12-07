//! Peak memory of loading the model and embedding 64 chunks of the full 512
//! tokens. This file holds one test, so its process's high-water mark is
//! this test's alone. It reads `/proc`, so it runs on Linux only.

#![cfg(target_os = "linux")]

use std::path::Path;

/// 1.5 times the peak measured when the bound was set (see the crate's
/// README).
const PEAK_RSS_BOUND_KIB: u64 = PEAK_MEASURED_KIB * 3 / 2;

/// The peak this test measured on Linux x86_64 when the bound was set
/// (release build, 2026-12-07).
const PEAK_MEASURED_KIB: u64 = 1_279_188;

/// The process's peak resident set (`VmHWM`), in KiB.
fn peak_rss_kib() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status.lines().find(|l| l.starts_with("VmHWM:")).unwrap();
    line.split_whitespace().nth(1).unwrap().parse().unwrap()
}

#[test]
#[ignore = "needs the model: set CODECITE_EMBED_MODEL_DIR"]
fn embedding_64_full_chunks_stays_under_the_memory_bound() {
    let dir = std::env::var_os("CODECITE_EMBED_MODEL_DIR")
        .expect("set CODECITE_EMBED_MODEL_DIR to a model cache to run this test");
    let offline = |url: &str| -> codecite_embed::Result<Vec<u8>> { panic!("{url} is not cached") };
    let model = codecite_embed::load(Path::new(&dir), &offline).unwrap();

    // Each text is well past 512 tokens, so every one is cut to the maximum.
    let texts: Vec<String> = (0..64)
        .map(|i| format!("chunk {i}: ") + &"fn parse_config(path: &Path) -> Config ".repeat(80))
        .collect();
    let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
    let vectors = model.embed(&texts).unwrap();
    assert_eq!(vectors.len(), 64);

    let peak = peak_rss_kib();
    eprintln!("peak RSS {peak} KiB");
    assert!(
        peak < PEAK_RSS_BOUND_KIB,
        "peak RSS {peak} KiB is past the bound {PEAK_RSS_BOUND_KIB} KiB"
    );
}
