# `codecite serena` Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** `codecite serena def|references|implementations` answers from the working tree through one shared Serena server, with a citation wherever one is true.

**Architecture:** A module `crates/codecite/src/serena.rs` with three submodules: `server.rs` owns codecite's private `SERENA_HOME`, the process and HTTP; `parse.rs` turns Serena's answers into typed results or errors; `place.rs` decides how a result is cited. The server is Serena's own `serena start-project-server`, started in the background on a free port and reused by every later call. Nothing reaches `search`, `def`, `refs` or the MCP server.

**Tech Stack:** Rust 1.99.1, clap, `ureq` 3 and `serde_json` (both already workspace dependencies), `std::fs::File::try_lock`, the `ps` and `kill` programs.

**Spec:** `docs/superpowers/specs/2027-01-01-serena-design.md`, Part 2.

## Global Constraints

- Serena is GPL-3.0-or-later. Run it as a program; never copy, bundle or link its code. Recorded answers are its output over toy code written here.
- Supported versions: `SUPPORTED: &[(u32, u32)] = &[(2, 1)]`, major and minor of `serena --version` (`Serena 2.1.0`). Any other is refused by name, with the supported ones.
- Never read, write or pass on the user's own `SERENA_HOME` or `~/.serena`. Every `serena` process codecite runs, `--version` included, gets codecite's `SERENA_HOME`: even `serena --help` creates the folder.
- Never print or log the secret, in errors and `--json` too.
- `unsafe_code` is forbidden in the workspace, so no `libc` calls: signal with `kill`, inspect with `ps`.
- Run git only through `codecite_core::git::command`, and never `git status` or `git diff`: a repository's config can make them run programs.
- Escape everything from Serena or the repository with `escape_controls` in human output.
- CI needs no Serena. Unix only; elsewhere every subcommand says it isn't supported.
- All subcommands take `--path <DIR>` and `--json`, as `crates/codecite/src/codegraph.rs` does.

## What Serena 2.1.0 does

Seen on a real install on 2027-01-01. Task 1 records the same answers as fixtures; where a recording differs from this list, the recording wins.

**Config**
- Serena fills in a partial `serena_config.yml` and rewrites the file each time it loads it, adding an `auth_secret: <uuid>` line when there is none.
- A config with no `trusted_project_path_patterns` is taken for an old install and becomes `'**'`: **every repository is trusted**, so a repository's own settings could name commands to run. Codecite's config must say `trusted_project_path_patterns: []`.
- `projects:` accepts a JSON array. A listed folder with no `.serena/project.yml` is dropped without a word, and lookups in it get a bare 500.
- `serena project create <dir>` writes `.serena/project.yml` and exits 1 when that file exists. `serena project index` accepts an existing file but starts language servers and reads the whole repository.
- With no source files it knows, `create` exits 0 and says no language servers are configured.
- `agent_interface: REPL` in a repository's `project.yml` doesn't affect the project server; the global setting decides.

**HTTP** (`Authorization: Bearer <secret>` on every request)
- `GET /heartbeat`: 200 `{"status":"alive"}`, or 401 for a wrong secret.
- `POST /query_project` with `{"project_name": "<root>", "tool_name": "...", "tool_params_json": "<JSON as a string>"}`. The answer is `text/html` whatever it holds: JSON, or plain text for an error, both with 200. An unregistered repository or a tool that writes gets an HTML 500.
- Queries run one at a time across all repositories.

**Answers** (lines count from 0)
- `find_symbol` (`name_path_pattern`, `relative_path`, `max_answer_chars`) and `find_implementations` (`name_path`, `relative_path`, `max_answer_chars`): `[{"name_path", "kind", "relative_path", "body_location": {"start_line", "end_line"}}]`, or `[]`.
- `find_referencing_symbols` (same arguments as implementations): `{"<path>": {"<Kind>": [{"name_path", "body_location", "content_around_reference"}]}}`, or `{}`. `body_location` is the *enclosing symbol's*. The reference's own line is only in `content_around_reference`, whose lines start `  >   8:` for the reference and `...   7:` for context. Two uses on one line are two equal entries. Kind `File` means module level.
- A leading slash makes a name exact: `/scale` doesn't match `inner/scale`.
- Errors seen with 200: `FileNotFoundError: ...`; `SolidLSPException: ...` holding `Unhandled method textDocument/implementation (-32601)` when the language server has no such lookup; `The answer is too long (N characters). ...`, which can be followed by JSON counts.

**Process**
- Startup took about 2 s. SIGTERM ended the server and its language servers. `ps` shows `<python> <path>/serena start-project-server --port <N>`.
- A taken port: it prints `Address already in use` and exits.

## Decisions

These settle the design's "Left to the builder".

| Question | Decision |
| --- | --- |
| Files | Under `project_dirs().data_dir()/serena/` (mode 0700): `home/` (its `SERENA_HOME`), `projects.json` (array of canonical roots), `server.json`, `server.log`, `lock` |
| Who writes the config | codecite writes `home/serena_config.yml` whole before each start, mode 0600, from `projects.json`. It leaves out `auth_secret`, so each start gets a new one |
| Reading the secret | One line scan for `auth_secret:` after the server has started, trimming quotes. No YAML dependency |
| Port | A free one: bind `127.0.0.1:0`, read the port, drop the listener, pass `--port`. Retry twice if the server exits at once. Serena's default (24225) may be the user's own server |
| `server.json` | `{"pid", "port", "started", "version", "warm": [roots]}`. `started` is `ps -o lstart=` under `LC_ALL=C`. `warm` lists repositories that have answered once; two lookups writing it at once can lose an entry, which only costs a longer limit next time |
| Is it still ours | The PID's `lstart` equals `started` and its command holds `start-project-server --port <port>`. Checked before sending the secret and before any signal |
| Timeouts | Heartbeat 2 s; start 30 s; the first lookup in a repository 250 s (over Serena's own 240 s `tool_timeout`, so Serena's message arrives first); later ones 60 s. Task 1 measures before these are fixed |
| A repository with a `.serena/project.yml` | `add` skips `project create` and only registers it |
| Citing | `repo@<sha>:path#L…` when the file's bytes hash to its blob in HEAD; else `path:lines · uncommitted`. `repo` is the name `RepoCorpus::discover` gives |
| Answer size | Always send `max_answer_chars: 10000000`. An answer that is too long anyway is an error, never a partial list |

## Review Focus

- **A proxy in the environment.** `ureq` reads `HTTP_PROXY`, which would send the secret to the proxy. The agent must set `.proxy(None)`. Task 3 pins it.
- **A recycled PID or port after a reboot.** `stop` must not kill, and a lookup must not send the secret to, a process that isn't the server. Task 3 pins both.
- **Two uses on one line, and two functions called `run`.** The first prints one line with `×2`; the second fails and lists both. Tasks 2 and 5 pin them.
- **A file converted on checkout (CRLF) or edited but not saved as a commit.** Its bytes differ from the blob, so it is `uncommitted`, never a wrong citation. Task 4 pins it.
- **A lookup waiting behind another repository's first load.** It can pass 60 s. The timeout message says the server may be busy and to try again, and the server is left running. Task 5 pins it.

---

### Task 1: Record real answers

**Files:**
- Create: `crates/codecite/tests/fixtures/serena/record.py` (run by hand), `toy-py/`, `toy-rs/` and `answers/*.txt` beside it

**Interfaces:**
- Produces: `answers/<name>.txt`, each the exact body of one reply, named as below. Later tests read them with `include_str!`.

- [ ] **Step 1:** Write the toys exactly, since Task 2 pins their line numbers. Store the Rust manifest as `Cargo.toml.txt`, so the workspace never sees it.

```python
# toy-py/src/shapes.py (this comment is not in the file; line 1 is the import)
from abc import ABC, abstractmethod


class Shape(ABC):
    @abstractmethod
    def area(self) -> float: ...


class Square(Shape):
    def __init__(self, side: float) -> None:
        self.side = side

    def area(self) -> float:
        return scale(self.side) * self.side


def scale(x: float) -> float:
    return x * 1.0
```

```python
# toy-py/src/report.py (likewise)
from shapes import Square, scale

TOTAL = scale(2)


def report() -> float:
    a = scale(3)
    b = scale(4)
    return Square(a).area() + b


class Square2:
    def area(self) -> float:
        return 1.0
```

```rust
// toy-rs/src/lib.rs (likewise)
pub trait Shape {
    fn area(&self) -> f64;
}

pub struct Square(pub f64);

impl Shape for Square {
    fn area(&self) -> f64 {
        scale(self.0) + scale(1.0)
    }
}

pub fn scale(x: f64) -> f64 {
    x
}

pub mod inner {
    pub fn scale(x: f64) -> f64 {
        x
    }
}
```

- [ ] **Step 2:** Write `record.py`. It copies each toy to a temporary folder, runs `git init` and commits, makes a temporary `SERENA_HOME` with the config above, runs `serena project create`, starts the server on a free port, saves each body, prints how long each call took, and stops the server in a `finally`. It replaces the temporary root with `/repo`.
- [ ] **Step 3:** Record: `def-one` (`Square/area`), `def-many` (`area`), `def-none` (`nope`), `def-missing-file`, `refs` (`/scale`, Python), `refs-none`, `refs-same-line` (`/scale`, Rust), `impls` (`/Shape`, Rust), `impls-none`, `impls-unsupported` (Python), `too-long` (`max_answer_chars: 40`), `too-long-counts` (references, 300), `unregistered` (500), `bad-secret` (401), `heartbeat`, `no-language-server` (a repository with only a text file).
- [ ] **Step 4:** Compare each with "What Serena 2.1.0 does" and correct that list here where they differ.
- [ ] **Step 5:** Time the first and second lookup in this repository's own worktree (Rust) the same way. If the first takes over 120 s, set the first-lookup limit to twice the measured time and change the Decisions row.
- [ ] **Step 6:** Check no secret, home directory or user name is in the files: `grep -rniE "auth_secret|bearer|/home/|/Users/" crates/codecite/tests/fixtures/serena/answers` prints nothing. Commit: `test(serena): record answers from Serena 2.1.0`.

### Task 2: Parse answers

**Files:**
- Create: `crates/codecite/src/serena/parse.rs`, `crates/codecite/src/serena.rs` (module declarations only); Modify: `crates/codecite/src/main.rs` (`mod serena;`)
- Test: unit tests in `parse.rs`

**Interfaces:**
- Produces:

```rust
pub(super) struct Symbol { pub name_path: String, pub kind: String, pub path: String, pub start: u32, pub end: u32 } // lines from 1
pub(super) struct Reference { pub path: String, pub line: u32, pub within: String, pub within_kind: String, pub uses: u32 }
#[derive(Debug, PartialEq)]
pub(super) enum AnswerError { Unsupported, TooLong, NoSuchFile, Serena(String), Unreadable(String) }
pub(super) fn symbols(body: &str) -> Result<Vec<Symbol>, AnswerError>;
pub(super) fn references(body: &str) -> Result<Vec<Reference>, AnswerError>;
```

- [ ] **Step 1: Write the failing tests**, each over its fixture:

```rust
// def-one
assert_eq!((s[0].path.as_str(), s[0].start, s[0].end), ("src/shapes.py", 13, 14));
// refs-same-line: two equal entries, one result
assert_eq!((r.len(), r[0].line, r[0].uses), (1, 9, 2));
// refs: sorted by path then line; the import is at module level
assert_eq!((r[0].line, r[0].within_kind.as_str()), (1, "File"));
// def-none, refs-none
assert!(symbols(DEF_NONE).unwrap().is_empty() && references(REFS_NONE).unwrap().is_empty());
assert_eq!(symbols(IMPLS_UNSUPPORTED), Err(AnswerError::Unsupported));
assert_eq!(references(TOO_LONG_COUNTS), Err(AnswerError::TooLong));
assert_eq!(symbols(DEF_MISSING_FILE), Err(AnswerError::NoSuchFile));
```

  Also `garbage_is_unreadable`: `""`, `"null"`, `"[1]"`, `"{}"` passed to `symbols`, `"[]"` passed to `references`, a missing `body_location`, a negative line, and a `content_around_reference` with no `  >` line each give `Unreadable`. And `an_error_is_cut`: `Serena(text)` holds the first line, at most 300 characters.

- [ ] **Step 2:** `cargo test -p codecite --locked serena::parse`. Expected: FAIL, functions missing.
- [ ] **Step 3:** Implement. Parse as JSON first; only text that isn't JSON is matched against the known errors. Reference lines come from every line of `content_around_reference` starting with `  >`, then spaces, digits and `:`.
- [ ] **Step 4:** Run again. Expected: PASS. Commit: `feat(serena): parse Serena's lookup answers`.

### Task 3: The shared server

**Files:**
- Create: `crates/codecite/src/serena/server.rs`, `crates/codecite/tests/serena.rs`
- Modify: `crates/codecite/Cargo.toml` (`ureq.workspace = true`), `crates/codecite/src/main.rs`

**Interfaces:**
- Produces:

```rust
pub(super) struct Home { /* <data dir>/serena */ }
impl Home {
    pub fn open() -> anyhow::Result<Home>;                        // creates it, mode 0700
    pub fn version(&self) -> anyhow::Result<String>;              // "2.1.0"; not installed or unsupported is an error
    pub fn projects(&self) -> anyhow::Result<Vec<PathBuf>>;
    pub fn register(&self, root: &Path) -> anyhow::Result<bool>;  // false if it was there; stops a running server
    pub fn running(&self) -> anyhow::Result<Option<Server>>;      // ours and answering the heartbeat
    pub fn ensure(&self) -> anyhow::Result<Server>;               // starts one if needed, under `lock`
    pub fn stop(&self) -> anyhow::Result<bool>;                   // false if none was running
}
pub(super) struct Server { pub pid: u32, pub port: u16, pub version: String }
impl Server {
    pub fn query(&self, root: &Path, tool: &str, params: &serde_json::Value) -> anyhow::Result<String>;
    pub fn memory_bytes(&self) -> Option<u64>;                    // the process and its descendants
}
```

**The fake.** Tests put a `serena` shell script first on `PATH`. For `--version` it prints `Serena ${FAKE_VERSION:-2.1.0}`; for `project create` it makes `.serena/project.yml`. For `start-project-server` it appends a line to `$FAKE_LOG`, writes an `auth_secret:` line into `$SERENA_HOME/serena_config.yml` and runs, as a child it kills on TERM, the test binary itself with `--ignored --exact fake_server`. That ignored test serves HTTP on the port with `std::net::TcpListener`: it checks the bearer secret, picks an `answers/` file by tool and name, answers 500 for a root not in the config's `projects`, and appends each request's path and headers to `$FAKE_LOG`. The script stays alive as the recorded PID, so `ps` shows the command line the check looks for. Each test's cleanup runs `codecite serena stop`.

- [ ] **Step 1: Write the failing tests**, which drive the binary through `add`, `def`, `status` and `stop`:
  - `two_first_calls_start_one_server`: two `codecite serena def Square/area` processes at once; `$FAKE_LOG` has one start line and both succeed.
  - `a_second_call_reuses_the_server`: one start line after two calls, and only the first prints `started Serena 2.1.0 in the background` on stderr.
  - `the_server_outlives_the_command`: the PID is alive after the command exits.
  - `the_config_trusts_nothing`: the written config has `agent_interface: tools`, `web_dashboard: false` and `trusted_project_path_patterns: []`, is mode 0600, and its `projects` is the JSON array of a path holding a space, `#` and `: `.
  - `the_users_serena_home_is_untouched`: with `SERENA_HOME` set to a folder in the test's environment, that folder stays empty.
  - `a_proxy_never_sees_the_secret`: `HTTP_PROXY`, `http_proxy` and `ALL_PROXY` point at a listener that gets no connection.
  - `stop_leaves_a_stranger_alone`: `server.json` naming a live `sleep` process: `stop` says nothing is running, and `sleep` lives.
  - `a_stale_record_starts_again`: `server.json` with a dead PID, whose port a listener now holds: a new server starts and the listener gets no request.
  - `a_server_that_exits_is_reported`: the fake exits at once: the error names `server.log`, within 30 s.
  - `an_unsupported_version_is_refused`: `FAKE_VERSION=3.0.0` gives an error holding `3.0.0` and `2.1`.
  - `not_installed_says_how`: an empty `PATH` gives `Serena is not installed` and `uv tool install -p 3.13 serena-agent`.
- [ ] **Step 2:** `cargo test -p codecite --test serena --locked`. Expected: FAIL.
- [ ] **Step 3:** Implement, and wire those four subcommands with plain output: `def` prints one `<path>:<start>-<end>` per line, `status` the version, PID and port. Task 5 finishes them. Start the server with `SERENA_HOME` set, stdin null, stdout and stderr to `server.log` (truncated each start), the working directory `home/` and `CommandExt::process_group(0)`, so Ctrl-C in the terminal doesn't end it. Poll the heartbeat every 50 ms. Configure `ureq` with `.proxy(None)` and `.http_status_as_error(false)`, and stop reading a body at 64 MiB. `lock` is taken with `try_lock` every 20 ms for up to 40 s, as `crates/codecite-core/src/store/run.rs` does, and held for start, register and stop, never for a query. Write JSON files to a temporary name and rename. `stop` sends TERM, waits 10 s, checks again that it is still ours, then sends KILL.
- [ ] **Step 4:** Run again. Expected: PASS, and `pgrep -f start-project-server` finds nothing the tests started. Commit: `feat(serena): start one shared Serena server`.

### Task 4: Cite only what is committed

**Files:**
- Create: `crates/codecite/src/serena/place.rs`, with unit tests

**Interfaces:**
- Produces:

```rust
pub(super) struct Places { /* repo name, HEAD, and which paths match it */ }
impl Places {
    pub fn new(root: &Path, paths: &BTreeSet<String>) -> anyhow::Result<Places>;
    pub fn cite(&self, path: &str, start: u32, end: u32) -> Place;
}
#[derive(Serialize)]
pub(super) struct Place { pub citation: Option<String>, pub path: String, pub start_line: u32, pub end_line: u32, pub uncommitted: bool }
impl Place { pub fn human(&self) -> String }
```

- [ ] **Step 1: Write the failing tests** over a temporary repository named `toy`:
  - committed: `toy@<40 hex>:src/a.py#L3-L5`, and `#L3` for one line;
  - edited, staged, untracked and ignored files: no citation, `src/a.py:3-5 · uncommitted`;
  - no commit yet, so no HEAD: everything is `uncommitted`, no error;
  - committed with LF and checked out as CRLF: `uncommitted`;
  - a path with a space or a leading `:` is found; an absolute path or one with `..` is printed as it is, `uncommitted`, and never opened;
  - a repository whose config sets a clean filter that creates a file: that file is never created.
- [ ] **Step 2:** `cargo test -p codecite --locked serena::place`. Expected: FAIL.
- [ ] **Step 3:** Implement with `codecite_core::freshness::head`, one `git ls-tree -z <head> -- <paths>` with `GIT_LITERAL_PATHSPECS=1` for the blobs, and `git hash-object --no-filters --stdin-paths` for the files. A path holding a newline is `uncommitted`. Abbreviate the commit in human output as `main.rs`'s `abbreviate_commit` does.
- [ ] **Step 4:** Run again. Expected: PASS. Commit: `feat(serena): cite committed lines only`.

### Task 5: The commands

**Files:**
- Modify: `crates/codecite/src/serena.rs`, `crates/codecite/src/main.rs` (`Serena(serena::SerenaCommand)` beside `Codegraph`)
- Test: `crates/codecite/tests/serena.rs`

**Interfaces:**
- Consumes: Tasks 2 to 4.
- Produces: `pub(crate) enum SerenaCommand { Def, References, Implementations, Add, Status, Stop }`, `pub(crate) const HELP: &str`, `pub(crate) fn run(&SerenaCommand) -> anyhow::Result<()>`. Lookups take `<SYMBOL>` and `--file <PATH>`, given from the repository root.

Output, human:

```text
2 references to function scale (toy@1a2b3c4d5e6f:src/lib.rs#L13-L15) · from Serena 2.1.0
toy@1a2b3c4d5e6f:src/lib.rs#L9 · in method impl Shape for Square/area · ×2
```

`def`: `1 definition of <symbol> · from Serena 2.1.0`, then `<place> · <kind> <name path>`. `implementations`: the `references` header, then lines as in `def`. Module level prints `· at module level`. The header counts uses, not lines. JSON: `{"symbol": {...}, "results": [...], "total": n, "serena_version": "2.1.0"}`, each result a `Place` plus `kind` and `name_path`, or `within`, `within_kind` and `uses`; `def` has no `symbol`.

- [ ] **Step 1: Write the failing tests** against the fake:
  - each lookup, human and `--json`, over its fixture, with lines from 1;
  - `def area` lists all three (several is an answer for `def`); `references area` fails and lists each as `<place> · <kind> <name path>`, saying to pass `--file` or a longer name; `references area --file src/report.py` works;
  - the second request sends the found `name_path` with a leading `/`;
  - `def nope` exits 1 with `no symbol`; `refs-none` and `impls-none` exit 0 with `0 references` and `0 implementations`;
  - `impls-unsupported`: an error saying this language's server has no implementations lookup;
  - a repository not added: refused before any server starts, naming `codecite serena add`;
  - `add`: prints what it allows (Serena may run this repository's build code and install language servers), writes `.serena/`, exits 0 twice, leaves an existing `.serena/project.yml` byte for byte, and restarts a running server so the next lookup works; in a linked worktree it registers that worktree's root;
  - `add` with no supported source files: an error, and nothing is registered;
  - a registered repository whose `.serena/project.yml` was deleted: refused, naming `add`;
  - 401, 500, garbage and a closed connection: each an error, never an empty result;
  - a lookup past its limit (override it through a `#[cfg(test)]` unit, not an environment variable): says the server may still be loading or busy and to try again, and leaves it running;
  - `status` when not installed, installed and stopped, and running: version, PID, port, memory, and whether this repository is added. It starts nothing and exits 0;
  - no output of any test, and not `server.json`, holds the secret.
- [ ] **Step 2:** `cargo test -p codecite --test serena --locked`. Expected: FAIL.
- [ ] **Step 3:** Implement, following `codegraph.rs` for argument structs, help text and `to_stdout`/`write_json`. Find the root with `codecite_index::work_tree_root`. Check what codecite can before asking: version, registration, that `.serena/project.yml` exists, and that `--file` is a file inside the root.
- [ ] **Step 4:** Run again. Expected: PASS. Commit: `feat(serena): add codecite serena`.

### Task 6: A real run, and the docs

**Files:**
- Modify: `crates/codecite/tests/serena.rs`, `docs/reference/serena.md`, `docs/usage.md`, `docs/design.md`

- [ ] **Step 1:** Add `#[ignore]` test `real_serena`: copies `toy-py` and `toy-rs`, runs `add`, every lookup and `stop` with the installed Serena and a temporary data directory, and compares with the fixtures' results. Run it: `cargo test -p codecite --test serena --locked -- --ignored --exact real_serena`.
- [ ] **Step 2:** `docs/reference/serena.md`: a section for the command, with real output from Step 1's toys, each subcommand, the trust `add` gives, where the files live, memory use, `stop`, the version rule and the limits. `docs/usage.md`: one table row and a short section beside CodeGraph's.
- [ ] **Step 3:** `docs/design.md`: a row in the command table; the "Language servers" decision; and "Security and privacy", which now says codecite has no network listener and never runs a repository's code. Say that `codecite serena` starts a separate program listening on `127.0.0.1`, which can run a repository's build code, only after `add`.
- [ ] **Step 4:** Run `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, and `npm test` and `npm run build` in `website/`. Expected: all pass. Commit: `docs(serena): document codecite serena`.
- [ ] **Step 5:** Open one PR titled `feat(serena): look symbols up through a shared Serena server`, as `AGENTS.md` describes. `search` and `def` don't change, so say that rather than timing them.
