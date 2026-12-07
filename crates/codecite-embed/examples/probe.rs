//! Fetches the pinned model into a cache (over HTTPS the first time) and
//! times it: model load, then seconds per 1k texts, as the spike's
//! `costprobe.py` measured ONNX.
//!
//! Usage: `cargo run --release -p codecite-embed --example probe -- <cache dir> [texts.json [vectors.json]]`
//! where `texts.json` is a JSON array of strings; `vectors.json`, if given,
//! receives their int8 vectors. `CODECITE_EMBED_BUDGET` sets the batch
//! token budget, and `CODECITE_PROBE_QUERY` the query it embeds. The peak
//! RSS (`VmHWM`) is printed at the end on Linux.

use std::path::PathBuf;
use std::time::{Duration, Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args_os().skip(1);
    let cache = PathBuf::from(args.next().ok_or("usage: probe <cache dir> [texts.json]")?);
    let fetch = |url: &str| {
        eprintln!("fetching {url}");
        codecite_index::download(url, codecite_embed::MAX_FILE_SIZE, Duration::from_secs(600))
            .map_err(codecite_embed::Error::download)
    };
    let start = Instant::now();
    let mut model = codecite_embed::load(&cache, &fetch)?;
    if let Some(budget) = std::env::var_os("CODECITE_EMBED_BUDGET") {
        let budget = budget.to_str().ok_or("CODECITE_EMBED_BUDGET")?.parse()?;
        model = model.with_token_budget(budget);
    }
    println!("load_s={:.2}", start.elapsed().as_secs_f64());

    let start = Instant::now();
    let text = std::env::var("CODECITE_PROBE_QUERY")
        .unwrap_or_else(|_| "parse a JSON config file".to_owned());
    let query = model.embed_query(&text)?;
    println!(
        "query_ms={:.1} dim={}",
        start.elapsed().as_secs_f64() * 1000.0,
        query.len()
    );

    if let Some(path) = args.next() {
        let texts: Vec<String> = serde_json::from_slice(&std::fs::read(path)?)?;
        let texts: Vec<&str> = texts.iter().map(String::as_str).collect();
        model.embed(&texts[..8.min(texts.len())])?; // warm up, as costprobe does
        let start = Instant::now();
        let vectors = model.embed(&texts)?;
        let seconds = start.elapsed().as_secs_f64();
        let load = std::fs::read_to_string("/proc/loadavg").unwrap_or_default();
        println!(
            "n={} s_per_1k={:.1} load={} cpus={} peak_rss_kib={}",
            texts.len(),
            seconds / texts.len() as f64 * 1000.0,
            load.split_whitespace().next().unwrap_or("?"),
            std::thread::available_parallelism().map_or(0, |n| n.get()),
            std::fs::read_to_string("/proc/self/status")
                .ok()
                .and_then(|s| s
                    .lines()
                    .find(|l| l.starts_with("VmHWM:"))
                    .map(str::to_owned))
                .and_then(|l| l.split_whitespace().nth(1).map(str::to_owned))
                .unwrap_or_else(|| "?".into()),
        );
        if let Some(out) = args.next() {
            std::fs::write(out, serde_json::to_vec(&vectors)?)?;
        }
    }
    Ok(())
}
