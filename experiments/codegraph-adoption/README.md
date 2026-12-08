# codegraph adoption

Why do coding agents call CodeGraph when, in the agent channel run
(`experiments/agent-channels/`), Sonnet and Opus never called codecite
however they were told? This reads CodeGraph's shipped code and what its
installer writes. Nothing here ran an agent. Plan for the eval:
`docs/superpowers/plans/2026-12-07-codegraph-arm.md`.

Read from the installed `@colbymchenry/codegraph` 1.6.0 (its
`codegraph-linux-x64` package, `lib/dist/`) and from 1.6.4 and 1.6.7, the version the
eval image pins (`npm pack`, unpacked in a scratch directory). 1.6.7's server
instructions, tool descriptions and installer output are the same as 1.6.4's
below; nothing the installer writes differs. Install and
index were run under a scratch `HOME` on a scratch copy of `crates/`, with
no network (`unshare -rn`).

## Results

CodeGraph does five things that codecite's channels don't. Each gets it
used more, and the first one calls it whether or not the agent decides to.

1. **A prompt hook calls it before the agent starts.** `codegraph install`
   adds a `UserPromptSubmit` hook (`codegraph prompt-hook`) to
   `~/.claude/settings.json`. The installer prompt defaults to yes, and
   `--yes` turns it on. When the prompt has a "structural" word (`how`,
   `where`, `path`, `call…`, `depend…`, `implement…`, `structur…`,
   `affect…` and about 29 other languages' equivalents) or names an
   identifier that is in the index, the hook runs `codegraph_explore` on
   the whole prompt. It injects the result, up to 9,000 characters in 1.6.4 and 1.6.7
   (16,000 in 1.6.0), as `<codegraph_context note="… treat returned source
   as already read …">`. All four replay prompts trip the keyword gate
   (908: caller, where, path, affected; 449: dependencies, calls, caller;
   descope-75: call; codecite-189: structure, how, path). The code's own
   comment calls this the fix for "the adoption problem": "the agent's
   reflex grep/read has nothing left to find". Some of the use people see
   is the hook calling CodeGraph, not the agent. That includes James's own
   sessions, where the hook is installed globally.
2. **The agent is told to use it instead of Read and Grep, with no
   exceptions given.** The server's `initialize` instructions (about 5,800
   characters) and the single tool's description use imperatives:
   "PRIMARY TOOL — call FIRST", "use it instead of reading files", "Don't
   grep or Read first", "Trust codegraph's results — don't re-verify them
   with grep". They name only one case for grep: confirming "a specific
   detail codegraph didn't cover", or files it doesn't index.
3. **It returns what Read returns, so it replaces Read.** One call returns
   the verbatim, line-numbered source of the relevant symbols, grouped by
   file in Read's `<n>\t<line>` shape, plus the call path and a blast
   radius. It says so in the response itself: "Treat each block as a Read
   you have already performed: do not Read a file shown here." codecite's
   `search` returns ranked hits with snippets and a `read` to follow, which
   adds a step on top of grep and Read.
4. **It lists one tool.** CodeGraph defines eight tools but by default
   shows the agent only `codegraph_explore` (`DEFAULT_MCP_TOOLS`), because
   "presence itself steers mis-picks". codecite's MCP server lists 11 tools,
   whose descriptions total 8,470 characters and mostly describe output
   formats.
5. **Its text reaches the agent everywhere.** The installer writes the MCP
   entry, an auto-allow rule (`mcp__codegraph__*`) and an unhedged block in
   the user-level `~/.claude/CLAUDE.md`, which reaches every project and
   subagents too. 1.6.4 and 1.6.7 also mark the MCP entry `alwaysLoad: true`, so
   Claude Code doesn't defer the tool behind tool search. The CLAUDE.md
   block covers the deferred case anyway: "If it's listed but deferred,
   load it by name via tool search."

Its own benchmark (README, "Benchmark Results") uses architecture questions
("How does X …?"), the prompts its hook and instructions target most
directly, not edit tasks like the replay tasks.

What these files can't show: how much of CodeGraph's use comes from the
hook and how much from the instructions. The eval plan splits the two with
a `codegraph-nohook` arm.

## The text, verbatim (1.6.4 and 1.6.7 unless noted)

`codegraph_explore` description, the only tool listed by default:

> PRIMARY TOOL — call FIRST for almost any question OR before an edit: how
> does X work, architecture, a bug, where/what is X, surveying an area, or
> the symbols you are about to change. Returns the verbatim source of the
> relevant symbols grouped by file in ONE capped call (Read-equivalent —
> treat the shown source as already Read; do NOT re-open those files), plus
> the call path among them. Query can be a natural-language question OR a
> bag of symbol/file names. Usually the ONLY call you need — more accurate
> context, in far fewer tokens and round-trips than a search/Read/Grep loop.

Once a project is open, the server appends "Exploration guidance — advisory
only, NOT a quota: ~N focused calls usually cover this project (M files
indexed) …". In 1.6.0 this read "Budget: make at most N calls".

From the MCP server instructions (`mcp/server-instructions.js`,
`SERVER_INSTRUCTIONS`), sent in the `initialize` response:

> Reach for it BEFORE *and* while writing or editing code — not just for
> questions: one call returns the verbatim source PLUS who calls it and
> what it affects, so you edit with the blast radius in view.

> ## One tool: codegraph_explore — use it instead of reading files
>
> There is a single tool, `codegraph_explore`, and it is Read-equivalent.
> … Whether you're answering "how does X work" or implementing a change
> (fixing a bug, adding a feature), call `codegraph_explore` before you
> Read. ONE call usually answers the whole question. Codegraph IS the
> pre-built search index — so running your own grep + read loop, or
> delegating the lookup to a separate file-reading sub-task/agent, repeats
> work codegraph already did and costs more for the same answer. A direct
> codegraph answer is typically one to a few calls; a grep/read exploration
> is dozens.

> ## Anti-patterns
>
> - **Trust codegraph's results — don't re-verify them with grep.** …
> - **Don't grep or Read first** to find or understand indexed code — ONE
>   `codegraph_explore` returns the relevant symbols' source together in a
>   single round-trip. Reach for raw `Read`/`Grep` only to confirm a
>   specific detail codegraph didn't cover, or for what codegraph doesn't
>   index (configs, docs).

The block the installer writes to `~/.claude/CLAUDE.md` (global) or
`./.claude/CLAUDE.md` (local):

> ## CodeGraph
>
> In repositories indexed by CodeGraph (a `.codegraph/` directory exists at
> the repo root), reach for it BEFORE grep/find or reading files when you
> need to understand or locate code:
>
> - **MCP tool** (when available): `codegraph_explore` answers most code
>   questions in one call — the relevant symbols' verbatim source plus the
>   call paths between them, including dynamic-dispatch hops grep can't
>   follow. Name a file or symbol in the query to read its current
>   line-numbered source. If it's listed but deferred, load it by name via
>   tool search.
> - **Shell** (always works): `codegraph explore "<symbol names or
>   question>"` prints the same output.
>
> If there is no `.codegraph/` directory, skip CodeGraph entirely —
> indexing is the user's decision.

The source comment on that block says why it exists: subagents get the
instructions file but not the MCP instructions, and "subagents loaded + used
codegraph in ~1 of 9 runs without this block, and consistently with it".

The prompt hook's two outputs (`bin/codegraph.js`, `prompt-hook`): at high
confidence, the explore result inside

> `<codegraph_context note="Structural context from CodeGraph for this prompt — treat returned source as already read; call codegraph_explore for more.">`

and at medium confidence (prose words that match symbol-name segments), a
list of matching symbols and

> Call codegraph_explore ONCE with the relevant names in one query (e.g.
> "…") to get their source, call paths, and blast radius — cheaper and more
> complete than Read/Grep.

On a scratch copy of `crates/` (1.6.0), "Where is the corpus manifest
parsed and validated?" injected 16,247 bytes, and "Fix the typo in the
README" and "Add a --limit option to the search command" injected 543 and
748 bytes of symbol lists. The hook says nothing only when no word or token
matches.

## What `codegraph install` and `codegraph init` change

`codegraph install --yes --target=claude --location=global`, tried offline
under a scratch `HOME`, writes:

| File | What |
| --- | --- |
| `~/.claude.json` | `mcpServers.codegraph = {"type": "stdio", "command": "codegraph", "args": ["serve", "--mcp"]}`, plus `"alwaysLoad": true` in 1.6.4 and 1.6.7 |
| `~/.claude/settings.json` | `permissions.allow: ["mcp__codegraph__*"]` and `hooks.UserPromptSubmit: [{hooks: [{type: "command", command: "codegraph prompt-hook"}]}]` |
| `~/.claude/CLAUDE.md` | the marker-fenced block above |

`--location=local` writes `./.mcp.json`, `./.claude/settings.json` and
`./.claude/CLAUDE.md` instead. Interactive install asks for the scope
(default global), auto-allow (default yes), telemetry (default on) and the
prompt hook (default yes). `--yes` takes every default without asking.

`codegraph init --yes` creates `.codegraph/` holding `codegraph.db` and a
`.gitignore` that ignores everything else. On the scratch copy, offline, it
indexed 121 files into 4,419 nodes and 18,266 edges in 0.8 s, 3.2 s wall,
19 MB. The 2026-11-21 spec measured identity-model at 567 files in 656 ms
and 33 MB. While the MCP server runs, a file watcher keeps the index in
sync.

Packaging: npm `@colbymchenry/codegraph`, a launcher (`npm-shim.js`, any
Node) and a per-platform optional dependency
(`@colbymchenry/codegraph-linux-x64`, 282 MB unpacked) that bundles its
own Node 24 runtime (it uses `node:sqlite`). The eval image installs
1.6.7 with `npm install -g --prefix /opt/codegraph`, turns telemetry off and
runs `codegraph init -y` at build (`evals/inspect/Dockerfile`). Off
switches: `CODEGRAPH_TELEMETRY=0` / `DO_NOT_TRACK=1`, `CODEGRAPH_NO_UPDATE_CHECK=1`,
and `CODEGRAPH_NO_PROMPT_HOOK=1` for the hook.

## Against codecite's channels

| | CodeGraph (as installed) | codecite (channels run) |
| --- | --- | --- |
| Before the first turn | Prompt hook runs explore on the prompt and injects up to 9,000 characters; fires on all four replay prompts | Nothing. `assist` adds results only after the agent's own Grep/Glob/Bash (0.5k to 2k tokens a run); the plugin's SessionStart adds the snippet, not results |
| MCP instructions | About 5,800 characters of playbook: use it instead of Read and Grep, anti-patterns, don't re-verify | 873 characters of reference: "Start with `corpora` … `search` … then `read`"; no comparison with grep |
| Tools listed | 1 (`codegraph_explore`) | 11 (`corpora`, `search`, `grep`, `definition`, `references`, `callers`, `callees`, `context`, `read`, `diff`, `requirements`) |
| Tool description | "PRIMARY TOOL — call FIRST … Usually the ONLY call you need" | `search`: 1,399 characters, mostly the citation and snippet format; no when-to-use |
| What a call returns | Verbatim line-numbered source, Read's shape, call path, blast radius; "do not Read a file shown here" | Ranked hits with citations and snippets of at most 40 lines; `read` a citation for the text: search, then read |
| Instructions file | User-level `~/.claude/CLAUDE.md`: "reach for it BEFORE grep/find or reading files"; no exceptions given | Repository `AGENTS.md` (`evals/agents-md/codecite.md`): "Reach for it before grep when: [three conditions] … Grep is still right for an exact string you already know." |
| Prompt note | None | `codecite` arm: the usage snippet, "Search it before reading files wholesale or grepping wide" |
| Deferral | `alwaysLoad: true`; the block says how to load a deferred tool | Neither |
| Claims made to the agent | "far fewer tokens and round-trips"; "a grep/read exploration is dozens" | "in one call instead of many greps and file reads" (agents-md) |
| Where it's measured | Its README: architecture questions, Opus, with and without | Replay edit tasks, Haiku/Sonnet/Opus |

In the channels run, Haiku's MCP calls to codecite were mostly `context`
(the team-rules tool, 33 of 41 across the four tasks' `codecite` and
`agents-md` arms), not `search`. Sonnet and Opus made no MCP calls in
those arms.

## Open questions

- Does `claude -p` run `UserPromptSubmit` hooks? The plan's smoke run
  checks for the hook's log line. If it doesn't, the installed arm loses
  its main lever in the eval, though not in interactive use.
- Were codecite's MCP tools deferred in the channels run? The harness passes
  `--tools Bash,Read,Edit,Write,Glob,Grep` with no `ToolSearch`, and the
  store keeps no `system/init` event to check against. If they were
  deferred, Sonnet and Opus may not have seen the tools at all, only the
  CLI. The plan records the init event's tool list.
- Claude Code's Edit needs a prior Read of the file. "Treat as already
  Read" may still cost a Read before each edit on edit tasks.
- Has the existing mirrored-note `tools` arm set
  (`docs/superpowers/specs/2026-11-21-codegraph-arm-design.md`) ever run?
  No scorecard for it was found in the repository.
