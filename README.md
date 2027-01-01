# codecite

**Answers about your code, with the lines to prove them.**

codecite indexes your code, docs and team rules into one local file. You and
your coding agent ask it questions, and every answer points to a file, a line
range and a commit that anyone can open and check.

Here it is on the Linux kernel. Search for a name, then read the top result:

<!-- example: search-vfs-read -->
```console
$ codecite search linux vfs_read --limit 3
3 results · indexed 2026-12-05T06:26:53Z · more left out; --limit prints up to 50
linux@7d0a66e4bb90:fs/read_write.c#L552-L581 · function vfs_read · ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
linux@7d0a66e4bb90:drivers/net/netdevsim/dev.c#L227-L238 · function nsim_bus_dev_max_vfs_read · static ssize_t nsim_bus_dev_max_vfs_read(struct file *file, char __user *data,
linux@7d0a66e4bb90:fs/smb/server/vfs.c#L355-L406 · function ksmbd_vfs_read · /**
```

<!-- example: read-vfs-read -->
```console
$ codecite read linux 'linux@7d0a66e4bb90:fs/read_write.c#L552-L581' --max-lines 6
linux@7d0a66e4bb9081d75c82ec4957c50034cb0ea449:fs/read_write.c#L552-L581
code · indexed 2026-12-05T06:26:53Z

552: ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
553: {
554: 	ssize_t ret;
555:
556: 	if (!(file->f_mode & FMODE_READ))
557: 		return -EBADF;
… (truncated: 6 of 30 lines; --max-lines prints up to 500)
```

## What you can ask

| Question | Command |
| --- | --- |
| Where is the code or doc about this? | [`codecite search "validate token"`](docs/usage.md#search) |
| Where is this defined? | [`codecite def validateToken`](docs/usage.md#find-a-definition) |
| Show me the exact lines | [`codecite read '<citation>'`](docs/usage.md#read) |
| Who calls this? | [`codecite graph callers`](docs/reference/queries.md#find-references-and-callers), or [`codecite codegraph callers`](docs/usage.md#read-a-codegraph-index) |
| Which of our rules apply to this file? | [`codecite context`](docs/reference/house-rules.md#get-the-rules-for-a-file) |
| Do our docs still point at real code? | [`codecite cite check`](docs/reference/citations.md#check-every-citation-in-ci) |

## Install

Download the archive for your machine from the
[latest release](https://github.com/jamescrowley321/codecite/releases/latest), unpack it and put `codecite` on your
`PATH`. There are builds for Linux (x86_64 and ARM, glibc 2.35 or newer) and
Apple Silicon Macs. You also need `git`.

Or build it with Rust 1.99.1 or newer and a C compiler:

```sh
cargo install codecite --locked
```

That leaves out the optional [embedding model](docs/reference/indexing.md#embed-the-chunks),
which the downloads include.

[Check a download before you run it →](docs/reference/releases.md)

## Try it on your repository

```sh
cd your-repo
codecite index                     # no config file needed
codecite search "validate token"   # ranked results, each with a citation
codecite read '<citation>'         # paste a citation from the results
```

Run `codecite index` again after you change code. It only rewrites what
changed.

## Connect your agent

In Claude Code, the plugin adds codecite's tools, a skill that says when to
use them, and hooks that add its results to the agent's own searches:

```
/plugin marketplace add jamescrowley321/codecite
/plugin install codecite
```

For any other MCP client, register `codecite mcp` as a stdio server. For an
agent that only has a shell, paste
[this snippet](docs/usage.md#tell-your-agent) into your `AGENTS.md` or
`CLAUDE.md`.

## Already use CodeGraph? Keep it

codecite reads the [CodeGraph](https://github.com/colbymchenry/codegraph)
index already in your repository. It never changes the index, and it marks
results whose file has changed since CodeGraph ran.

```sh
codecite codegraph search "validate token"    # find symbols
codecite codegraph callers validateToken      # who calls it, and on which lines
codecite codegraph sql 'SELECT kind, count(*) FROM nodes GROUP BY kind'
```

It reads the index format CodeGraph 1.6 writes and refuses any other.
[More on CodeGraph →](docs/usage.md#read-a-codegraph-index)

## What else it does

- **Searches code and docs together.** One ranked list covers source,
  Markdown and [any other repositories you add](docs/reference/manifest.md#write-a-manifest).
  `validate token` also finds `validateToken` and `validate_token`.
- **Hands agents your house rules.** Write rules in Markdown and say which
  files they cover. With the plugin, an agent sees the ones that apply before
  it edits a file. [House rules →](docs/reference/house-rules.md)
- **Keeps references honest.** Run `codecite cite check` in CI, and the build
  fails when a doc cites code that no longer exists.
  [Check citations in CI →](docs/reference/citations.md#check-every-citation-in-ci)
- **Finds callers from a SCIP index** too, if your language's indexer writes
  one. [The call graph →](docs/how-it-works.md#the-call-graph)
- **Reads specs by section**, such as RFC 9449 §4.3, and lists what a section
  requires. Experimental. [Specs →](docs/specs.md)
- **Stays on your machine.** No server to run and no telemetry.

## When to use something else

For an exact string you already know, use `rg`. For questions in plain
English, Semble finds the answer more often.

This is how often each tool put a right file in its first ten results:

<!-- side-by-side-table:begin -->
<!-- Generated by `uv run side-by-side docs --readme` from experiments/side-by-side/results/; edit the generator, not this block. -->

| Tool | Change questions (206 PR titles and issues) | Symbol lookups (50) | Plain-English questions (200) |
| --- | ---: | ---: | ---: |
| **`codecite search`** | **0.70** | **0.96** | 0.71 |
| Semble | **0.69** | **0.92** | **0.82** |
| zoekt | 0.55 | **0.94** | 0.40 |
| CodeGraph (`query`) | 0.34 | **0.94** | 0.36 |
| `rg -l` (agent's keywords) | 0.28 | 0.74 | 0.15 |

Bold marks the best figure and any tie with it, a gap of 0.05 or less. codecite's ranking was tuned on the change questions, so its figure there may flatter it.

<!-- side-by-side-table:end -->

[The full comparison, with every loss →](docs/comparison.md)

## Learn more

| | |
| --- | --- |
| [Using codecite](docs/usage.md) | The everyday guide |
| [Reference](docs/reference.md) | Every command, option, manifest field and MCP tool |
| [How it works](docs/how-it-works.md) | What each index is, what it costs and where it stops |
| [The problem](docs/why.md) | What goes wrong when an agent only has `grep` |
| [Evaluation](evals/README.md) | How codecite is tested with and without agents |
| [Design](docs/design.md) · [Roadmap](docs/roadmap.md) | Decisions and direction |

The same pages are on the
[documentation site](https://jamescrowley321.github.io/codecite/), with search.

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
