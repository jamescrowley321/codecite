//! `codecite mcp` end to end: the real binary serving a fixture corpus under
//! a temporary `XDG_DATA_HOME`, driven by JSON-RPC lines on its stdin.
//! Linux only, since other platforms ignore `XDG_DATA_HOME`.
#![cfg(target_os = "linux")]

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use codecite_core::{
    ChunkRecord, DEFAULT_MAX_RESULTS, DocumentRecord, Keyword, MAX_READ_BYTES, MAX_SNIPPET_BYTES,
    RuleScope, SourceRecord, Store, SymbolRecord,
};
use serde_json::{Value, json};

const LIB: &str = "pub fn validate(token: &str) -> bool {\n    !token.is_empty()\n}\n";
const SPEC: &str = "4.3.  Checking DPoP Proofs\n\nThe server MUST validate the proof.";

/// A data home holding one corpus, `demo`, with a code source `app`, a
/// spec, `rfc9449`, at two versions (the older one says SHOULD where the
/// current one says MUST), and guidance, `house-rules`, whose one rule is
/// for Python.
fn data_home() -> tempfile::TempDir {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("codecite");
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::open_read_write(&dir.join("demo.db")).unwrap();
    let chunk = ChunkRecord {
        kind: "function",
        start_line: 1,
        end_line: 3,
        text: LIB.trim_end(),
        number: None,
        anchor: None,
        title: None,
        parent: None,
        strength: &[],
        symbol: Some(SymbolRecord {
            id: "codecite . app . src/`lib.rs`/validate().".into(),
            display_name: "validate",
            kind: "function",
        }),
        test: false,
    };
    let source = SourceRecord {
        name: "app",
        kind: "local",
        url: "/src/app",
        revision: "0123456789abcdef0123456789abcdef01234567",
        is_current: true,
        obsoleted_by: None,
        updated_by: None,
        role_globs: None,
    };
    let app = store.upsert_source(&source).unwrap();
    let code = DocumentRecord {
        path: "src/lib.rs",
        language: Some("rust"),
        content_hash: b"lib",
        size_bytes: 1,
        dirty: false,
        text: Some(LIB),
        chunks: vec![chunk.clone()],
    };
    store.write_document(app, &code).unwrap();
    let rfc = store
        .upsert_source(&SourceRecord {
            name: "rfc9449",
            kind: "document",
            url: "https://www.rfc-editor.org/rfc/rfc9449.html",
            revision: "1a2b3c4d5e6f00000000000000000000000000000000000000000000000000ff",
            ..source
        })
        .unwrap();
    let section = ChunkRecord {
        kind: "section",
        text: SPEC,
        number: Some("4.3"),
        anchor: Some("section-4.3"),
        title: Some("Checking DPoP Proofs"),
        strength: &[Keyword::Must],
        symbol: None,
        ..chunk
    };
    let spec = DocumentRecord {
        path: "rfc9449",
        language: None,
        content_hash: b"rfc9449",
        text: None,
        chunks: vec![section],
        ..code
    };
    store.write_document(rfc, &spec).unwrap();
    let rules = store
        .upsert_source(&SourceRecord {
            name: "house-rules",
            kind: "document",
            url: "RULES.md",
            revision: "9f8e7d6c5b4a00000000000000000000000000000000000000000000000000ff",
            ..source
        })
        .unwrap();
    let rule = ChunkRecord {
        kind: "section",
        text: "## 1 Settings\n\nCode MUST read settings through `get_settings`.",
        number: Some("1"),
        anchor: Some("1-settings"),
        title: Some("Settings"),
        strength: &[Keyword::Must],
        symbol: None,
        ..chunk.clone()
    };
    let guidance = DocumentRecord {
        path: "house-rules",
        language: Some("markdown"),
        content_hash: b"rules",
        text: None,
        chunks: vec![rule],
        ..code.clone()
    };
    store.write_document(rules, &guidance).unwrap();
    let python = RuleScope {
        languages: vec!["python".into()],
        ..RuleScope::default()
    };
    store.set_guidance(rules, &[("1", &python)]).unwrap();
    let older = store
        .upsert_source(&SourceRecord {
            name: "rfc9449",
            kind: "document",
            url: "https://www.rfc-editor.org/rfc/rfc9449-draft.html",
            revision: OLD_RFC9449,
            is_current: false,
            ..source
        })
        .unwrap();
    let old_section = ChunkRecord {
        text: OLD_SPEC,
        strength: &[Keyword::Should],
        ..spec.chunks[0].clone()
    };
    let old_spec = DocumentRecord {
        content_hash: b"rfc9449-old",
        chunks: vec![old_section],
        ..spec
    };
    store.write_document(older, &old_spec).unwrap();
    store.set_indexed_at(30).unwrap();
    home
}

const OLD_RFC9449: &str = "01d0000000000000000000000000000000000000000000000000000000009449";
const OLD_SPEC: &str = "4.3.  Checking DPoP Proofs\n\nThe server SHOULD validate the proof.";

fn codecite() -> Command {
    Command::new(env!("CARGO_BIN_EXE_codecite"))
}

#[test]
fn corpora_prints_the_corpora_as_json() {
    let home = data_home();
    let out = codecite()
        .arg("corpora")
        .env("XDG_DATA_HOME", home.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed["corpora"][0]["corpus"], "demo");
    // `app`, `rfc9449` at two versions, and `house-rules`.
    assert_eq!(listed["corpora"][0]["sources"], 4);
    // `app` was written without the freshness record an index run takes.
    assert_eq!(listed["corpora"][0]["stale"], true);
    assert_eq!(
        listed["corpora"][0]["stale_reason"],
        "app: no freshness record"
    );
    assert_eq!(listed["corpora"].as_array().unwrap().len(), 1);

    let empty = tempfile::tempdir().unwrap();
    let out = codecite()
        .arg("corpora")
        .env("XDG_DATA_HOME", empty.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"{\"corpora\":[]}\n");
}

#[test]
fn corpora_for_prints_only_the_matching_corpus() {
    // The fixture's `app` source is rooted at `/src/app`, which doesn't
    // exist here; a root that has vanished is compared as stored.
    let home = data_home();
    let out = codecite()
        .args(["corpora", "--for", "/src/app/src"])
        .env("XDG_DATA_HOME", home.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    let listed: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(listed["corpora"].as_array().unwrap().len(), 1);
    assert_eq!(listed["corpora"][0]["corpus"], "demo");
    assert_eq!(listed["corpora"][0]["local_root"], "/src/app");
    assert_eq!(
        listed["corpora"][0]["source_names"],
        json!(["app", "house-rules", "rfc9449"])
    );

    let out = codecite()
        .args(["corpora", "--for", "/src/application"])
        .env("XDG_DATA_HOME", home.path())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(out.stdout, b"{\"corpora\":[]}\n");
}

/// A running `codecite mcp` over the data home `home`.
struct Session {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

impl Session {
    fn start(home: &Path) -> Self {
        let mut child = codecite()
            .arg("mcp")
            .env("XDG_DATA_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stdin = child.stdin.take().unwrap();
        let stdout = BufReader::new(child.stdout.take().unwrap());
        Session {
            child,
            stdin,
            stdout,
        }
    }

    /// Sends one message; for a request, reads lines until its response.
    fn send(&mut self, message: Value) -> Option<Value> {
        writeln!(self.stdin, "{message}").unwrap();
        self.stdin.flush().unwrap();
        let id = message.get("id")?;
        loop {
            let mut line = String::new();
            assert_ne!(
                self.stdout.read_line(&mut line).unwrap(),
                0,
                "stdout closed"
            );
            // Every line on stdout is a JSON-RPC message.
            let reply: Value = serde_json::from_str(&line)
                .unwrap_or_else(|e| panic!("not JSON-RPC: {line:?}: {e}"));
            assert_eq!(reply["jsonrpc"], "2.0", "{reply}");
            if reply.get("id") == Some(id) {
                return Some(reply);
            }
        }
    }

    /// Initializes the session, as a client does first.
    fn initialize(&mut self) -> Value {
        let init = self
            .send(json!({
                "jsonrpc": "2.0", "id": 1, "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "capabilities": {},
                    "clientInfo": {"name": "test", "version": "0"}
                }
            }))
            .unwrap();
        self.send(json!({"jsonrpc": "2.0", "method": "notifications/initialized"}));
        init
    }

    /// Calls `tool`, and asserts that its text is the structured result
    /// and what the CLI prints for `args`, byte for byte.
    fn call_matches_cli(
        &mut self,
        home: &Path,
        id: u64,
        tool: &str,
        arguments: Value,
        args: &[&str],
    ) {
        let call = self
            .send(json!({
                "jsonrpc": "2.0", "id": id, "method": "tools/call",
                "params": {"name": tool, "arguments": arguments.clone()}
            }))
            .unwrap();
        assert_eq!(call["result"]["isError"], false, "{call}");
        let text = call["result"]["content"][0]["text"].as_str().unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(text).unwrap(),
            call["result"]["structuredContent"],
            "{call}"
        );
        // `context` reads the text it is given from stdin.
        let mut child = codecite()
            .args(args)
            .env("XDG_DATA_HOME", home)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let mut pipe = child.stdin.take().unwrap();
        if let Some(content) = arguments.get("content").and_then(Value::as_str) {
            pipe.write_all(content.as_bytes()).unwrap();
        }
        drop(pipe);
        let cli = child.wait_with_output().unwrap();
        assert!(cli.status.success(), "{args:?}: {cli:?}");
        assert_eq!(
            String::from_utf8(cli.stdout).unwrap(),
            format!("{text}\n"),
            "{args:?}"
        );
    }

    /// Closes stdin, which ends the server, and returns its output and
    /// anything left on stdout.
    fn close(self) -> (std::process::Output, String) {
        let Session {
            child,
            stdin,
            mut stdout,
        } = self;
        drop(stdin);
        let out = child.wait_with_output().unwrap();
        let mut rest = String::new();
        stdout.read_line(&mut rest).unwrap();
        (out, rest)
    }
}

#[test]
fn mcp_answers_on_stdout_and_logs_on_stderr() {
    let home = data_home();
    let mut session = Session::start(home.path());
    let init = session.initialize();
    assert_eq!(init["result"]["serverInfo"]["name"], "codecite", "{init}");
    assert!(
        init["result"]["capabilities"]["tools"].is_object(),
        "{init}"
    );

    let list = session
        .send(json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}))
        .unwrap();
    let tools = list["result"]["tools"].as_array().unwrap();
    let mut names: Vec<&str> = tools.iter().map(|t| t["name"].as_str().unwrap()).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "callees",
            "callers",
            "context",
            "corpora",
            "definition",
            "diff",
            "grep",
            "read",
            "references",
            "requirements",
            "search"
        ],
        "{list}"
    );
    for tool in tools {
        assert_eq!(tool["inputSchema"]["type"], "object", "{tool}");
    }

    // Each tool's text is what the CLI prints for the same query, byte for
    // byte: corpora, a search, greps, a read of code and of a spec, an
    // empty search and a definition.
    let cases = [
        ("corpora", json!({}), vec!["corpora"]),
        (
            "search",
            json!({"query": "validate", "corpus": "demo"}),
            vec!["search", "demo", "validate", "--json"],
        ),
        (
            "search",
            json!({"query": "proof", "limit": 1}),
            vec!["search", "demo", "proof", "--limit", "1", "--json"],
        ),
        (
            "search",
            json!({"query": "zzzz"}),
            vec!["search", "demo", "zzzz", "--json"],
        ),
        (
            "grep",
            json!({"pattern": "valid", "limit": 2}),
            vec!["grep", "demo", "valid", "--limit", "2", "--json"],
        ),
        (
            "grep",
            json!({"pattern": "MUST", "fixed": true, "only": "spec"}),
            vec![
                "grep", "demo", "MUST", "--fixed", "--only", "spec", "--json",
            ],
        ),
        (
            "read",
            json!({"citation": "RFC 9449 §4.3"}),
            vec!["read", "demo", "RFC 9449 §4.3", "--json"],
        ),
        // A document by its own name, which has no alias.
        (
            "read",
            json!({"citation": "house-rules §1"}),
            vec!["read", "demo", "house-rules §1", "--json"],
        ),
        (
            "requirements",
            json!({"citation": "house-rules Section 1"}),
            vec!["requirements", "demo", "house-rules Section 1", "--json"],
        ),
        (
            "read",
            json!({"citation": "app@0123456:src/lib.rs#L1-L3", "max_lines": 2}),
            vec![
                "read",
                "demo",
                "app@0123456:src/lib.rs#L1-L3",
                "--max-lines",
                "2",
                "--json",
            ],
        ),
        // Numbered text is the CLI's too, and a spec section ignores the
        // option on both sides.
        (
            "read",
            json!({"citation": "app@0123456:src/lib.rs#L1-L3", "max_lines": 2, "numbered": true}),
            vec![
                "read",
                "demo",
                "app@0123456:src/lib.rs#L1-L3",
                "--max-lines",
                "2",
                "--json",
                "--numbered",
            ],
        ),
        (
            "read",
            json!({"citation": "RFC 9449 §4.3", "numbered": true}),
            vec!["read", "demo", "RFC 9449 §4.3", "--json", "--numbered"],
        ),
        (
            "definition",
            json!({"symbol": "validate"}),
            vec!["def", "demo", "validate", "--json"],
        ),
        (
            "context",
            json!({"path": "/nonexistent/app/handler.py", "content": "import requests\n"}),
            vec![
                "context",
                "demo",
                "/nonexistent/app/handler.py",
                "--json",
                "--stdin",
            ],
        ),
        (
            "context",
            json!({"path": "/nonexistent/README.md"}),
            vec!["context", "demo", "/nonexistent/README.md", "--json"],
        ),
        (
            "diff",
            json!({"document": "rfc9449", "section": "4.3"}),
            vec!["diff", "demo", "rfc9449", "--section", "4.3", "--json"],
        ),
    ];
    for (id, (tool, arguments, args)) in (3..).zip(cases) {
        session.call_matches_cli(home.path(), id, tool, arguments, &args);
    }

    // A typed error is a tool error, with the message the CLI prints.
    let call = session
        .send(json!({
            "jsonrpc": "2.0", "id": 99, "method": "tools/call",
            "params": {"name": "read", "arguments": {"citation": "RFC 9449 §4.9"}}
        }))
        .unwrap();
    assert_eq!(call["result"]["isError"], true, "{call}");
    let error = &call["result"]["structuredContent"]["error"];
    assert_eq!(error["kind"], "no_such_section", "{call}");
    assert_eq!(
        error["candidates"],
        json!(["rfc9449@sha256:1a2b3c4d5e6f#section-4.3"])
    );
    let cli = codecite()
        .args(["read", "demo", "RFC 9449 §4.9"])
        .env("XDG_DATA_HOME", home.path())
        .output()
        .unwrap();
    assert!(!cli.status.success());
    let stderr = String::from_utf8(cli.stderr).unwrap();
    assert!(
        stderr.contains(error["message"].as_str().unwrap()),
        "{stderr}"
    );

    // Closing stdin ends the server cleanly.
    let (out, rest) = session.close();
    assert!(out.status.success(), "{out:?}");
    assert_eq!(rest, "", "stdout after the last response");
    let stderr = String::from_utf8(out.stderr).unwrap();
    assert!(
        stderr.contains("serving the corpora in"),
        "stderr: {stderr}"
    );
}

#[test]
fn mcp_cuts_a_mebibyte_line_as_the_cli_does() {
    // A data home whose one corpus holds a file whose only line is 1 MiB.
    let mut line = "token ".repeat(1024 * 1024 / 6 + 1);
    line.truncate(1024 * 1024);
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("codecite");
    std::fs::create_dir_all(&dir).unwrap();
    let mut store = Store::open_read_write(&dir.join("big.db")).unwrap();
    let app = store
        .upsert_source(&SourceRecord {
            name: "app",
            kind: "local",
            url: "/src/app",
            revision: "0123456789abcdef0123456789abcdef01234567",
            is_current: true,
            obsoleted_by: None,
            updated_by: None,
            role_globs: None,
        })
        .unwrap();
    let chunk = ChunkRecord {
        kind: "window",
        start_line: 1,
        end_line: 1,
        text: &line,
        number: None,
        anchor: None,
        title: None,
        parent: None,
        strength: &[],
        symbol: None,
        test: false,
    };
    let bundle = DocumentRecord {
        path: "dist/bundle.txt",
        language: None,
        content_hash: b"bundle",
        size_bytes: 1024 * 1024,
        dirty: false,
        text: Some(&line),
        chunks: vec![chunk],
    };
    store.write_document(app, &bundle).unwrap();
    store.set_indexed_at(30).unwrap();
    drop(store);

    let mut session = Session::start(home.path());
    session.initialize();
    let limit = DEFAULT_MAX_RESULTS.to_string();
    let citation = "app@0123456:dist/bundle.txt#L1";
    session.call_matches_cli(
        home.path(),
        2,
        "search",
        json!({"query": "token", "limit": DEFAULT_MAX_RESULTS}),
        &["search", "big", "token", "--limit", &limit, "--json"],
    );
    session.call_matches_cli(
        home.path(),
        3,
        "read",
        json!({"citation": citation, "max_lines": 1}),
        &["read", "big", citation, "--max-lines", "1", "--json"],
    );
    // And what they return is cut to the budgets.
    let search = session
        .send(json!({
            "jsonrpc": "2.0", "id": 4, "method": "tools/call",
            "params": {"name": "search", "arguments": {"query": "token"}}
        }))
        .unwrap();
    let top = &search["result"]["structuredContent"]["results"][0];
    assert_eq!(top["snippet"].as_str().unwrap().len(), MAX_SNIPPET_BYTES);
    assert_eq!(top["snippet_truncated"], true);
    let read = session
        .send(json!({
            "jsonrpc": "2.0", "id": 5, "method": "tools/call",
            "params": {"name": "read", "arguments": {"citation": citation}}
        }))
        .unwrap();
    let read = &read["result"]["structuredContent"];
    assert_eq!(read["text"].as_str().unwrap().len(), MAX_READ_BYTES);
    assert_eq!(read["truncated"], true);
    let (out, _) = session.close();
    assert!(out.status.success(), "{out:?}");
}

/// The SCIP fixture crate and its index, from `codecite-index`'s tests.
const SCIP_FIXTURE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../codecite-index/tests/fixtures/scip/app"
);

/// A scratch directory whose data home, `data`, holds one corpus, `demo`,
/// indexed from a git checkout of the SCIP fixture crate with its
/// rust-analyzer index, as `tests/graph.rs` builds it.
fn scip_data_home() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let repo = tmp.path().join("app");
    std::fs::create_dir_all(repo.join("src")).unwrap();
    let git = |args: &[&str]| {
        let status = Command::new("git")
            .arg("-C")
            .arg(&repo)
            .args([
                "-c",
                "user.name=codecite",
                "-c",
                "user.email=codecite@example.com",
            ])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .env_remove("GIT_INDEX_FILE")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]);
    for file in ["src/lib.rs", "src/client.rs"] {
        std::fs::copy(Path::new(SCIP_FIXTURE).join(file), repo.join(file)).unwrap();
    }
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "init"]);
    let work = tmp.path().join("work");
    std::fs::create_dir_all(work.join("corpora")).unwrap();
    std::fs::copy(
        Path::new(SCIP_FIXTURE).join("index.scip"),
        work.join("app.scip"),
    )
    .unwrap();
    std::fs::write(
        work.join("corpora/demo.toml"),
        format!(
            "name = \"demo\"\n\n[[source]]\nkind = \"local\"\nname = \"app\"\npath = {:?}\n\
             scip = \"../app.scip\"\n",
            repo.to_str().unwrap()
        ),
    )
    .unwrap();
    let indexed = codecite()
        .args(["index", "demo"])
        .current_dir(&work)
        .env("HOME", tmp.path())
        .env("XDG_DATA_HOME", tmp.path().join("data"))
        .env("XDG_CACHE_HOME", tmp.path().join("cache"))
        .output()
        .unwrap();
    assert!(indexed.status.success(), "{indexed:?}");
    tmp
}

#[test]
fn mcp_graph_tools_match_the_cli() {
    let tmp = scip_data_home();
    let home = tmp.path().join("data");
    let mut session = Session::start(&home);
    session.initialize();
    let cases = [
        (
            "references",
            json!({"symbol": "check"}),
            vec!["refs", "demo", "check", "--json"],
        ),
        (
            "callers",
            json!({"symbol": "check", "depth": 3}),
            vec![
                "graph", "callers", "demo", "check", "--depth", "3", "--json",
            ],
        ),
        (
            "callees",
            json!({"symbol": "login", "depth": 2}),
            vec![
                "graph", "callees", "demo", "login", "--depth", "2", "--json",
            ],
        ),
    ];
    for (id, (tool, arguments, args)) in (2..).zip(cases) {
        session.call_matches_cli(&home, id, tool, arguments.clone(), &args);
        // And each answer has something in it to compare.
        let call = session
            .send(json!({
                "jsonrpc": "2.0", "id": id + 10, "method": "tools/call",
                "params": {"name": tool, "arguments": arguments}
            }))
            .unwrap();
        let results = &call["result"]["structuredContent"]["results"];
        assert!(!results.as_array().unwrap().is_empty(), "{tool}: {call}");
    }
    let (out, _) = session.close();
    assert!(out.status.success(), "{out:?}");
}
