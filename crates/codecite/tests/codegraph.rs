//! `codecite codegraph` end to end, against a fixture database built here
//! with CodeGraph 1.6's schema-version-9 DDL, as `codegraph init` writes it.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::UNIX_EPOCH;

use rusqlite::Connection;
use serde_json::Value;

/// CodeGraph 1.6's schema at version 9, from `sqlite3 codegraph.db .schema`
/// (less `sqlite_sequence` and `sqlite_stat1`, which SQLite makes itself).
const SCHEMA_9: &str = "
CREATE TABLE schema_versions (
    version INTEGER PRIMARY KEY,
    applied_at INTEGER NOT NULL,
    description TEXT
);
CREATE TABLE nodes (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,
    name TEXT NOT NULL,
    qualified_name TEXT NOT NULL,
    file_path TEXT NOT NULL,
    language TEXT NOT NULL,
    start_line INTEGER NOT NULL,
    end_line INTEGER NOT NULL,
    start_column INTEGER NOT NULL,
    end_column INTEGER NOT NULL,
    docstring TEXT,
    signature TEXT,
    visibility TEXT,
    is_exported INTEGER DEFAULT 0,
    is_async INTEGER DEFAULT 0,
    is_static INTEGER DEFAULT 0,
    is_abstract INTEGER DEFAULT 0,
    decorators TEXT,
    type_parameters TEXT,
    return_type TEXT,
    updated_at INTEGER NOT NULL
);
CREATE TABLE edges (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    source TEXT NOT NULL,
    target TEXT NOT NULL,
    kind TEXT NOT NULL,
    metadata TEXT,
    line INTEGER,
    col INTEGER,
    provenance TEXT DEFAULT NULL,
    FOREIGN KEY (source) REFERENCES nodes(id) ON DELETE CASCADE,
    FOREIGN KEY (target) REFERENCES nodes(id) ON DELETE CASCADE
);
CREATE TABLE files (
    path TEXT PRIMARY KEY,
    content_hash TEXT NOT NULL,
    language TEXT NOT NULL,
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL,
    indexed_at INTEGER NOT NULL,
    node_count INTEGER DEFAULT 0,
    errors TEXT,
    generated INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE unresolved_refs (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    from_node_id TEXT NOT NULL,
    reference_name TEXT NOT NULL,
    reference_kind TEXT NOT NULL,
    line INTEGER NOT NULL,
    col INTEGER NOT NULL,
    candidates TEXT,
    file_path TEXT NOT NULL DEFAULT '',
    language TEXT NOT NULL DEFAULT 'unknown',
    status TEXT NOT NULL DEFAULT 'pending',
    name_tail TEXT NOT NULL DEFAULT '',
    FOREIGN KEY (from_node_id) REFERENCES nodes(id) ON DELETE CASCADE
);
CREATE VIRTUAL TABLE nodes_fts USING fts5(
    id,
    name,
    qualified_name,
    docstring,
    signature,
    content='nodes',
    content_rowid='rowid'
);
CREATE TABLE name_segment_vocab (
    segment TEXT NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (segment, name)
) WITHOUT ROWID;
CREATE UNIQUE INDEX idx_edges_identity
  ON edges(source, target, kind, IFNULL(line, -1), IFNULL(col, -1));
CREATE INDEX idx_files_generated ON files(path) WHERE generated = 1;
CREATE TABLE project_metadata (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX idx_nodes_kind ON nodes(kind);
CREATE INDEX idx_nodes_name ON nodes(name);
CREATE INDEX idx_nodes_qualified_name ON nodes(qualified_name);
CREATE INDEX idx_nodes_file_path ON nodes(file_path);
CREATE INDEX idx_nodes_language ON nodes(language);
CREATE INDEX idx_nodes_file_line ON nodes(file_path, start_line);
CREATE INDEX idx_nodes_lower_name ON nodes(lower(name));
CREATE INDEX idx_unresolved_from_node ON unresolved_refs(from_node_id);
CREATE INDEX idx_unresolved_name ON unresolved_refs(reference_name);
CREATE INDEX idx_unresolved_file_path ON unresolved_refs(file_path);
CREATE INDEX idx_unresolved_from_name ON unresolved_refs(from_node_id, reference_name);
CREATE INDEX idx_unresolved_status ON unresolved_refs(status);
CREATE INDEX idx_unresolved_failed_tail ON unresolved_refs(name_tail) WHERE status = 'failed';
CREATE INDEX idx_files_language ON files(language);
CREATE INDEX idx_files_modified_at ON files(modified_at);
CREATE INDEX idx_edges_kind ON edges(kind);
CREATE INDEX idx_edges_source_kind ON edges(source, kind);
CREATE INDEX idx_edges_target_kind ON edges(target, kind);
CREATE INDEX idx_edges_provenance ON edges(provenance);
CREATE TRIGGER nodes_ai AFTER INSERT ON nodes BEGIN
    INSERT INTO nodes_fts(rowid, id, name, qualified_name, docstring, signature)
    VALUES (NEW.rowid, NEW.id, NEW.name, NEW.qualified_name, NEW.docstring, NEW.signature);
END;
CREATE TRIGGER nodes_ad AFTER DELETE ON nodes BEGIN
    INSERT INTO nodes_fts(nodes_fts, rowid, id, name, qualified_name, docstring, signature)
    VALUES ('delete', OLD.rowid, OLD.id, OLD.name, OLD.qualified_name, OLD.docstring, OLD.signature);
END;
CREATE TRIGGER nodes_au AFTER UPDATE ON nodes BEGIN
    INSERT INTO nodes_fts(nodes_fts, rowid, id, name, qualified_name, docstring, signature)
    VALUES ('delete', OLD.rowid, OLD.id, OLD.name, OLD.qualified_name, OLD.docstring, OLD.signature);
    INSERT INTO nodes_fts(rowid, id, name, qualified_name, docstring, signature)
    VALUES (NEW.rowid, NEW.id, NEW.name, NEW.qualified_name, NEW.docstring, NEW.signature);
END;
";

const A_PY: &str = "def helper(token):\n    \"\"\"Check a token.\"\"\"\n    return bool(token)\n";
const B_PY: &str = "from a import helper\n\n\n\ndef run(token):\n    x = 1\n    helper(token)\n    helper(token)\n    return x\n\n\nclass Client:\n    def run(self):\n        helper(1)\n        return run(2)\n";

/// A repository with `src/a.py`, `src/b.py` and a CodeGraph index of them.
struct Repo {
    tmp: tempfile::TempDir,
}

impl Repo {
    fn new() -> Self {
        Self::with_version(9)
    }

    fn with_version(version: i64) -> Self {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("repo");
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::create_dir_all(root.join(".codegraph")).unwrap();
        fs::write(root.join("src/a.py"), A_PY).unwrap();
        fs::write(root.join("src/b.py"), B_PY).unwrap();

        let db = Connection::open(root.join(".codegraph/codegraph.db")).unwrap();
        db.execute_batch(SCHEMA_9).unwrap();
        db.execute_batch(&format!(
            "PRAGMA journal_mode = WAL;
             INSERT INTO schema_versions VALUES (1, 1795136714000, 'Initial schema');
             INSERT INTO schema_versions VALUES ({version}, 1795136714070, 'all migrations');"
        ))
        .unwrap();
        let node =
            |id: &str, kind: &str, name: &str, qname: &str, path: &str, lines: (i64, i64)| {
                db.execute(
                    "INSERT INTO nodes (id, kind, name, qualified_name, file_path, language,
                     start_line, end_line, start_column, end_column, docstring, signature,
                     updated_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, 'python', ?6, ?7, 0, 0, ?8, ?9, 1795136714265)",
                    rusqlite::params![
                        id,
                        kind,
                        name,
                        qname,
                        path,
                        lines.0,
                        lines.1,
                        (name == "helper" && kind == "function").then_some("Check a token."),
                        (kind != "file").then(|| format!("def {name}(...)")),
                    ],
                )
                .unwrap();
            };
        node(
            "file:src/a.py",
            "file",
            "a.py",
            "src/a.py",
            "src/a.py",
            (1, 3),
        );
        node(
            "file:src/b.py",
            "file",
            "b.py",
            "src/b.py",
            "src/b.py",
            (1, 15),
        );
        node(
            "function:helper",
            "function",
            "helper",
            "helper",
            "src/a.py",
            (1, 3),
        );
        node(
            "import:helper",
            "import",
            "helper",
            "a.helper",
            "src/b.py",
            (1, 1),
        );
        node("function:run", "function", "run", "run", "src/b.py", (5, 9));
        node(
            "class:Client",
            "class",
            "Client",
            "Client",
            "src/b.py",
            (12, 15),
        );
        node(
            "method:Client.run",
            "method",
            "run",
            "Client::run",
            "src/b.py",
            (13, 15),
        );
        let edge =
            |source: &str, target: &str, kind: &str, line: Option<i64>, meta: Option<&str>| {
                db.execute(
                    "INSERT INTO edges (source, target, kind, metadata, line, col)
                 VALUES (?1, ?2, ?3, ?4, ?5, 4)",
                    rusqlite::params![source, target, kind, meta, line],
                )
                .unwrap();
            };
        let sure = Some(r#"{"confidence":0.9,"resolvedBy":"import"}"#);
        edge("function:run", "function:helper", "calls", Some(7), sure);
        edge("function:run", "function:helper", "calls", Some(8), sure);
        edge(
            "method:Client.run",
            "function:helper",
            "calls",
            Some(14),
            None,
        );
        edge("method:Client.run", "function:run", "calls", Some(15), sure);
        edge("file:src/b.py", "import:helper", "contains", None, None);
        edge("file:src/b.py", "function:run", "contains", None, None);
        edge("class:Client", "method:Client.run", "contains", None, None);
        for path in ["src/a.py", "src/b.py"] {
            let meta = fs::metadata(root.join(path)).unwrap();
            let mtime = meta
                .modified()
                .unwrap()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_secs_f64()
                * 1000.0;
            db.execute(
                "INSERT INTO files (path, content_hash, language, size, modified_at, indexed_at)
                 VALUES (?1, 'x', 'python', ?2, ?3, 1795136714255)",
                rusqlite::params![path, i64::try_from(meta.len()).unwrap(), mtime],
            )
            .unwrap();
        }
        drop(db);
        Repo { tmp }
    }

    fn root(&self) -> PathBuf {
        self.tmp.path().join("repo")
    }

    fn db(&self) -> PathBuf {
        self.root().join(".codegraph/codegraph.db")
    }

    /// Runs `sql` against the fixture, as CodeGraph would write it.
    fn write(&self, sql: &str) {
        Connection::open(self.db())
            .unwrap()
            .execute_batch(sql)
            .unwrap();
    }

    fn run(&self, args: &[&str]) -> Output {
        codecite(&self.root(), args)
    }

    fn text(&self, args: &[&str]) -> String {
        let output = self.run(args);
        assert!(output.status.success(), "{}", stderr(&output));
        String::from_utf8(output.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> Value {
        let mut args = args.to_vec();
        args.push("--json");
        serde_json::from_str(&self.text(&args)).unwrap()
    }

    /// The database's bytes and mtime.
    fn snapshot(&self) -> (Vec<u8>, std::time::SystemTime) {
        (
            fs::read(self.db()).unwrap(),
            fs::metadata(self.db()).unwrap().modified().unwrap(),
        )
    }
}

fn codecite(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_codecite"))
        .current_dir(cwd)
        .env("HOME", cwd)
        .env("XDG_DATA_HOME", cwd.join(".data"))
        .env("XDG_CACHE_HOME", cwd.join(".cache"))
        .args(args)
        .output()
        .unwrap()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

/// Every subcommand with arguments that succeed on the fixture.
const EVERY: &[&[&str]] = &[
    &["codegraph", "status"],
    &["codegraph", "schema"],
    &["codegraph", "search", "helper"],
    &["codegraph", "callers", "helper"],
    &["codegraph", "callees", "Client::run"],
    &["codegraph", "sql", "SELECT count(*) FROM nodes"],
];

#[test]
fn every_subcommand_says_when_there_is_no_index() {
    let tmp = tempfile::tempdir().unwrap();
    fs::create_dir_all(tmp.path().join(".git")).unwrap();
    for args in EVERY {
        let output = codecite(tmp.path(), args);
        assert!(!output.status.success(), "{args:?}");
        assert!(
            stderr(&output).contains("no CodeGraph index here"),
            "{args:?}: {}",
            stderr(&output)
        );
    }
}

#[test]
fn an_unknown_schema_version_is_refused() {
    let repo = Repo::with_version(10);
    for args in EVERY {
        let output = repo.run(args);
        assert!(!output.status.success(), "{args:?}");
        let err = stderr(&output);
        assert!(err.contains("schema version 10"), "{err}");
        assert!(err.contains("supports 9"), "{err}");
    }
}

#[test]
fn the_index_is_found_from_a_subdirectory_and_by_path() {
    let repo = Repo::new();
    let from_sub = codecite(&repo.root().join("src"), &["codegraph", "status"]);
    assert!(from_sub.status.success(), "{}", stderr(&from_sub));
    let elsewhere = tempfile::tempdir().unwrap();
    let by_path = codecite(
        elsewhere.path(),
        &[
            "codegraph",
            "status",
            "--path",
            repo.root().to_str().unwrap(),
        ],
    );
    assert!(by_path.status.success(), "{}", stderr(&by_path));
}

#[test]
fn status_counts_files_nodes_and_edges() {
    let repo = Repo::new();
    let status = repo.json(&["codegraph", "status"]);
    assert_eq!(status["schema_version"], 9);
    assert_eq!(status["files"], 2);
    assert_eq!(status["stale_files"], 0);
    assert_eq!(status["nodes"]["function"], 2);
    assert_eq!(status["nodes"]["method"], 1);
    assert_eq!(status["edges"]["calls"], 4);
    assert_eq!(status["edges"]["contains"], 3);
    assert_eq!(status["indexed_at"], "2026-11-20T01:05:14Z");
    let text = repo.text(&["codegraph", "status"]);
    assert!(text.contains("schema version 9"), "{text}");
    assert!(text.contains("calls 4"), "{text}");
}

#[test]
fn schema_lists_tables_and_columns() {
    let repo = Repo::new();
    let schema = repo.json(&["codegraph", "schema"]);
    let tables = schema["tables"].as_array().unwrap();
    let edges = tables.iter().find(|t| t["name"] == "edges").unwrap();
    let columns: Vec<&str> = edges["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c["name"].as_str().unwrap())
        .collect();
    assert_eq!(
        columns,
        [
            "id",
            "source",
            "target",
            "kind",
            "metadata",
            "line",
            "col",
            "provenance"
        ]
    );
    assert!(tables.iter().any(|t| t["name"] == "nodes_fts"));
    let text = repo.text(&["codegraph", "schema"]);
    assert!(text.contains("edges(id INTEGER, source TEXT"), "{text}");
}

#[test]
fn search_ranks_symbols_with_citations() {
    let repo = Repo::new();
    let text = repo.text(&["codegraph", "search", "helper"]);
    let first = text.lines().nth(1).unwrap();
    assert_eq!(first, "src/a.py:1-3 · function helper");
    // Imports are left out unless asked for.
    assert!(!text.contains("import"), "{text}");
    let imports = repo.json(&["codegraph", "search", "helper", "--kind", "import"]);
    assert_eq!(imports["results"][0]["id"], "import:helper");
    // A docstring matches too, and a query with FTS5 syntax is taken as words.
    let found = repo.json(&["codegraph", "search", "check \"token"]);
    assert_eq!(found["results"][0]["qualified_name"], "helper");
    assert_eq!(found["results"][0]["citation"], "src/a.py:1-3");
    assert_eq!(found["results"][0]["stale"], false);
}

#[test]
fn a_question_finds_symbols_holding_some_of_its_words() {
    let repo = Repo::new();
    // No symbol holds every word, so the symbols holding any rank instead.
    let found = repo.json(&["codegraph", "search", "where is the token checked please"]);
    assert_eq!(found["results"][0]["id"], "function:helper");
    // Every word still ranks first when some symbol holds them all.
    let found = repo.json(&["codegraph", "search", "check token"]);
    assert_eq!(found["results"][0]["id"], "function:helper");
}

#[test]
fn search_respects_the_limit() {
    let repo = Repo::new();
    let found = repo.json(&["codegraph", "search", "run", "--limit", "1"]);
    assert_eq!(found["results"].as_array().unwrap().len(), 1);
    assert_eq!(found["more"], true);
}

#[test]
fn callers_list_each_caller_with_its_call_sites() {
    let repo = Repo::new();
    let text = repo.text(&["codegraph", "callers", "helper"]);
    assert_eq!(
        text,
        "2 callers of function helper (src/a.py:1-3)
src/b.py:5-9 · function run · calls at L7 (0.90), L8 (0.90)
src/b.py:13-15 · method Client::run · calls at L14
"
    );
    let found = repo.json(&["codegraph", "callers", "helper"]);
    assert_eq!(found["symbol"]["id"], "function:helper");
    assert_eq!(found["results"][0]["calls"][1]["line"], 8);
    assert_eq!(found["caveat"], Value::Null);
}

#[test]
fn callees_carry_the_caveat() {
    let repo = Repo::new();
    let text = repo.text(&["codegraph", "callees", "Client::run"]);
    let mut lines = text.lines();
    assert_eq!(
        lines.next(),
        Some("2 callees of method Client::run (src/b.py:13-15)")
    );
    assert!(
        lines
            .next()
            .unwrap()
            .starts_with("note: CodeGraph's callees")
    );
    assert_eq!(
        lines.collect::<Vec<_>>(),
        [
            "src/a.py:1-3 · function helper · called at L14",
            "src/b.py:5-9 · function run · called at L15 (0.90)",
        ]
    );
    let found = repo.json(&["codegraph", "callees", "method:Client.run"]);
    assert!(found["caveat"].as_str().unwrap().contains("graph-reuse"));
}

#[test]
fn an_ambiguous_name_lists_the_candidates() {
    let repo = Repo::new();
    let output = repo.run(&["codegraph", "callers", "run"]);
    assert!(!output.status.success());
    let err = stderr(&output);
    assert!(err.contains("`run` names 2 CodeGraph symbols"), "{err}");
    assert!(
        err.contains("function:run · src/b.py:5-9 · function run"),
        "{err}"
    );
    assert!(
        err.contains("method:Client.run · src/b.py:13-15 · method Client::run"),
        "{err}"
    );
    // A qualified name or an ID picks one.
    repo.text(&["codegraph", "callers", "Client::run"]);
    let found = repo.json(&["codegraph", "callers", "function:run"]);
    assert_eq!(found["results"][0]["qualified_name"], "Client::run");
}

#[test]
fn an_unknown_symbol_is_an_error() {
    let repo = Repo::new();
    let output = repo.run(&["codegraph", "callers", "nothing"]);
    assert!(!output.status.success());
    assert!(stderr(&output).contains("no CodeGraph symbol `nothing`"));
}

#[test]
fn a_changed_file_is_marked_stale() {
    let repo = Repo::new();
    fs::write(repo.root().join("src/a.py"), format!("{A_PY}\n# changed\n")).unwrap();
    let text = repo.text(&["codegraph", "callers", "helper"]);
    assert!(
        text.starts_with("2 callers of function helper (src/a.py:1-3 · stale)"),
        "{text}"
    );
    let found = repo.json(&["codegraph", "search", "helper"]);
    assert_eq!(found["results"][0]["stale"], true);
    let status = repo.json(&["codegraph", "status"]);
    assert_eq!(status["stale_files"], 1);
    fs::remove_file(repo.root().join("src/b.py")).unwrap();
    let text = repo.text(&["codegraph", "callees", "Client::run"]);
    assert!(
        text.contains("src/b.py:5-9 · function run · stale"),
        "{text}"
    );
}

#[test]
fn sql_prints_rows() {
    let repo = Repo::new();
    let text = repo.text(&[
        "codegraph",
        "sql",
        "SELECT kind, count(*) AS n FROM edges GROUP BY kind ORDER BY kind",
    ]);
    assert_eq!(text, "kind\tn\ncalls\t4\ncontains\t3\n");
    let found = repo.json(&[
        "codegraph",
        "sql",
        "SELECT name, docstring FROM nodes WHERE id = 'function:run'",
    ]);
    assert_eq!(found["columns"], serde_json::json!(["name", "docstring"]));
    assert_eq!(found["rows"], serde_json::json!([["run", null]]));
    let read_pragma = repo.text(&["codegraph", "sql", "PRAGMA table_info(files)"]);
    assert!(read_pragma.contains("content_hash"), "{read_pragma}");
}

#[test]
fn sql_refuses_writes_attach_and_writing_pragmas() {
    let repo = Repo::new();
    let before = repo.snapshot();
    let attached = repo.tmp.path().join("other.db");
    let attach = format!("ATTACH DATABASE '{}' AS other", attached.display());
    let vacuum = format!("VACUUM INTO '{}'", attached.display());
    for statement in [
        "DELETE FROM nodes",
        "INSERT INTO files (path, content_hash, language, size, modified_at, indexed_at) VALUES ('x', 'x', 'x', 1, 1, 1)",
        "UPDATE nodes SET name = 'x'",
        "DROP TABLE edges",
        "CREATE TABLE t (x)",
        attach.as_str(),
        "DETACH DATABASE main",
        vacuum.as_str(),
        "PRAGMA user_version = 7",
        "PRAGMA journal_mode = DELETE",
        "PRAGMA query_only = OFF",
        "SELECT 1; DELETE FROM nodes",
    ] {
        let output = repo.run(&["codegraph", "sql", statement]);
        assert!(!output.status.success(), "{statement}");
        assert!(
            stderr(&output).contains("refused"),
            "{statement}: {}",
            stderr(&output)
        );
    }
    assert!(!attached.exists());
    assert_eq!(repo.snapshot(), before);
    assert_eq!(repo.json(&["codegraph", "status"])["nodes"]["function"], 2);
}

#[test]
fn no_subcommand_writes_the_database() {
    let repo = Repo::new();
    let before = repo.snapshot();
    for args in EVERY {
        repo.text(args);
        let mut json = args.to_vec();
        json.push("--json");
        repo.text(&json);
        assert_eq!(repo.snapshot(), before, "{args:?}");
    }
}

#[test]
fn search_ranks_exact_names_and_definitions_first() {
    // As in Keycloak: fields named `tokenManager` share the term, and are
    // short, so FTS alone ranks them over the class and the interface.
    let repo = Repo::new();
    let mut sql = String::from(
        "INSERT INTO nodes (id, kind, name, qualified_name, file_path, language, start_line,
             end_line, start_column, end_column, signature, docstring, updated_at) VALUES
         ('interface:tm', 'interface', 'TokenManager', 'models::TokenManager', 'src/models.py',
             'python', 27, 85, 0, 0, 'interface TokenManager extends Provider',
             'Creates, validates and refreshes the tokens a realm issues to its clients.', 1),
         ('class:tm', 'class', 'TokenManager', 'oidc::TokenManager', 'src/oidc.py',
             'python', 165, 900, 0, 0, 'class TokenManager implements Manager',
             'The OIDC token manager: builds access, refresh and ID tokens for a session.', 1),
         ('class:tmt', 'class', 'TokenManagerTest', 'oidc::TokenManagerTest', 'src/test.py',
             'python', 21, 62, 0, 0, NULL, NULL, 1),
         ('method:tm', 'method', 'tokenManager', 'admin::Keycloak::tokenManager', 'src/admin.py',
             'python', 202, 204, 0, 0, 'TokenManager tokenManager()', NULL, 1)",
    );
    for i in 0..4 {
        sql.push_str(&format!(
            ", ('field:tm{i}', 'field', 'tokenManager', 'C{i}::tokenManager', 'src/c{i}.py',
                 'python', {}, {}, 0, 0, NULL, NULL, 1)",
            10 + i,
            10 + i
        ));
    }
    repo.write(&sql);
    let found = repo.json(&["codegraph", "search", "TokenManager", "--limit", "8"]);
    let ids: Vec<&str> = found["results"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["id"].as_str().unwrap())
        .collect();
    let mut top_two = ids[..2].to_vec();
    top_two.sort_unstable();
    // Exact name, as written: the definitions.
    assert_eq!(top_two, ["class:tm", "interface:tm"], "{ids:?}");
    // Exact name in another case: the method before the fields.
    assert_eq!(ids[2], "method:tm", "{ids:?}");
    let mut fields = ids[3..7].to_vec();
    fields.sort_unstable();
    assert_eq!(
        fields,
        ["field:tm0", "field:tm1", "field:tm2", "field:tm3"],
        "{ids:?}"
    );
    // A longer name only after every exact one.
    assert_eq!(ids[7], "class:tmt", "{ids:?}");
}

#[test]
fn calls_on_one_line_print_once() {
    let repo = Repo::new();
    repo.write(
        "INSERT INTO edges (source, target, kind, metadata, line, col)
         VALUES ('function:run', 'function:helper', 'calls', '{\"confidence\":0.9}', 7, 30)",
    );
    let text = repo.text(&["codegraph", "callers", "helper"]);
    assert!(
        text.contains("src/b.py:5-9 · function run · calls at L7 ×2 (0.90), L8 (0.90)\n"),
        "{text}"
    );
    // JSON keeps each call with its column.
    let found = repo.json(&["codegraph", "callers", "helper"]);
    assert_eq!(found["results"][0]["calls"].as_array().unwrap().len(), 3);
}
