# Serena beside codecite, and `codecite serena`

## Why

codecite's lookups should be complete and usable today. Its index has no
exact references without a SCIP file, and it can't see edits that haven't been
indexed. Serena (github.com/oraios/serena) has both, through language servers
for over 40 languages. This replaces codecite's own language-server client,
which was never wired into a command.

## Goals

- An agent with both tools knows which to use for what.
- `codecite serena` answers definition, reference and implementation lookups
  from the working tree, with file, lines and a citation where one is true.
- The server starts once and is reused by every later call, in every
  repository.

## Non-goals

- No Serena results in `search`, `def`, `refs` or the MCP server.
- No editing through Serena. No bundled, copied or linked Serena code: it is
  GPL-3.0-or-later, so codecite only runs it as a separate program.
- No installing Serena.

## Approaches considered

1. **Side by side.** Almost no code and can't break on a Serena update, but
   answers carry no codecite citation.
2. **A `codecite serena` command.** One command line and cited answers, but it
   depends on Serena's output and needs a running server.
3. **Serena inside codecite's MCP server.** Most complete for agents, and the
   most code.

James chose 1 and 2, with the server for 2 started only once.

For 2, the server is Serena's **project server** (`serena
start-project-server`, in 2.1.0), not its MCP server. One process serves many
repositories over local HTTP, refuses any tool that isn't read-only, and
requires a secret on every request. The MCP server over HTTP has one active
project at a time, so two repositories would need two servers.

## Part 1: side by side

- `docs/reference/serena.md`: install Serena, connect it to Claude Code with
  Serena's own command, and a table of which tool to use when.
- The codecite skill gains a few lines: if Serena's tools are present, use them
  for exact definitions, references and implementations in code being edited;
  use codecite to search by topic, for docs and rules, and to cite. Without
  Serena the skill reads as it does now. It stays within its 70-line limit.

## Part 2: `codecite serena`

```console
$ codecite serena references resolve_context
2 references to function resolve_context (src/context.rs:41-88) · from Serena 2.1.0
repo@4f2c…:src/main.rs#L212 · in function run
src/hook.rs:97 · in function post_tool_use · uncommitted
```

(An illustration, not real output.)

| Command | Does |
| --- | --- |
| `def <symbol>` | Where it is defined |
| `references <symbol>` | Every use |
| `implementations <symbol>` | What implements it |
| `add` | Lets Serena open this repository, after saying what that allows |
| `status` | Whether Serena is installed, its version, whether the server runs, and whether this repository is registered |
| `stop` | Stops a server codecite started |

All take `--path` and `--json`, as `codecite codegraph` does.

**Symbols.** A name is looked up first. If several symbols match, the command
fails and lists them; `--file` or a longer name (`Client/validate`) picks one.

**Citations.** A file that is unchanged from HEAD gets codecite's normal
`repo@<sha>:path#L…` form. A changed or untracked file gets `path:lines` and
`uncommitted`, because a commit citation would point at the wrong text. Serena
counts lines from 0; codecite prints from 1.

**Starting once.**
- A lookup first asks codecite's server on `127.0.0.1` whether it is alive, and
  uses it if so.
- If nothing answers, codecite starts one in the background, records its
  process ID, waits until it answers, and says so on stderr. It stays running
  after the command ends.
- A lock file makes two first calls share one start.
- It runs until `codecite serena stop` or a restart. `status` shows its memory
  use, because language servers can be large.
- `stop` checks that the recorded process is still that server before ending
  it, and never stops any other Serena.

**Its own Serena settings.** codecite's server uses a separate `SERENA_HOME`
under codecite's data directory. Serena 2.1 starts in REPL mode, where the
project server answers "not active" to every lookup; codecite needs the
`tools` interface. Setting that in the user's own config would change how
Serena works in their agent. So codecite uses only the server it started, on
its own port.

**Trust.** Language servers can run a repository's own build code, and Serena
can install one (it ran `rustup component add rust-analyzer` in the trial). So
a repository is opened only after the user runs `codecite serena add` in it. A
lookup anywhere else is refused, naming that command. `add` also writes
Serena's `.serena/` folder into the repository, and restarts the server if it
is running, because Serena reads its list of repositories only at start.

**Secret.** Serena's secret is read from that separate config. It is sent only
to the local server and never printed or logged.

**Versions.** codecite accepts the Serena versions it has been tested with,
starting at 2.1, and refuses others by name, as `codegraph` does for schema
versions. An answer it can't parse is an error, never an empty result.

Serena reports some failures as plain text with HTTP 200 and others as a bare
500, so codecite checks what it can itself before asking.

**Limits to state.** References cover the files the language server is set up
to read: a project's own Pyright `include` can leave its tests out. Some
servers lack a lookup (Pyright has no implementations); the command says so.

**Errors.** Not installed, not registered, failed to start and timed out each
say what to run next. A first lookup in a repository can be slow while its
language server loads, so it gets a longer limit than later ones.

## Testing

- A small fake HTTP server replays answers recorded from a real Serena 2.1.0,
  covering each command, ambiguity, a wrong version, a bad secret and garbage.
- Two first calls at once start one server.
- CI needs no Serena. One test against a real install is run by hand.

## Left to the builder

File names, timeouts (measured on a real install first), and how the config
file's one field is read.

## Order

1. Try Serena 2.1.0 on real repositories (see What the trial showed).
2. Part 1 as one PR.
3. Part 2 as one PR.

## What the trial showed

Serena 2.1.0's project server, on `click` (Python) and codecite (Rust):

- Every result carried a file and 0-based lines. Uncommitted edits were seen.
- codecite's `is_minified`: all 16 uses. `click`'s `resolve_color_default`: all
  8. `strip_ansi`: 8, and its test uses too once `click`'s Pyright `include`
  was removed.
- Server start 0.6 s. Python lookups 0.1 to 2.5 s. The first Rust lookups took
  about 20 s together.
- Memory: about 350 MB with Python; about 3 GB while Rust was still building,
  compilers included.
