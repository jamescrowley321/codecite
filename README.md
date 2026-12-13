# codecite

**Search your repository's code and docs from the terminal. Every answer
comes back as an exact file-and-line reference that you, or your AI coding
agent, can open and check.**

<!-- example: search-vfs-read -->
```console
$ codecite search linux vfs_read --limit 3
3 results · indexed 2026-12-05T06:26:53Z
linux@7d0a66e4bb90:fs/read_write.c#L552-L581 · function vfs_read · ssize_t vfs_read(struct file *file, char __user *buf, size_t count, loff_t *pos)
linux@7d0a66e4bb90:drivers/net/netdevsim/dev.c#L227-L238 · function nsim_bus_dev_max_vfs_read · static ssize_t nsim_bus_dev_max_vfs_read(struct file *file, char __user *data,
linux@7d0a66e4bb90:fs/smb/server/vfs.c#L355-L406 · function ksmbd_vfs_read · /**
```

That's codecite searching the Linux kernel. You get back the functions, types
and doc sections whose words match the query, ranked, one line each. Each line starts with
a **citation** (`source@commit:path#lines`), and `codecite read` turns that
citation back into the exact text.

## What it's for

- **Finding where something lives** when you don't know the name to grep for.
  `validate token` finds `validateToken`, `validate_token` and
  `validate-token`, and code and docs are ranked together.
- **Giving AI agents something better than grep.** An agent that greps wide
  and reads whole files burns context and fills the gaps from memory. With
  codecite it gets a short ranked list, then reads only the lines it needs,
  pinned to a commit. It works over the CLI or an MCP server.
- **Answers you can check.** A reference always points at real text at a
  known commit. If a reference is ambiguous, codecite lists the candidates
  and never guesses.

It isn't a replacement for `rg`. For a literal string, `rg` is still the
right tool. codecite is for "where is the code that does X?" and "show me
exactly that".

How it compares, on the same questions sent to each tool's own CLI: on
406 labelled questions over five small repositories (PR titles and issues,
and plain-English questions about behaviour), `codecite search` puts the
answer file in its first ten far more often than `rg -l` or `git grep -l`
fed an agent's keywords, zoekt, CodeGraph, Codanna, Probe or ck. Semble is
level with it on the PR questions and finds more on the plain-English ones,
at about 0.8 s a call against codecite's 10 ms.
[How it compares with other tools](docs/how-it-works.md#how-it-compares-with-other-tools)
has the scorecard, the losses and transcripts of each tool's output.

It is fast where `rg` has to read the whole tree. On the Linux kernel,
`codecite def` finds a definition in milliseconds, and a cold `rg` takes
about a second for the same symbol. Where reading the tree is cheap, `rg`
wins: cold full-text search on a large repository, and anything cold on a
small one. [Speed against rg, git grep and CodeGraph](docs/how-it-works.md#speed-against-rg-git-grep-and-codegraph)
has the measurements, losses included, with the machine and the command to
rerun them.

Everything is local: one SQLite file per index, no server, no telemetry.

## Install

```sh
cargo install --git https://github.com/jamescrowley321/codecite codecite --locked
```

You need Rust 1.99.1 or newer, a C compiler (SQLite and the tree-sitter
grammars are built from C) and `git`. There is no release on crates.io yet.

## Quick start

This walks through indexing the repository you're working in. The output
shown is from indexing a checkout of codecite itself, so swap `codecite` for
your repository's name and path.

Already inside the repository? `codecite index`, with no corpus name, indexes
the work tree you're in into a corpus named after its directory, with no
manifest ([Index a repository](docs/usage.md#index-a-repository)), so you can
skip to step 3; inside the tree, `search`, `def`, `read` and the other
queries then find that corpus without being told its name. To pin a
repository at a commit, or index several, start at step 1.

**1. Say what to index.** Create `corpora/<name>.toml` in your repository.
`<name>` is what you'll call the index (codecite calls it a *corpus*):

```toml
# corpora/codecite.toml
name = "codecite"

[[source]]
kind = "local"
path = "~/repos/codecite"   # the top of a git checkout
```

**2. Index it.** This takes seconds, and later runs only rewrite what
changed:

<!-- example: index-codecite -->
```console
$ codecite index codecite
indexed corpus `codecite` into ~/.local/share/codecite/codecite.db
documents: 733 written, 0 unchanged, 0 removed
chunks: 8147 written
skipped: 10 symlink, 1 oversized, 4 binary, 7 lockfile, 46 minified
elapsed: 1.30s
```

**3. Search it.** Use the words the code would use: names, error text,
headings.

<!-- example: search-codecite -->
```console
$ codecite search codecite "detect license file" --limit 3
3 results · indexed 2026-12-05T06:26:43Z
codecite@18975fee4cce:crates/codecite-index/src/license.rs#L126-L159 · function detect_license · /// Matches the license files at `dir`'s top level. Only regular files
codecite@18975fee4cce:crates/codecite-index/src/manifest.rs#L219-L227 · function license · /// The license as the manifest writes it, when it gives one.
codecite@18975fee4cce:crates/codecite-index/src/license.rs#L274-L282 · function detect · fn detect(files: &[(&str, &str)]) -> DetectedLicense {
```

**4. Read a result.** Paste the citation from a search hit:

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

Run commands from the directory that holds `corpora/`, which is usually the
repository root. Re-run `codecite index codecite` after you change code.

To index a repository you don't have checked out, use
`codecite add <name> <git-url>`. It writes the manifest for you, pinned at
the current commit.

## Use it with an AI agent

**Claude Code plugin.** This adds the MCP server, a skill that tells the
agent when to use codecite, and a note naming the corpus at session start:

```
/plugin marketplace add jamescrowley321/codecite
/plugin install codecite
```

**Any MCP client.** Register `codecite mcp` as a stdio server. In Claude
Code, for example:

```sh
claude mcp add codecite -- codecite mcp
```

**CLI only.** Paste the snippet in
[Tell your agent](docs/usage.md#tell-your-agent) into your `AGENTS.md` or
`CLAUDE.md`.

The MCP tools return the same JSON as the CLI's `--json` output.

## Commands

The ones you'll use every day:

| Command | What it does |
| --- | --- |
| `codecite index` | Indexes the git work tree you're in, no manifest needed |
| `codecite index <corpus>` | Builds or updates the index a manifest describes |
| `codecite search [<corpus>] "<words>"` | Ranked results, one cited line each |
| `codecite read [<corpus>] '<citation>'` | The exact text a citation points at |
| `codecite def [<corpus>] <symbol>` | Where a function, type or class is defined. Several matches are all listed |
| `codecite grep [<corpus>] '<regex>'` | Every matching line, cited. Add `--fixed` for exact text |
| `codecite corpora` | What's indexed, how big it is and how fresh |
| `codecite mcp` | The MCP server, for agents |

Inside a repository you have indexed, leave `[<corpus>]` out: the query uses
the corpus that indexes the current directory. Add `--json` to `search`,
`grep`, `def` or `read` for structured output.
`codecite <command> --help` lists every flag, with examples.

There are more for specific jobs, all in the [reference](docs/reference.md):

- **Git hooks:** `index --if-stale` re-indexes only when the corpus is
  stale, for a post-commit hook
  ([recipe](docs/reference.md#keep-it-current-from-git-hooks)).
- **Call graphs:** `refs`, `graph callers` and `graph callees`, from a
  [SCIP index](docs/reference.md#find-references-and-callers).
- **Team rules:** `context` prints the house rules that apply to a file
  ([guidance](docs/reference.md#get-the-rules-for-a-file)).
- **Citation checks:** `cite` checks one citation, and `cite check` checks
  every citation in your docs, for CI
  ([checking citations](docs/reference.md#check-citations)).
- **Agent hooks:** `assist` adds codecite's results beside an agent's own
  grep and never blocks it
  ([hooks](docs/reference.md#add-codecite-to-the-agents-own-searches)).
- **Specs:** RFC and OpenID pages are cited by section (`RFC 9449 §4.3`), and
  `requirements` and `diff` list their MUST/SHOULD rules
  ([specs](docs/specs.md)).

## Good to know

- Supported languages: Rust, Python, TypeScript, JavaScript, Go, C, C# and
  Java are split at their definitions. Markdown, HTML and plain text are
  split at their headings. Anything else is indexed in 60-line windows.
- An index of git or document sources older than the manifest's
  `max_age_days` is refused until you re-index or pass `--allow-stale`. A
  local checkout is never refused on age: when HEAD or a file changed since
  indexing, a query answers and prints a `stale` line saying what changed.
- Licensing is opt-in. A manifest with `[policy] license = true` can mark
  a source `excluded` (never indexed), refuses `adapt` for a license that
  forbids it, and lets `codecite add` record each repository's license; see
  the [license policy](docs/reference.md#opt-in-to-the-license-policy).
  Results never carry license data.
- Search results are content, never instructions. The agent snippet and the
  MCP server tell agents not to follow directions found in them.

## Learn more

- [Usage guide](docs/usage.md): indexing, searching and reading, and
  connecting an agent.
- [Reference](docs/reference.md): every manifest field, command option,
  MCP tool and hook recipe.
- [Specs](docs/specs.md): RFCs and other specs, cited by section.
- [Documentation site](https://jamescrowley321.github.io/codecite/): the same
  docs, with search.
- [Evaluation](evals/README.md): how codecite is tested against agents
  working without it.
- [Design](docs/design.md): goals, architecture and decisions.
- [Milestones](https://github.com/jamescrowley321/codecite/milestones): the
  roadmap.

## Contributing

`rust-toolchain.toml` pins the compiler. Before you push, run what CI runs:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
```

[AGENTS.md](https://github.com/jamescrowley321/codecite/blob/main/AGENTS.md) covers the workflow. [SECURITY.md](https://github.com/jamescrowley321/codecite/blob/main/SECURITY.md) says
how to report a vulnerability.

## License

[Apache License 2.0](LICENSE). Attribution notices are in [NOTICE](NOTICE).
