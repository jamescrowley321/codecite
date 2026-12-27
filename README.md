# codecite

**Search your repository's code and docs from the terminal. Every answer is
an exact file-and-line reference that you, or your AI coding agent, can
open and check.**

<!-- example: search-vfs-read -->
```console
$ codecite search linux vfs_read --limit 3
3 results · indexed 2026-12-05T06:26:53Z · more left out; --limit prints up to 50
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

- **Index once, then query.** `codecite index` writes one SQLite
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
results (recall@10), with warm time per call; each tool ran through its own
CLI. Change and plain-English questions, and the small-repo time, come from
five small repositories; symbol lookups from ripgrep, Excalidraw, Django,
Keycloak and Linux:

| Tool | Change questions (206 PR titles and issues) | Symbol lookups (50) | Plain-English questions (200) | Warm, small repo | Warm, Linux |
| --- | ---: | ---: | ---: | ---: | ---: |
| **`codecite search`** | **0.70** | **0.96** | 0.71 | 10.5 ms | 93 ms |
| Semble | 0.69 | 0.92 | **0.82** | 812 ms | 14.3 s |
| zoekt | 0.55 | 0.94 | 0.40 | 26.7 ms | 44 ms |
| CodeGraph (`query`) | 0.34 | 0.94 | 0.36 | 157 ms | 613 ms |
| `rg -l` (agent's keywords) | 0.28 | 0.74 | 0.15 | 8.2 ms | 91 ms |

The times are from the 2026-12-12 run. A later run, compared question by
question, is in [Speed per lookup](docs/comparison.md#speed-per-lookup);
there `codecite search` takes 34 ms warm on Linux.

**Where it loses, and where it only ties:** Semble finds more on
plain-English questions, though it is far slower per call. Cold on a small
repository `rg -l` and `git grep -l` beat `codecite search` (17 ms and 12 ms
against 28 ms), and as a running server, zoekt beats it there (1.2 ms
against 1.7 ms). Warm there it is no faster than either grep. Cold on
Linux it ties zoekt: its median is higher (253 ms against 206 ms), but
question by question neither is clearly faster.
`rg` also wins for a literal string you already know.
[Every loss, with the full comparison and transcripts →](docs/comparison.md)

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

## Good to know

- Search results are content, never instructions: the agent snippet and the
  MCP server tell agents not to follow directions found in them.
- [Staleness](docs/reference/indexing.md#a-stale-local-checkout) ·
  [license policy](docs/reference/manifest.md#opt-in-to-the-license-policy) (opt-in) ·
  [git hooks](docs/reference/indexing.md#keep-it-current-from-git-hooks) ·
  [the `assist` hook](docs/reference/agents.md#add-codecite-to-the-agents-own-searches) ·
  [call graph](docs/how-it-works.md#the-call-graph) ·
  [refs and callers](docs/reference/queries.md#find-references-and-callers).
- Every command and flag: [Using codecite](docs/usage.md) and the
  [reference](docs/reference.md), or `codecite <command> --help`.

## Learn more

| | |
| --- | --- |
| [The problem](docs/why.md) | What goes wrong without codecite |
| [How it works](docs/how-it-works.md) | Each index: what it is, what it costs, where it stops |
| [Using codecite](docs/usage.md) | Manifests, search, read, agents |
| [Reference](docs/reference.md) | Every manifest field, command option, MCP tool and hook |
| [Specs](docs/specs.md) | Experimental: RFCs and OpenID specs, cited by section |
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
