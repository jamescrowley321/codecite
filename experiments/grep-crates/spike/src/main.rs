//! Spike: does grepping with ripgrep's library crates close the gap to `rg`?
//!
//! Every mode answers the same question as `codecite grep <corpus> -F <pattern> --limit N`:
//! the first N matching lines of the current documents, in index order (source id, then
//! path). Modes differ only in where the text comes from and what scans it:
//!
//! - `sqlite-lines`: today's algorithm. Text from `document_text`, one document at a time in
//!   index order, `regex::Regex::is_match` on each line.
//! - `sqlite-searcher`: the same reads, scanned by `grep-searcher` a whole text at a time.
//! - `sqlite-searcher-par`: as `sqlite-searcher`, documents in ordered batches across threads,
//!   each thread with its own read-only connection.
//! - `sqlite-rowid`: every text read in rowid order (storage order) by one thread and scanned
//!   by `grep-searcher`; matches sorted into index order afterwards. No early stop.
//! - `tree`: the indexed paths, read from the working tree by `grep-searcher`, one thread.
//! - `tree-par`: as `tree`, in ordered batches across threads.
//!
//! Output: one `path<TAB>line<TAB>text` row per match on stdout.

use std::cell::RefCell;
use std::io::Write;
use std::path::{Path, PathBuf};

use grep_regex::RegexMatcher;
use grep_searcher::sinks::UTF8;
use grep_searcher::{MmapChoice, Searcher, SearcherBuilder};
use rayon::prelude::*;
use rusqlite::{Connection, OpenFlags};

struct Args {
    mode: String,
    db: PathBuf,
    tree: PathBuf,
    pattern: String,
    limit: usize,
    threads: usize,
    batch: usize,
    sqlite_mmap: i64,
    mmap_files: bool,
}

fn parse_args() -> Args {
    let mut it = std::env::args().skip(1);
    let mode = it.next().expect("mode");
    let mut args = Args {
        mode,
        db: PathBuf::new(),
        tree: PathBuf::new(),
        pattern: String::new(),
        limit: 5,
        threads: 0,
        batch: 256,
        sqlite_mmap: 0,
        mmap_files: false,
    };
    while let Some(flag) = it.next() {
        let mut value = || it.next().unwrap_or_else(|| panic!("{flag} needs a value"));
        match flag.as_str() {
            "--db" => args.db = value().into(),
            "--tree" => args.tree = value().into(),
            "--pattern" => args.pattern = value(),
            "--limit" => args.limit = value().parse().expect("limit"),
            "--threads" => args.threads = value().parse().expect("threads"),
            "--batch" => args.batch = value().parse().expect("batch"),
            "--sqlite-mmap" => args.sqlite_mmap = value().parse().expect("sqlite-mmap"),
            "--mmap-files" => args.mmap_files = true,
            other => panic!("unknown flag {other}"),
        }
    }
    args
}

#[derive(Clone)]
struct Doc {
    id: i64,
    path: String,
}

type Hits = Vec<(u64, String)>;

fn open(args: &Args) -> Connection {
    let conn = Connection::open_with_flags(
        &args.db,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .expect("open corpus");
    if args.sqlite_mmap > 0 {
        conn.pragma_update(None, "mmap_size", args.sqlite_mmap)
            .expect("mmap_size");
    }
    conn
}

/// The current documents in index order, as `codecite grep` lists them.
fn docs(conn: &Connection) -> Vec<Doc> {
    let mut stmt = conn
        .prepare(
            "SELECT d.id, d.path FROM document d JOIN source s ON s.id = d.source_id
             WHERE s.is_current ORDER BY s.id, d.path",
        )
        .unwrap();
    stmt.query_map([], |row| {
        Ok(Doc {
            id: row.get(0)?,
            path: row.get(1)?,
        })
    })
    .unwrap()
    .collect::<rusqlite::Result<_>>()
    .unwrap()
}

fn text(conn: &Connection, id: i64) -> String {
    conn.prepare_cached("SELECT text FROM document_text WHERE document_id = ?1")
        .unwrap()
        .query_row([id], |row| row.get(0))
        .unwrap()
}

/// `codecite`'s `file_lines`: split on `\n`, drop one trailing newline and each `\r`.
fn file_lines(text: &str) -> Vec<&str> {
    if text.is_empty() {
        return Vec::new();
    }
    let text = text.strip_suffix('\n').unwrap_or(text);
    text.split('\n')
        .map(|line| line.strip_suffix('\r').unwrap_or(line))
        .collect()
}

fn trim_line(line: &str) -> String {
    let line = line.strip_suffix('\n').unwrap_or(line);
    line.strip_suffix('\r').unwrap_or(line).to_owned()
}

fn searcher(args: &Args) -> Searcher {
    let mut b = SearcherBuilder::new();
    b.line_number(true);
    if args.mmap_files {
        // SAFETY: a spike; the indexed tree is not modified while it runs.
        b.memory_map(unsafe { MmapChoice::auto() });
    }
    b.build()
}

fn search_slice(s: &mut Searcher, m: &RegexMatcher, text: &str, limit: usize) -> Hits {
    let mut hits = Vec::new();
    s.search_slice(
        m,
        text.as_bytes(),
        UTF8(|n, line| {
            hits.push((n, trim_line(line)));
            Ok(hits.len() < limit)
        }),
    )
    .unwrap();
    hits
}

fn search_path(s: &mut Searcher, m: &RegexMatcher, path: &Path, limit: usize) -> Hits {
    let mut hits = Vec::new();
    s.search_path(
        m,
        path,
        UTF8(|n, line| {
            hits.push((n, trim_line(line)));
            Ok(hits.len() < limit)
        }),
    )
    .unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    hits
}

/// Runs `per_doc` over `docs` in ordered batches across threads, stopping after the batch in
/// which the ordered prefix reaches `limit`.
fn ordered_par(
    docs: &[Doc],
    limit: usize,
    batch: usize,
    per_doc: impl Fn(&Doc) -> Hits + Sync,
) -> Vec<(String, u64, String)> {
    let mut out = Vec::new();
    for chunk in docs.chunks(batch.max(1)) {
        let found: Vec<Hits> = chunk.par_iter().map(&per_doc).collect();
        for (doc, hits) in chunk.iter().zip(found) {
            for (n, line) in hits {
                if out.len() == limit {
                    return out;
                }
                out.push((doc.path.clone(), n, line));
            }
        }
        if out.len() >= limit {
            break;
        }
    }
    out
}

fn main() {
    let args = parse_args();
    if args.threads > 0 {
        rayon::ThreadPoolBuilder::new()
            .num_threads(args.threads)
            .build_global()
            .unwrap();
    }
    let matcher = RegexMatcher::new_line_matcher(&regex::escape(&args.pattern)).unwrap();
    let conn = open(&args);
    let docs = docs(&conn);
    let limit = args.limit;
    let mut out: Vec<(String, u64, String)> = Vec::new();

    match args.mode.as_str() {
        "sqlite-lines" => {
            let re = regex::Regex::new(&regex::escape(&args.pattern)).unwrap();
            'docs: for doc in &docs {
                let text = text(&conn, doc.id);
                for (n, line) in (1..).zip(file_lines(&text)) {
                    if out.len() >= limit {
                        break 'docs;
                    }
                    if re.is_match(line) {
                        out.push((doc.path.clone(), n, line.to_owned()));
                    }
                }
            }
        }
        "sqlite-searcher" => {
            let mut s = searcher(&args);
            for doc in &docs {
                let text = text(&conn, doc.id);
                for (n, line) in search_slice(&mut s, &matcher, &text, limit - out.len()) {
                    out.push((doc.path.clone(), n, line));
                }
                if out.len() >= limit {
                    break;
                }
            }
        }
        "sqlite-searcher-par" => {
            thread_local! {
                static CONN: RefCell<Option<Connection>> = const { RefCell::new(None) };
            }
            out = ordered_par(&docs, limit, args.batch, |doc| {
                CONN.with(|cell| {
                    let mut cell = cell.borrow_mut();
                    let conn = cell.get_or_insert_with(|| open(&args));
                    let text = text(conn, doc.id);
                    search_slice(&mut searcher(&args), &matcher, &text, limit)
                })
            });
        }
        "sqlite-rowid" => {
            let order: std::collections::HashMap<i64, usize> =
                docs.iter().enumerate().map(|(i, d)| (d.id, i)).collect();
            let mut s = searcher(&args);
            let mut found: Vec<(usize, u64, String)> = Vec::new();
            let mut stmt = conn
                .prepare("SELECT document_id, text FROM document_text ORDER BY document_id")
                .unwrap();
            let mut rows = stmt.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                let id: i64 = row.get(0).unwrap();
                let Some(&i) = order.get(&id) else { continue };
                let text = row.get_ref(1).unwrap().as_str().unwrap();
                for (n, line) in search_slice(&mut s, &matcher, text, limit) {
                    found.push((i, n, line));
                }
            }
            found.sort_by_key(|(i, n, _)| (*i, *n));
            found.truncate(limit);
            out = found
                .into_iter()
                .map(|(i, n, line)| (docs[i].path.clone(), n, line))
                .collect();
        }
        "tree" => {
            let mut s = searcher(&args);
            for doc in &docs {
                let path = args.tree.join(&doc.path);
                for (n, line) in search_path(&mut s, &matcher, &path, limit - out.len()) {
                    out.push((doc.path.clone(), n, line));
                }
                if out.len() >= limit {
                    break;
                }
            }
        }
        "tree-par" => {
            out = ordered_par(&docs, limit, args.batch, |doc| {
                let path = args.tree.join(&doc.path);
                search_path(&mut searcher(&args), &matcher, &path, limit)
            });
        }
        other => panic!("unknown mode {other}"),
    }

    let stdout = std::io::stdout();
    let mut w = std::io::BufWriter::new(stdout.lock());
    for (path, n, line) in out {
        writeln!(w, "{path}\t{n}\t{line}").unwrap();
    }
}
