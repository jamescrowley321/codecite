//! `codecite codegraph`: reads a repository's CodeGraph index
//! (`.codegraph/codegraph.db`) read-only, at query time. Nothing is copied
//! into a corpus: `experiments/graph-reuse/` found CodeGraph's stored
//! callers trustworthy but its callees and references not, and its schema
//! is CodeGraph's own, so codecite pins the schema versions it reads and
//! refuses the rest.

use std::collections::{BTreeMap, HashMap};
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context as _, bail};
use clap::{Args, Subcommand};
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags, OptionalExtension as _};
use serde::Serialize;
use serde_json::json;

use super::{escape_controls, to_stdout, write_json};

/// The CodeGraph schema versions codecite reads: `max(version)` of its
/// `schema_versions` table. CodeGraph 1.6 writes 9.
pub(crate) const SUPPORTED: &[i64] = &[9];

/// Where CodeGraph keeps its index, from the repository root.
const DB_PATH: &str = ".codegraph/codegraph.db";

/// The most results `--limit` allows.
const MAX_LIMIT: u32 = 10_000;

/// What `callees` says beside every answer.
const CALLEES_CAVEAT: &str = "CodeGraph's callees are often wrong (experiments/graph-reuse: \
precision 0.76; calls bind by bare name to unrelated definitions); check each one before \
relying on it. Its callers are the trustworthy direction.";

/// What `codecite codegraph --help` adds.
pub(crate) const HELP: &str = "Examples:
  codecite codegraph status
  codecite codegraph search \"token validate\"
  codecite codegraph callers validate_token
  codecite codegraph sql 'SELECT kind, count(*) FROM nodes GROUP BY kind'
Reads <repo>/.codegraph/codegraph.db read-only, found from --path (default: the
current directory) up to its git repository root. Supports CodeGraph schema
version 9. A result whose file changed since CodeGraph indexed it says `stale`.";

/// `codecite codegraph`'s subcommands.
#[derive(Subcommand)]
pub(crate) enum CodegraphCommand {
    /// Print the index's path, schema version, counts of files, nodes by
    /// kind and edges by kind, how many files changed since, and when it
    /// was last indexed.
    #[command(after_long_help = "Examples:
  codecite codegraph status
  codecite codegraph status --path ~/src/myrepo --json")]
    Status(Common),
    /// Print the index's tables and their columns, as SQLite reports them.
    #[command(after_long_help = "Examples:
  codecite codegraph schema
Output: one line per table: <name>(<column> <type>, ...), virtual tables marked.")]
    Schema(Common),
    /// Search CodeGraph's symbols by name, qualified name, docstring and
    /// signature, ranked by its full-text index.
    #[command(after_long_help = "Examples:
  codecite codegraph search validate
  codecite codegraph search \"token issuer\" --kind function --kind method
Output: a header `N result(s) for <query>`, then one line each:
  <path>:<start>-<end> · <kind> <qualified name>[ · stale]")]
    Search(SearchArgs),
    /// Print the symbols that call a symbol, from CodeGraph's `calls`
    /// edges, with each call site's line.
    #[command(after_long_help = "Examples:
  codecite codegraph callers validate_token
  codecite codegraph callers 'Client::validate' --json
Output: a header `N caller(s) of <kind> <qualified name> (<citation>)`, then one
line per caller:
  <path>:<start>-<end> · <kind> <qualified name>[ · stale] · calls at L<line> (<confidence>), ...")]
    Callers(WalkArgs),
    /// Print the symbols a symbol calls, from CodeGraph's `calls` edges.
    /// Less reliable than callers; every answer says so.
    #[command(after_long_help = "Examples:
  codecite codegraph callees login
Output: a header `N callee(s) of <kind> <qualified name> (<citation>)`, a `note:`
line on how far CodeGraph's callees can be trusted, then one line per callee:
  <path>:<start>-<end> · <kind> <qualified name>[ · stale] · called at L<line> (<confidence>), ...")]
    Callees(WalkArgs),
    /// Run one read-only SQL statement against the index and print its
    /// rows, for exploring the schema by hand.
    #[command(after_long_help = "Examples:
  codecite codegraph sql 'SELECT kind, count(*) FROM edges GROUP BY kind'
  codecite codegraph sql 'PRAGMA table_info(nodes)'
Only SELECT, WITH, VALUES, EXPLAIN and the pragmas that read are run; a write,
ATTACH, DETACH, VACUUM or more than one statement is refused.
Output: a tab-separated header of column names, then one line per row.")]
    Sql(SqlArgs),
}

/// The options every subcommand takes.
#[derive(Args)]
pub(crate) struct Common {
    /// Where to look for `.codegraph/codegraph.db`: this directory and each
    /// one above it up to its git repository root [default: the current
    /// directory].
    #[arg(long, value_name = "DIR")]
    path: Option<PathBuf>,
    /// Print the result as JSON.
    #[arg(long)]
    json: bool,
}

/// `codecite codegraph search`'s arguments.
#[derive(Args)]
pub(crate) struct SearchArgs {
    /// The words to search for. FTS5 syntax is not interpreted: each word
    /// matches as a prefix, and a symbol must match every word.
    query: String,
    /// Keep only symbols of this kind (`function`, `method`, `class`,
    /// `import`, ...); repeat for several. Without it, every kind but
    /// `import` and `file`.
    #[arg(long, value_name = "KIND")]
    kind: Vec<String>,
    /// At most this many results.
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=i64::from(MAX_LIMIT)))]
    limit: u32,
    #[command(flatten)]
    common: Common,
}

/// `codecite codegraph callers|callees`'s arguments.
#[derive(Args)]
pub(crate) struct WalkArgs {
    /// The symbol: a CodeGraph node ID (`function:3f2a...`), else a
    /// qualified name (`Client::validate`) or a name (`validate`). A name
    /// several symbols share is an error listing them.
    symbol: String,
    /// At most this many callers or callees.
    #[arg(long, default_value_t = 50, value_parser = clap::value_parser!(u32).range(1..=i64::from(MAX_LIMIT)))]
    limit: u32,
    #[command(flatten)]
    common: Common,
}

/// `codecite codegraph sql`'s arguments.
#[derive(Args)]
pub(crate) struct SqlArgs {
    /// One read-only SQL statement.
    statement: String,
    /// At most this many rows.
    #[arg(long, default_value_t = 100, value_parser = clap::value_parser!(u32).range(1..=i64::from(MAX_LIMIT)))]
    limit: u32,
    #[command(flatten)]
    common: Common,
}

/// Runs a `codecite codegraph` subcommand.
pub(crate) fn run(command: &CodegraphCommand) -> anyhow::Result<()> {
    match command {
        CodegraphCommand::Status(common) => status(common),
        CodegraphCommand::Schema(common) => schema(common),
        CodegraphCommand::Search(args) => search(args),
        CodegraphCommand::Callers(args) => walk(args, Direction::Callers),
        CodegraphCommand::Callees(args) => walk(args, Direction::Callees),
        CodegraphCommand::Sql(args) => sql(args),
    }
}

/// An open CodeGraph index.
struct Index {
    /// The database file.
    path: PathBuf,
    /// The directory holding `.codegraph`, which `files.path` is relative
    /// to.
    root: PathBuf,
    db: Connection,
    version: i64,
    /// Each file's size and mtime in milliseconds as CodeGraph indexed it,
    /// loaded on first use, and whether it has changed since.
    stale: HashMap<String, bool>,
}

/// Finds `.codegraph/codegraph.db` from `start` up to its git repository
/// root: the first directory holding `.git`.
fn find(start: &Path) -> anyhow::Result<PathBuf> {
    let start = start
        .canonicalize()
        .with_context(|| format!("reading {}", start.display()))?;
    for dir in start.ancestors() {
        let db = dir.join(DB_PATH);
        if db.is_file() {
            return Ok(db);
        }
        if dir.join(".git").exists() {
            break;
        }
    }
    bail!(
        "no CodeGraph index here: no {DB_PATH} in {} or above it up to its repository root",
        escape_controls(&start.display().to_string())
    )
}

impl Index {
    /// Finds and opens the index read-only, and checks its schema version.
    fn open(common: &Common) -> anyhow::Result<Index> {
        let start = match &common.path {
            Some(path) => path.clone(),
            None => std::env::current_dir().context("reading the current directory")?,
        };
        let path = find(&start)?;
        let root = path
            .parent()
            .and_then(Path::parent)
            .map(Path::to_path_buf)
            .unwrap_or_default();
        let shown = escape_controls(&path.display().to_string());
        // SQLITE_OPEN_READ_ONLY is `mode=ro`.
        let db = Connection::open_with_flags(
            &path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .with_context(|| format!("opening {shown} read-only"))?;
        db.execute_batch("PRAGMA query_only = ON; PRAGMA trusted_schema = OFF;")?;
        // No ATTACH: the statement fails before it opens any file.
        db.set_limit(rusqlite::limits::Limit::SQLITE_LIMIT_ATTACHED, 0)?;
        db.busy_timeout(std::time::Duration::from_secs(5))?;
        let has_versions: bool = db.query_row(
            "SELECT count(*) > 0 FROM sqlite_schema WHERE type = 'table' AND name = 'schema_versions'",
            [],
            |row| row.get(0),
        )
        .with_context(|| format!("reading {shown}"))?;
        if !has_versions {
            bail!("{shown} is not a CodeGraph index: it has no schema_versions table");
        }
        let version: Option<i64> =
            db.query_row("SELECT max(version) FROM schema_versions", [], |row| {
                row.get(0)
            })?;
        let supported = SUPPORTED
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let Some(version) = version.filter(|v| SUPPORTED.contains(v)) else {
            let found = version.map_or_else(|| "none".to_owned(), |v| v.to_string());
            bail!(
                "{shown} has CodeGraph schema version {found}; codecite supports {supported}. \
                 Nothing is guessed: use a CodeGraph release that writes a supported version, \
                 or a codecite that reads this one"
            );
        };
        Ok(Index {
            path,
            root,
            db,
            version,
            stale: HashMap::new(),
        })
    }

    /// Loads every file's recorded size and mtime and compares each with
    /// the checkout, once.
    fn load_files(&mut self) -> anyhow::Result<()> {
        if !self.stale.is_empty() {
            return Ok(());
        }
        let mut stmt = self
            .db
            .prepare("SELECT path, size, modified_at FROM files")?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, f64>(2)?,
            ))
        })?;
        for row in rows {
            let (path, size, modified) = row?;
            let changed = changed(&self.root.join(&path), size, modified);
            self.stale.insert(path, changed);
        }
        Ok(())
    }

    /// Whether `path` changed since CodeGraph indexed it: a different size
    /// or mtime, gone, or not in CodeGraph's `files` table at all.
    fn is_stale(&mut self, path: &str) -> anyhow::Result<bool> {
        self.load_files()?;
        Ok(self.stale.get(path).copied().unwrap_or(true))
    }

    /// The node `symbol` names: an ID, else a qualified name or a name.
    /// Several is an error listing them; none is an error.
    fn resolve(&mut self, symbol: &str) -> anyhow::Result<Node> {
        let mut found = self.nodes("id = ?1", symbol)?;
        if found.is_empty() {
            // A qualified name and a name together: a top-level `run` and a
            // method `Client::run` are both `run`, and neither wins.
            found = self.nodes(
                "(qualified_name = ?1 OR name = ?1) AND kind NOT IN ('import', 'file')",
                symbol,
            )?;
        }
        match found.len() {
            0 => bail!(
                "no CodeGraph symbol `{}`; try `codecite codegraph search {}`",
                escape_controls(symbol),
                escape_controls(symbol)
            ),
            1 => {
                let mut node = found.remove(0);
                node.stale = self.is_stale(&node.path)?;
                Ok(node)
            }
            n => {
                let mut text = format!(
                    "`{}` names {n} CodeGraph symbols; ask again with one of their IDs or qualified names:",
                    escape_controls(symbol)
                );
                for node in &found {
                    text.push_str(&format!(
                        "\n  {} · {} · {} {}",
                        escape_controls(&node.id),
                        escape_controls(&node.citation),
                        escape_controls(&node.kind),
                        escape_controls(&node.qualified_name)
                    ));
                }
                bail!(text)
            }
        }
    }

    /// The nodes matching `filter`, with `?1` bound to `value`, ordered by
    /// place.
    fn nodes(&self, filter: &str, value: &str) -> anyhow::Result<Vec<Node>> {
        let mut stmt = self.db.prepare(&format!(
            "SELECT {NODE_COLUMNS} FROM nodes WHERE {filter} ORDER BY file_path, start_line, id"
        ))?;
        let rows = stmt.query_map([value], Node::from_row)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }
}

/// Whether the file at `path` differs from the size and mtime (in
/// milliseconds since the epoch) CodeGraph recorded.
fn changed(path: &Path, size: i64, modified_ms: f64) -> bool {
    let Ok(meta) = std::fs::metadata(path) else {
        return true;
    };
    if u64::try_from(size).ok() != Some(meta.len()) {
        return true;
    }
    let Some(now_ms) = meta
        .modified()
        .ok()
        .and_then(|at| at.duration_since(UNIX_EPOCH).ok())
        .map(|since| since.as_secs_f64() * 1000.0)
    else {
        return true;
    };
    (now_ms - modified_ms).abs() >= 1.0
}

/// The `nodes` columns [`Node::from_row`] reads.
const NODE_COLUMNS: &str = "id, kind, name, qualified_name, file_path, start_line, end_line";

/// A CodeGraph symbol, cited.
#[derive(Serialize, Clone)]
struct Node {
    id: String,
    kind: String,
    name: String,
    qualified_name: String,
    path: String,
    start_line: i64,
    end_line: i64,
    /// `path:start-end`, or `path:line` for one line.
    citation: String,
    /// The file changed since CodeGraph indexed it.
    stale: bool,
}

impl Node {
    fn from_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<Node> {
        let path: String = row.get(4)?;
        let start_line: i64 = row.get(5)?;
        let end_line: i64 = row.get(6)?;
        let citation = if start_line == end_line {
            format!("{path}:{start_line}")
        } else {
            format!("{path}:{start_line}-{end_line}")
        };
        Ok(Node {
            id: row.get(0)?,
            kind: row.get(1)?,
            name: row.get(2)?,
            qualified_name: row.get(3)?,
            path,
            start_line,
            end_line,
            citation,
            stale: false,
        })
    }

    /// `<citation> · <kind> <qualified name>[ · stale]`, escaped.
    fn line(&self) -> String {
        format!(
            "{} · {} {}{}",
            escape_controls(&self.citation),
            escape_controls(&self.kind),
            escape_controls(&self.qualified_name),
            if self.stale { " · stale" } else { "" }
        )
    }
}

/// `codecite codegraph status`.
fn status(common: &Common) -> anyhow::Result<()> {
    let mut index = Index::open(common)?;
    let counts = |sql: &str| -> anyhow::Result<BTreeMap<String, i64>> {
        let mut stmt = index.db.prepare(sql)?;
        let rows = stmt.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    };
    let nodes = counts("SELECT kind, count(*) FROM nodes GROUP BY kind")?;
    let edges = counts("SELECT kind, count(*) FROM edges GROUP BY kind")?;
    let files: i64 = index
        .db
        .query_row("SELECT count(*) FROM files", [], |row| row.get(0))?;
    let indexed_at: Option<String> = index
        .db
        .query_row(
            "SELECT strftime('%Y-%m-%dT%H:%M:%SZ', max(indexed_at) / 1000, 'unixepoch') FROM files",
            [],
            |row| row.get(0),
        )
        .optional()?
        .flatten();
    index.load_files()?;
    let stale_files = index.stale.values().filter(|&&stale| stale).count();
    let path = index.path.display().to_string();
    to_stdout(|out| {
        if common.json {
            return write_json(
                out,
                json!({
                    "path": path,
                    "schema_version": index.version,
                    "files": files,
                    "stale_files": stale_files,
                    "nodes": nodes,
                    "edges": edges,
                    "indexed_at": indexed_at,
                }),
            );
        }
        let list = |counts: &BTreeMap<String, i64>| {
            counts
                .iter()
                .map(|(kind, n)| format!("{} {n}", escape_controls(kind)))
                .collect::<Vec<_>>()
                .join(", ")
        };
        writeln!(
            out,
            "CodeGraph index {} · schema version {}",
            escape_controls(&path),
            index.version
        )?;
        writeln!(out, "indexed {}", indexed_at.as_deref().unwrap_or("never"))?;
        writeln!(out, "files: {files}, {stale_files} changed since")?;
        writeln!(out, "nodes: {}", list(&nodes))?;
        writeln!(out, "edges: {}", list(&edges))?;
        out.flush()
    })
}

/// A table and its columns.
#[derive(Serialize)]
struct Table {
    name: String,
    /// `table`, `virtual` or `view`.
    #[serde(rename = "type")]
    kind: String,
    columns: Vec<Column>,
}

/// A column, as `pragma_table_info` reports it.
#[derive(Serialize)]
struct Column {
    name: String,
    #[serde(rename = "type")]
    kind: String,
    notnull: bool,
    pk: bool,
}

/// `codecite codegraph schema`.
fn schema(common: &Common) -> anyhow::Result<()> {
    let index = Index::open(common)?;
    let mut stmt = index.db.prepare(
        "SELECT name, CASE WHEN type = 'view' THEN 'view'
                           WHEN sql LIKE 'CREATE VIRTUAL TABLE%' THEN 'virtual'
                           ELSE 'table' END
         FROM sqlite_schema WHERE type IN ('table', 'view') ORDER BY name",
    )?;
    let names: Vec<(String, String)> = stmt
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<Result<_, _>>()?;
    let mut columns = index
        .db
        .prepare("SELECT name, type, \"notnull\", pk FROM pragma_table_info(?1) ORDER BY cid")?;
    let mut tables = Vec::new();
    for (name, kind) in names {
        let cols = columns
            .query_map([&name], |row| {
                Ok(Column {
                    name: row.get(0)?,
                    kind: row.get(1)?,
                    notnull: row.get(2)?,
                    pk: row.get::<_, i64>(3)? > 0,
                })
            })?
            .collect::<Result<_, _>>()?;
        tables.push(Table {
            name,
            kind,
            columns: cols,
        });
    }
    to_stdout(|out| {
        if common.json {
            return write_json(out, json!({ "tables": tables }));
        }
        for table in &tables {
            let cols = table
                .columns
                .iter()
                .map(|c| {
                    if c.kind.is_empty() {
                        escape_controls(&c.name)
                    } else {
                        format!("{} {}", escape_controls(&c.name), escape_controls(&c.kind))
                    }
                })
                .collect::<Vec<_>>()
                .join(", ");
            let mark = match table.kind.as_str() {
                "table" => String::new(),
                other => format!(" · {other}"),
            };
            writeln!(out, "{}({cols}){mark}", escape_controls(&table.name))?;
        }
        out.flush()
    })
}

/// The kinds `search` ranks as definitions, before fields, variables,
/// constants and imports of the same name, as a SQL list.
const DEFINITION_KINDS: &str = "'class', 'interface', 'struct', 'trait', 'enum', 'type_alias', \
'union', 'protocol', 'component', 'function', 'method'";

/// Words `search` leaves out of its any-word pass: a question's glue,
/// which would match most docstrings.
const STOP_WORDS: &[&str] = &[
    "a", "about", "an", "and", "are", "as", "at", "be", "by", "can", "do", "does", "for", "from",
    "has", "have", "how", "i", "if", "in", "into", "is", "it", "its", "of", "on", "or", "should",
    "that", "the", "their", "then", "there", "this", "to", "was", "we", "what", "when", "where",
    "which", "who", "why", "will", "with", "you",
];

/// The query's words, taken literally: runs of letters, digits and `_`.
fn words(query: &str) -> Vec<&str> {
    query
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .collect()
}

/// `query` as an FTS5 query that takes its words literally: each word,
/// quoted, as a prefix; every word must match.
fn fts_query(query: &str) -> String {
    words(query)
        .iter()
        .map(|word| format!("\"{word}\"*"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `query` as an FTS5 query any of its words matches, stop words left
/// out (unless that leaves none); `None` for a query of one word, which
/// [`fts_query`] already covers.
fn fts_any(query: &str) -> Option<String> {
    let all = words(query);
    if all.len() < 2 {
        return None;
    }
    let kept: Vec<&str> = all
        .iter()
        .copied()
        .filter(|word| !STOP_WORDS.contains(&word.to_lowercase().as_str()))
        .collect();
    let kept = if kept.is_empty() { all } else { kept };
    let mut terms: Vec<String> = Vec::new();
    for word in kept {
        for term in std::iter::once(word.to_owned()).chain(stem(word)) {
            if !terms.contains(&term) {
                terms.push(term);
            }
        }
    }
    Some(
        terms
            .iter()
            .map(|term| format!("\"{term}\"*"))
            .collect::<Vec<_>>()
            .join(" OR "),
    )
}

/// A shorter prefix of an English word's other forms, for the any-word
/// pass's prefix match: `caching` → `cach`, `entries` → `entr`,
/// `handled` → `handl`, `errors` → `error`. `None` when nothing is cut or
/// less than three letters would be left.
fn stem(word: &str) -> Option<String> {
    let lower = word.to_lowercase();
    let cut = [
        ("ing", 3),
        ("tion", 3),
        ("sion", 3),
        ("ment", 4),
        ("ies", 3),
        ("es", 2),
        ("ed", 2),
    ]
    .iter()
    .find(|(suffix, _)| lower.ends_with(suffix))
    .map(|&(_, n)| n)
    .or_else(|| (lower.ends_with('s') && !lower.ends_with("ss")).then_some(1))?;
    let stem: String = lower
        .chars()
        .take(lower.chars().count().saturating_sub(cut))
        .collect();
    (stem.chars().count() >= 3).then_some(stem)
}

/// The symbols matching the FTS5 query `fts`, best first, at most `limit`.
/// An exact name as written ranks first, then in any case, then a name
/// that starts with the query; within those, definitions before fields,
/// variables and imports. Then FTS's rank, where name weighs most, then
/// the qualified name, the signature and the docstring (the ID column is
/// CodeGraph's hash and weighs nothing). FTS alone ranks short documents,
/// such as a field named like a class, over the class itself.
fn ranked(
    index: &Index,
    fts: &str,
    limit: usize,
    kinds: Option<&str>,
    query: &str,
) -> anyhow::Result<Vec<Node>> {
    let sql = format!(
        "SELECT {} FROM nodes_fts f JOIN nodes n ON n.rowid = f.rowid
         WHERE nodes_fts MATCH ?1
           AND CASE WHEN ?3 IS NULL THEN n.kind NOT IN ('import', 'file')
                    ELSE n.kind IN (SELECT value FROM json_each(?3)) END
         ORDER BY tier,
           CASE WHEN tier < 3 AND n.kind IN ({DEFINITION_KINDS}) THEN 0 ELSE 1 END,
           bm25(nodes_fts, 0.0, 10.0, 5.0, 1.0, 2.0), n.file_path, n.start_line, n.id
         LIMIT ?2",
        NODE_COLUMNS
            .split(", ")
            .map(|c| format!("n.{c}"))
            .chain(std::iter::once(
                "CASE WHEN n.name = ?4 OR n.qualified_name = ?4 THEN 0
                      WHEN lower(n.name) = lower(?4) OR lower(n.qualified_name) = lower(?4) THEN 1
                      WHEN substr(lower(n.name), 1, length(?4)) = lower(?4) THEN 2
                      ELSE 3 END AS tier"
                    .to_owned()
            ))
            .collect::<Vec<_>>()
            .join(", ")
    );
    let mut stmt = index.db.prepare(&sql)?;
    let limit = i64::try_from(limit).unwrap_or(i64::MAX);
    let rows = stmt
        .query_map(
            rusqlite::params![fts, limit, kinds, query.trim()],
            Node::from_row,
        )?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(rows)
}

/// `codecite codegraph search`.
fn search(args: &SearchArgs) -> anyhow::Result<()> {
    let mut index = Index::open(&args.common)?;
    let fts = fts_query(&args.query);
    let mut results: Vec<Node> = Vec::new();
    let mut more = false;
    if !fts.is_empty() {
        let kinds = if args.kind.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&args.kind)?)
        };
        let want = args.limit as usize + 1;
        // Every word first; then, for a question of several words, symbols
        // any of its words matches, so a plain-English question still
        // finds the symbols that hold some of it.
        results = ranked(&index, &fts, want, kinds.as_deref(), &args.query)?;
        if results.len() < want
            && let Some(any) = fts_any(&args.query)
        {
            let more_rows = ranked(
                &index,
                &any,
                want + results.len(),
                kinds.as_deref(),
                &args.query,
            )?;
            for node in more_rows {
                if results.len() == want {
                    break;
                }
                if !results.iter().any(|seen| seen.id == node.id) {
                    results.push(node);
                }
            }
        }
        if results.len() > args.limit as usize {
            results.truncate(args.limit as usize);
            more = true;
        }
        for node in &mut results {
            node.stale = index.is_stale(&node.path)?;
        }
    }
    to_stdout(|out| {
        if args.common.json {
            return write_json(
                out,
                json!({ "query": args.query, "results": results, "more": more }),
            );
        }
        let n = results.len();
        writeln!(
            out,
            "{n} result{} for {}{}",
            if n == 1 { "" } else { "s" },
            escape_controls(&args.query),
            if more {
                ", more not shown; raise --limit"
            } else {
                ""
            }
        )?;
        for node in &results {
            writeln!(out, "{}", node.line())?;
        }
        out.flush()
    })
}

/// Which way a walk goes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Callers,
    Callees,
}

/// One call, at a line of the caller's file.
#[derive(Serialize)]
struct Call {
    line: Option<i64>,
    col: Option<i64>,
    /// CodeGraph's own confidence for the edge, from its metadata, when it
    /// gives one.
    confidence: Option<f64>,
}

/// A caller or callee and the calls that link it to the asked symbol.
#[derive(Serialize)]
struct Linked {
    #[serde(flatten)]
    node: Node,
    calls: Vec<Call>,
}

/// `codecite codegraph callers|callees`.
fn walk(args: &WalkArgs, direction: Direction) -> anyhow::Result<()> {
    let mut index = Index::open(&args.common)?;
    let symbol = index.resolve(&args.symbol)?;
    let (near, far) = match direction {
        Direction::Callers => ("target", "source"),
        Direction::Callees => ("source", "target"),
    };
    let columns = NODE_COLUMNS
        .split(", ")
        .map(|c| format!("n.{c}"))
        .collect::<Vec<_>>()
        .join(", ");
    let mut stmt = index.db.prepare(&format!(
        "SELECT {columns}, e.line, e.col,
                CASE WHEN json_valid(e.metadata)
                     THEN json_extract(e.metadata, '$.confidence') END
         FROM edges e JOIN nodes n ON n.id = e.{far}
         WHERE e.{near} = ?1 AND e.kind = 'calls'
         ORDER BY n.file_path, n.start_line, n.id, e.line, e.col"
    ))?;
    let rows = stmt
        .query_map([&symbol.id], |row| {
            let confidence = match row.get_ref(9)? {
                ValueRef::Integer(n) => Some(n as f64),
                ValueRef::Real(x) => Some(x),
                _ => None,
            };
            Ok((
                Node::from_row(row)?,
                Call {
                    line: row.get(7)?,
                    col: row.get(8)?,
                    confidence,
                },
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    drop(stmt);
    let mut linked: Vec<Linked> = Vec::new();
    for (node, call) in rows {
        match linked.last_mut() {
            Some(last) if last.node.id == node.id => last.calls.push(call),
            _ => linked.push(Linked {
                node,
                calls: vec![call],
            }),
        }
    }
    let total = linked.len();
    linked.truncate(args.limit as usize);
    for link in &mut linked {
        link.node.stale = index.is_stale(&link.node.path)?;
    }
    let more = total > linked.len();
    let caveat = (direction == Direction::Callees).then_some(CALLEES_CAVEAT);
    to_stdout(|out| {
        if args.common.json {
            return write_json(
                out,
                json!({
                    "symbol": symbol,
                    "direction": match direction {
                        Direction::Callers => "callers",
                        Direction::Callees => "callees",
                    },
                    "total": total,
                    "results": linked,
                    "more": more,
                    "caveat": caveat,
                }),
            );
        }
        let (noun, link) = match direction {
            Direction::Callers => ("caller", "calls at"),
            Direction::Callees => ("callee", "called at"),
        };
        write!(
            out,
            "{total} {noun}{} of {} {} ({}{})",
            if total == 1 { "" } else { "s" },
            escape_controls(&symbol.kind),
            escape_controls(&symbol.qualified_name),
            escape_controls(&symbol.citation),
            if symbol.stale { " · stale" } else { "" }
        )?;
        if more {
            write!(out, ", the first {}; raise --limit", linked.len())?;
        }
        writeln!(out)?;
        if let Some(caveat) = caveat {
            writeln!(out, "note: {caveat}")?;
        }
        for item in &linked {
            let sites = call_sites(&item.calls);
            writeln!(out, "{} · {link} {sites}", item.node.line())?;
        }
        out.flush()
    })
}

/// The call sites of a caller or callee for the human form: `L7 (0.90)`,
/// with calls on one line counted once, `L7 ×2 (0.90)`, and a range of
/// confidences when they differ.
fn call_sites(calls: &[Call]) -> String {
    let mut sites: Vec<(Option<i64>, usize, Vec<f64>)> = Vec::new();
    for call in calls {
        match sites.last_mut() {
            Some((line, n, confidences)) if *line == call.line => {
                *n += 1;
                confidences.extend(call.confidence);
            }
            _ => sites.push((call.line, 1, call.confidence.into_iter().collect())),
        }
    }
    sites
        .iter()
        .map(|(line, n, confidences)| {
            let mut site = line.map_or_else(|| "an unknown line".to_owned(), |l| format!("L{l}"));
            if *n > 1 {
                site.push_str(&format!(" ×{n}"));
            }
            let low = confidences.iter().copied().fold(f64::INFINITY, f64::min);
            let high = confidences
                .iter()
                .copied()
                .fold(f64::NEG_INFINITY, f64::max);
            if confidences.is_empty() {
            } else if (high - low).abs() < f64::EPSILON {
                site.push_str(&format!(" ({low:.2})"));
            } else {
                site.push_str(&format!(" ({low:.2}–{high:.2})"));
            }
            site
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The pragmas `sql` runs without an argument: each only reads.
const READ_PRAGMAS: &[&str] = &[
    "application_id",
    "collation_list",
    "compile_options",
    "data_version",
    "database_list",
    "encoding",
    "foreign_key_check",
    "foreign_keys",
    "freelist_count",
    "function_list",
    "integrity_check",
    "journal_mode",
    "module_list",
    "page_count",
    "page_size",
    "pragma_list",
    "quick_check",
    "schema_version",
    "table_list",
    "user_version",
];

/// The pragmas `sql` runs with one argument in parentheses: each only
/// reads.
const READ_PRAGMAS_WITH_ARG: &[&str] = &[
    "foreign_key_check",
    "foreign_key_list",
    "index_info",
    "index_list",
    "index_xinfo",
    "integrity_check",
    "quick_check",
    "table_info",
    "table_list",
    "table_xinfo",
];

/// `statement` with leading whitespace and SQL comments removed.
fn skip_comments(mut statement: &str) -> &str {
    loop {
        statement = statement.trim_start();
        if let Some(rest) = statement.strip_prefix("--") {
            statement = rest.find('\n').map_or("", |at| &rest[at..]);
        } else if let Some(rest) = statement.strip_prefix("/*") {
            statement = rest.find("*/").map_or("", |at| &rest[at + 2..]);
        } else {
            return statement;
        }
    }
}

/// Why `statement` is refused before SQLite sees it, if it is: it must
/// start with SELECT, WITH, VALUES or EXPLAIN, or be a pragma that only
/// reads.
fn refusal(statement: &str) -> Option<String> {
    let body = skip_comments(statement);
    let word: String = body
        .chars()
        .take_while(char::is_ascii_alphabetic)
        .collect::<String>()
        .to_ascii_uppercase();
    match word.as_str() {
        "SELECT" | "WITH" | "VALUES" | "EXPLAIN" => None,
        "PRAGMA" => {
            let rest = body["PRAGMA".len()..].trim_start();
            let name_end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '.'))
                .unwrap_or(rest.len());
            let name = rest[..name_end].to_ascii_lowercase();
            // `main.table_info(x)` reads the same as `table_info(x)`.
            let bare = name.rsplit('.').next().unwrap_or_default();
            let tail = rest[name_end..].trim().trim_end_matches(';').trim();
            let reads = if tail.is_empty() {
                READ_PRAGMAS.contains(&bare)
            } else {
                tail.starts_with('(')
                    && tail.ends_with(')')
                    && READ_PRAGMAS_WITH_ARG.contains(&bare)
            };
            (!reads).then(|| {
                format!(
                    "PRAGMA {} is not one that only reads",
                    escape_controls(&name)
                )
            })
        }
        "" => Some("it does not start with a keyword".to_owned()),
        other => Some(format!("{other} is not a read")),
    }
}

/// `codecite codegraph sql`.
fn sql(args: &SqlArgs) -> anyhow::Result<()> {
    let index = Index::open(&args.common)?;
    let refused = |why: &str| {
        anyhow::anyhow!("refused: codecite codegraph sql runs one read-only statement, and {why}")
    };
    if let Some(why) = refusal(&args.statement) {
        return Err(refused(&why));
    }
    let mut stmt = match index.db.prepare(&args.statement) {
        Ok(stmt) => stmt,
        Err(rusqlite::Error::MultipleStatement) => {
            return Err(refused("this is more than one statement"));
        }
        Err(err) => return Err(err).context("preparing the statement"),
    };
    if !stmt.readonly() {
        return Err(refused("SQLite reports this statement writes"));
    }
    let columns: Vec<String> = stmt.column_names().map(str::to_owned).collect();
    let width = columns.len();
    let mut rows = stmt.query([])?;
    let mut out_rows: Vec<Vec<serde_json::Value>> = Vec::new();
    let mut more = false;
    while let Some(row) = rows.next()? {
        if out_rows.len() == args.limit as usize {
            more = true;
            break;
        }
        let mut values = Vec::with_capacity(width);
        for i in 0..width {
            values.push(match row.get_ref(i)? {
                ValueRef::Null => serde_json::Value::Null,
                ValueRef::Integer(n) => json!(n),
                ValueRef::Real(x) => json!(x),
                ValueRef::Text(text) => json!(String::from_utf8_lossy(text)),
                ValueRef::Blob(blob) => json!(format!("<blob {} bytes>", blob.len())),
            });
        }
        out_rows.push(values);
    }
    to_stdout(|out| {
        if args.common.json {
            return write_json(
                out,
                json!({ "columns": columns, "rows": out_rows, "more": more }),
            );
        }
        let cell = |value: &serde_json::Value| match value {
            serde_json::Value::Null => "NULL".to_owned(),
            serde_json::Value::String(s) => escape_controls(s).replace('\t', "\\t"),
            other => other.to_string(),
        };
        writeln!(
            out,
            "{}",
            columns
                .iter()
                .map(|c| escape_controls(c))
                .collect::<Vec<_>>()
                .join("\t")
        )?;
        for row in &out_rows {
            writeln!(
                out,
                "{}",
                row.iter().map(cell).collect::<Vec<_>>().join("\t")
            )?;
        }
        if more {
            writeln!(out, "(more rows not shown; raise --limit)")?;
        }
        out.flush()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fts_query_takes_words_literally() {
        assert_eq!(fts_query("token validate"), "\"token\"* \"validate\"*");
        assert_eq!(
            fts_query("Client::run \"x OR"),
            "\"Client\"* \"run\"* \"x\"* \"OR\"*"
        );
        assert_eq!(fts_query("  ::  "), "");
    }

    #[test]
    fn fts_any_drops_stop_words_and_ors_the_rest() {
        assert_eq!(
            fts_any("how are review lenses chosen for a diff"),
            Some("\"review\"* OR \"lenses\"* OR \"lens\"* OR \"chosen\"* OR \"diff\"*".to_owned())
        );
        assert_eq!(stem("caching").as_deref(), Some("cach"));
        assert_eq!(stem("entries").as_deref(), Some("entr"));
        assert_eq!(stem("errors").as_deref(), Some("error"));
        assert_eq!(stem("class"), None);
        assert_eq!(stem("uses"), None);
        assert_eq!(fts_any("TokenManager"), None);
        assert_eq!(
            fts_any("how is it"),
            Some("\"how\"* OR \"is\"* OR \"it\"*".to_owned())
        );
    }

    #[test]
    fn only_reads_pass_the_keyword_check() {
        for ok in [
            "SELECT 1",
            "  -- note\n  select * from nodes",
            "/* a */ WITH x AS (SELECT 1) SELECT * FROM x",
            "PRAGMA table_info(nodes)",
            "pragma main.table_info('edges');",
            "PRAGMA user_version",
        ] {
            assert_eq!(refusal(ok), None, "{ok}");
        }
        for bad in [
            "DELETE FROM nodes",
            "ATTACH 'x' AS y",
            "VACUUM INTO 'x'",
            "PRAGMA user_version = 3",
            "PRAGMA journal_mode(DELETE)",
            "PRAGMA /* x */ user_version = 3",
            "PRAGMA optimize",
            "REINDEX",
            "ANALYZE",
            "",
            "-- only a comment",
        ] {
            assert!(refusal(bad).is_some(), "{bad}");
        }
    }
}
