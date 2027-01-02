# Serena

[Serena](https://github.com/oraios/serena) gives an agent exact definitions,
references and implementations from language servers, over MCP. It works well
beside codecite:

- **Serena** reads your files as they are now, edits you haven't committed or
  indexed included.
- **codecite** searches by topic across code, docs and specs, and cites what
  it finds.

They are separate programs. codecite doesn't install, start or need Serena,
and nothing in a codecite result comes from it. Serena is licensed
GPL-3.0-or-later. This page was checked against Serena 2.1.0.

## Install Serena

Serena needs [uv](https://docs.astral.sh/uv/getting-started/installation/):

```sh
uv tool install -p 3.13 serena-agent
serena init
```

Some languages need more; see Serena's
[language support](https://oraios.github.io/serena/01-about/020_programming-languages.html).

Before you open a repository with it:

- A language server can run a repository's own build code, so open only
  repositories you trust.
- Serena may download or install a language server when a project first needs
  one.
- It keeps its settings for a project in a `.serena/` folder in the
  repository.

## Connect it to Claude Code

```sh
serena setup claude-code
```

This registers Serena for every project, by running:

```sh
claude mcp add --scope user serena -- serena start-mcp-server --context=claude-code --project-from-cwd
```

To register it for the current project only, run this in the repository
instead:

```sh
claude mcp add serena -- serena start-mcp-server --context=claude-code --project "$(pwd)"
```

Check it with `/mcp` in Claude Code. Serena covers
[other clients](https://oraios.github.io/serena/02-usage/030_clients.html)
too. Connect codecite as [Agents](agents.md#connect-an-agent) describes.

### One tool, or one per lookup

Serena 2.1 gives the agent its lookups in one of two forms:

| Interface | What the agent sees |
| --- | --- |
| `REPL`, the default | One tool for every lookup, `serena_repl`, which runs Python such as `s.lsp.find_symbol("Client")` |
| `tools` | A tool per lookup, such as `find_symbol` |

Both give the same answers. For a tool per lookup, add
`--agent-interface=tools` to the end of either `claude mcp add` command.

## Which tool to use when

In the REPL, the Serena names below are methods of `s.lsp`.

| You want | Use |
| --- | --- |
| Code that does something, when you don't know its name | codecite `search` |
| Docs, specs, or the rules for a file | codecite `search`, `requirements` or `context` |
| A citation someone else can open | codecite; Serena gives a file and lines, with no commit |
| Code in an indexed repository you don't have open | codecite |
| Where a symbol is defined, in code you are editing | Serena `find_symbol` |
| The definition behind one use of a name | Serena `find_declaration` |
| Every use of a symbol before you change it | Serena `find_referencing_symbols` |
| What implements an interface or trait | Serena `find_implementations` |
| Lines with an exact string | `rg` or your agent's own grep |

The two pair up: find the place with codecite `search`, then ask Serena who
uses it. To cite a line Serena found, look it up with codecite `grep` or
`read` once it is indexed.

The [Claude Code plugin](agents.md#install-the-claude-code-plugin)'s skill
gives an agent the same advice when it sees Serena's tools.

## Limits

- **Lines count from 0** in Serena's answers, and from 1 in a codecite
  citation.
- **References cover what the language server reads.** A project's own
  settings can leave files out: if Pyright's `include` names only `src`, uses
  in `tests` are missing.
- **Some languages have no implementations lookup.** Python's default server,
  Pyright, has none, and Serena returns an error.
- **The first lookup can be slow** while a language server loads, and large
  projects can take gigabytes of memory.
- **Serena also edits code.** In Claude Code its instructions tell the agent
  to prefer Serena's tools for reading and editing code files too.
