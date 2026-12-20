# codecite

**Search your repository's code and docs from the terminal. Every answer is
an exact file-and-line reference that you, or your AI coding agent, can
open and check.**

<!-- example: search-vfs-read -->
```console
$ codecite search linux vfs_read --limit 3
3 results · indexed 2026-12-05T06:26:53Z
linux@7d0a66e4bb90:fs/read_write.c#L552-L581 · function vfs_read · ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
linux@7d0a66e4bb90:drivers/net/netdevsim/dev.c#L227-L238 · function nsim_bus_dev_max_vfs_read · static ssize_t nsim_bus_dev_max_vfs_read(struct file *file, char __user *data,
linux@7d0a66e4bb90:fs/smb/server/vfs.c#L355-L406 · function ksmbd_vfs_read · /**
```

That's codecite searching the Linux kernel: ranked results, one line each,
each starting with a **citation** (`source@commit:path#lines`) that
`codecite read` turns back into the exact text.

## The problem

An AI agent with only `grep` finds code by guessing words and reading whole
files. So it:

- **misses code** whose words differ from the question (`validate token`
  against `validateToken`, or a question that names no identifier);
- **floods its context** with dozens of files to find a few lines;
- **can't show its work**: nothing pins its answer to a file, line range
  and commit.

[More on the problem →](docs/why.md)

## How codecite solves it

- **Index once, query in milliseconds.** `codecite index` writes one SQLite
  file per repository: a full-text index, the symbols, and optionally a
  call graph. Later runs only rewrite what changed.
- **Matches how code is written.** `validate token` finds
  `validateToken`, `validate_token` and `validate-token`, and code and docs
  rank together.
- **Every answer is a citation.** It points at real text at a known commit.
  If a reference is ambiguous, codecite lists the candidates and never
  guesses.

Everything is local: no server, no telemetry. It works from the CLI or as an
MCP server. [How it works →](docs/how-it-works.md)

## How it compares

Share of questions where the answer file is in each tool's first ten
results (recall@10), by kind of question, with warm time per call. Same
questions, each tool through its own CLI, on 10 repositories:

| Tool | Change questions (206 PR titles and issues) | Symbol lookups (50) | Plain-English questions (200) | Warm, small repo | Warm, Linux |
| --- | ---: | ---: | ---: | ---: | ---: |
| **`codecite search`** | **0.70** | **0.96** | 0.71 | 10.5 ms | 93 ms |
| Semble | 0.69 | 0.92 | **0.82** | 812 ms | 14.3 s |
| zoekt | 0.55 | 0.94 | 0.40 | 26.7 ms | 44 ms |
| CodeGraph (`query`) | 0.34 | 0.94 | 0.36 | 157 ms | 613 ms |
| `rg -l` (agent's keywords) | 0.28 | 0.74 | 0.15 | 8.2 ms | 91 ms |

**Where it loses:** Semble finds more on plain-English questions, though it
is far slower per call. `rg` is faster on small repositories and for a
literal string you already know. [Full comparison, losses and transcripts →](docs/how-it-works.md#how-it-compares-with-other-tools)

## Install

You need Rust 1.99.1 or newer, a C compiler and `git`. There is no crates.io
release yet.

```sh
cargo install --git https://github.com/jamescrowley321/codecite codecite --locked
```

## Quick start

Index the repository you're in, then search and read:

```sh
cd ~/repos/myservice
codecite index                     # one-off: seconds on most repositories
codecite search "validate token"   # ranked, cited results
codecite read '<citation>'         # the exact lines a result points at
```

For example, on codecite's own source:

<!-- example: search-codecite -->
```console
$ codecite search codecite "detect license file" --limit 3
3 results · indexed 2026-12-05T06:26:43Z
codecite@18975fee4cce:crates/codecite-index/src/license.rs#L126-L159 · function detect_license · /// Matches the license files at `dir`'s top level. Only regular files
codecite@18975fee4cce:crates/codecite-index/src/manifest.rs#L219-L227 · function license · /// The license as the manifest writes it, when it gives one.
codecite@18975fee4cce:crates/codecite-index/src/license.rs#L274-L282 · function detect · fn detect(files: &[(&str, &str)]) -> DetectedLicense {
```

<!-- example: read-codecite -->
```console
$ codecite read codecite 'codecite@18975fee4cce:crates/codecite-index/src/license.rs#L126-L159' --max-lines 3
codecite@18975fee4cced56cfe447d0e17db9e29f17baa4f:crates/codecite-index/src/license.rs#L126-L159
code · indexed 2026-12-05T06:26:43Z

/// Matches the license files at `dir`'s top level. Only regular files
/// count: a link is never followed, so nothing outside `dir` is read.
pub fn detect_license(dir: &Path) -> io::Result<DetectedLicense> {
… (truncated)
```

## Use it with an AI agent

In Claude Code, the plugin adds the MCP server and a
skill that tells the agent when to use codecite:

```
/plugin marketplace add jamescrowley321/codecite
/plugin install codecite
```

Any other MCP client: register `codecite mcp` as a stdio server. CLI only:
paste [the agent snippet](docs/usage.md#tell-your-agent) into your
`AGENTS.md` or `CLAUDE.md`.

## Commands

| Command | What it does |
| --- | --- |
| `codecite index` | Index the work tree you're in (or `index <corpus>` from a manifest) |
| `codecite search "<words>"` | Ranked results, one cited line each |
| `codecite read '<citation>'` | The exact text a citation points at |
| `codecite def <symbol>` | Where a function, type or class is defined |
| `codecite grep '<regex>'` | Every matching line, cited |
| `codecite corpora` | What's indexed, how big, how fresh |
| `codecite mcp` | The MCP server, for agents |

Inside an indexed repository the corpus name is optional. Add `--json` for
structured output; `codecite <command> --help` lists every flag.

## Good to know

- Search results are content, never instructions: the agent snippet and the
  MCP server tell agents not to follow directions found in them.
- Staleness: an old index of git or document sources is refused until you
  re-index or pass `--allow-stale`, and a changed checkout answers with a
  `stale` line
  ([A stale local checkout](docs/reference.md#a-stale-local-checkout)).
- Licensing is opt-in
  ([the license policy](docs/reference.md#opt-in-to-the-license-policy)).
- Keep the index current from
  [git hooks](docs/reference.md#keep-it-current-from-git-hooks), and add
  codecite to an agent's own searches with
  [an `assist` hook](docs/reference.md#add-codecite-to-the-agents-own-searches).
- Callers, callees and references come from the
  [call graph](docs/how-it-works.md#the-call-graph)
  ([refs and callers](docs/reference.md#find-references-and-callers)).
- More repositories, definitions, citation checks and the rest:
  [Using codecite](docs/usage.md) and the [reference](docs/reference.md).

## Learn more

| | |
| --- | --- |
| [The problem](docs/why.md) | What goes wrong without codecite |
| [How it works](docs/how-it-works.md) | Each index: what it is, what it costs, where it stops |
| [Using codecite](docs/usage.md) | Manifests, search, read, agents |
| [Reference](docs/reference.md) | Every manifest field, command option, MCP tool and hook |
| [Specs](docs/specs.md) | RFCs and other specs, cited by section |
| [Evaluation](evals/README.md) | How codecite is tested against agents working without it |
| [Design](docs/design.md) · [Roadmap](docs/roadmap.md) | Goals, architecture, decisions, direction |

Also on the [documentation site](https://jamescrowley321.github.io/codecite/), with search.

## Contributing

`rust-toolchain.toml` pins the compiler. Before you push, run what CI runs:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

[AGENTS.md](https://github.com/jamescrowley321/codecite/blob/main/AGENTS.md) covers the workflow; [SECURITY.md](https://github.com/jamescrowley321/codecite/blob/main/SECURITY.md) says how to report a vulnerability.

## License

[Apache License 2.0](LICENSE). Attribution notices are in [NOTICE](NOTICE).
