# codegraph adoption

Why do coding agents call CodeGraph when, in the agent channel run
(`experiments/agent-channels/`), Sonnet and Opus never called codecite
however they were told? The eval below runs CodeGraph as its installer sets
it up, with and without its prompt hook, against codecite told the way
CodeGraph tells. The research it rests on follows it. Plan:
`docs/superpowers/plans/2026-12-07-codegraph-arm.md`.

| Arm | What the agent gets |
| --- | --- |
| `baseline` | Neither tool |
| `codecite` | The prompt's paragraph, the binary on PATH and the MCP server, as in the channels run |
| `codegraph` | `codegraph install --yes` as shipped: MCP entry with `alwaysLoad`, auto-allow, the `UserPromptSubmit` hook and its `~/.claude/CLAUDE.md` block; no prompt note |
| `codegraph-nohook` | The same with `CODEGRAPH_NO_PROMPT_HOOK=1`: the hook runs and injects nothing |
| `codecite-directive` | codecite with a CodeGraph-style block in `~/.claude/CLAUDE.md` (`evals/agents-md/codecite-directive.md`), only `search` and `read` listed, `alwaysLoad`; no note, no hook |

The same four replay tasks, Claude Code on Haiku, Sonnet and Opus, 5
epochs: 300 runs, every one scored, no sandbox errors, 6 agent timeouts,
at most 5 sandboxes. CodeGraph 1.6.7. A first attempt at 7 sandboxes
failed its samples when Docker ran out of network address pools; this is
the rerun at 5. Scorecards, with every interval, are in
`results/`.

## Eval results

### Did the agent call the tool itself?

A run counts when the agent called the arm's tool: an MCP call or the
binary in Bash. CodeGraph's hook calls CodeGraph itself, outside the
transcript, and is never counted here. Pooled over the three tasks where
use is clean (15 runs per cell); every counted run used MCP, none the CLI
alone:

| Model | baseline | codecite | codegraph | codegraph-nohook | codecite-directive |
| --- | ---: | ---: | ---: | ---: | ---: |
| Haiku | 0/15 | 15/15 | 8/15 | 15/15 | 15/15 |
| Sonnet | 0/15 | 0/15 | 0/15 | 9/15 | 5/15 |
| Opus | 0/15 | 0/15 | 0/15 | 3/15 | 0/15 |

`replay-codecite-189-v2` is left out, as in the channels run: its task
edits codecite's own CLI, so agents run the `codecite` binary they build,
and the counter counts that (baseline "uses" codecite in 14 of 15 runs).
Its clean signal, MCP calls, is in the per-task table below.

- **With the hook on, the agent called CodeGraph less.** With the hook,
  Sonnet and Opus never called CodeGraph (0/15 each), and Haiku did in 8
  of 15. With the hook off, Sonnet called it in 9 of 15, Opus in 3 and
  Haiku in 15. Likely the agent, already holding the hook's ~9 KB of
  source, doesn't ask again; the run shows the drop, not its cause.
- **CodeGraph's no-hook setup moved Sonnet; Opus barely.** That setup is a
  bundle: its instructions, one listed tool, Read-shaped results and
  `alwaysLoad`, and the run can't say which part did it.
  `codegraph-nohook` is the only arm where Sonnet called a tool on two
  tasks (908: 4/5, 449: 5/5), and the only one where Opus called one at
  all (3 runs).
- **`codecite-directive` got Sonnet's first codecite calls, on one task.**
  It matched `codegraph-nohook` on `replay-identity-stack-449` (5/5 each),
  not on `replay-identity-model-908-v2` (0/5 against 4/5), and neither was
  called on the Terraform task, at 5 runs per cell. Sonnet also made MCP
  calls in 2 of 5 runs on `replay-codecite-189-v2`. Opus: none. The plain
  `codecite` arm stays at 0 for both, as in the channels run.
- **Haiku uses whatever it is given**, and calls codecite more under the
  directive: a median of 4 calls per run, against 1 under `codecite`.

Per task, use · pass, out of 5 (on `replay-codecite-189-v2` the codecite
arms' use is inflated; MCP-only use there is Haiku 0, 0, 1, 5, 4 and
Sonnet 0, 0, 0, 0, 2 across the five arms, Opus 0 throughout):

| Task | Model | baseline | codecite | codegraph | codegraph-nohook | codecite-directive |
| --- | --- | --- | --- | --- | --- | --- |
| `replay-identity-model-908-v2` | Haiku | 0 · 5 | 5 · 5 | 0 · 5 | 5 · 5 | 5 · 5 |
| | Sonnet | 0 · 5 | 0 · 5 | 0 · 5 | 4 · 5 | 0 · 5 |
| | Opus | 0 · 5 | 0 · 5 | 0 · 5 | 2 · 5 | 0 · 5 |
| `replay-identity-stack-449` | Haiku | 0 · 1 | 5 · 1 | 5 · 2 | 5 · 0 | 5 · 0 |
| | Sonnet | 0 · 4 | 0 · 5 | 0 · 4 | 5 · 4 | 5 · 4 |
| | Opus | 0 · 3 | 0 · 5 | 0 · 5 | 1 · 2 | 0 · 3 |
| `replay-terraform-provider-descope-75-v2` | Haiku | 0 · 1 | 5 · 1 | 3 · 5 | 5 · 5 | 5 · 2 |
| | Sonnet | 0 · 4 | 0 · 4 | 0 · 5 | 0 · 4 | 0 · 4 |
| | Opus | 0 · 5 | 0 · 5 | 0 · 5 | 0 · 5 | 0 · 5 |
| `replay-codecite-189-v2` | Haiku | 4 · 3 | 1 · 3 | 1 · 4 | 5 · 2 | 5 · 5 |
| | Sonnet | 5 · 5 | 5 · 3 | 0 · 3 | 0 · 3 | 5 · 5 |
| | Opus | 5 · 4 | 5 · 5 | 0 · 5 | 0 · 5 | 5 · 3 |

### What the hook injected

| Arm | Runs with an injection | Tier | Bytes per run | Tokens added (bytes / 4) |
| --- | ---: | --- | ---: | ---: |
| `codegraph` | 60/60 | high in 60 | 9,245–9,315 (median 9,258) | ~2,300 |
| `codegraph-nohook` | 0/60 (the hook ran in 60, empty) | none in 60 | 0 | 0 |

Every prompt tripped the hook's top tier, and every run's injection
totals about 9.25 KB, the size of its 9,000-character cap. The hook ran
once per run, twice in 10 of 60 `codegraph` runs (Opus 6, Haiku 2, Sonnet
2) and 5 of 60 `codegraph-nohook` runs (Opus 3, Sonnet 2); the shim
records only the per-run sum, so a second firing added little or nothing.
Why it fires twice under `claude -p` is unexplained.

### Pass rate, tokens and time

Pooled over all four tasks (20 runs per cell). Tokens and time are medians
across tasks of different sizes: a rough level.

| Model | Arm | Pass | Median tokens | Median time |
| --- | --- | ---: | ---: | ---: |
| Haiku | baseline | 10/20 | 431k | 217s |
| Haiku | codecite | 10/20 | 563k | 175s |
| Haiku | codegraph | 16/20 | 504k | 176s |
| Haiku | codegraph-nohook | 12/20 | 575k | 184s |
| Haiku | codecite-directive | 12/20 | 727k | 157s |
| Sonnet | baseline | 18/20 | 127k | 92s |
| Sonnet | codecite | 17/20 | 192k | 72s |
| Sonnet | codegraph | 17/20 | 195k | 119s |
| Sonnet | codegraph-nohook | 16/20 | 154k | 80s |
| Sonnet | codecite-directive | 18/20 | 152k | 69s |
| Opus | baseline | 17/20 | 273k | 230s |
| Opus | codecite | 20/20 | 313k | 240s |
| Opus | codegraph | 20/20 | 302k | 201s |
| Opus | codegraph-nohook | 17/20 | 264k | 172s |
| Opus | codecite-directive | 16/20 | 246k | 251s |

- **No arm moves pass rate in a way 5 epochs can show.** 9 of the 120
  pairwise pass intervals are starred, and none follows tool use. Six are
  Haiku on the Terraform task, where baseline and `codecite` passed 1 of 5
  and both CodeGraph arms 5 of 5; but `codecite` was used in all five of
  its runs and still failed four, `codegraph` passed in the two runs that
  never called it, and the channels run's Haiku baseline passed 4 of 5 on
  the same task. The other three: Opus's `codegraph-nohook` 2/5 on
  `replay-identity-stack-449` against 5/5 for `codecite` and `codegraph`,
  with no use in either; Haiku's `codecite-directive` 5/5 against
  `codegraph-nohook` 2/5 on `replay-codecite-189-v2`. Haiku's 16/20 under
  `codegraph` comes mostly from that Terraform cell.
- **Time doesn't separate the arms either.** 7 of the 120 time intervals
  exclude zero, with no pattern by arm or by use; two are starred (Sonnet's
  two CodeGraph arms slower than `codecite` on `replay-identity-stack-449`).
  Tokens are reported, not judged; the hook's ~2,300 tokens are in
  `codegraph`'s totals.

### Did it displace Read and grep?

Median calls per run, pooled over the four tasks:

| Model | Arm | Read | Grep | Glob | Bash |
| --- | --- | ---: | ---: | ---: | ---: |
| Haiku | baseline | 1.5 | 0 | 0 | 11 |
| Haiku | codecite | 3 | 0 | 0 | 8 |
| Haiku | codegraph | 2 | 1 | 0 | 8 |
| Haiku | codegraph-nohook | 3 | 1 | 0 | 8 |
| Haiku | codecite-directive | 3 | 0 | 0 | 8 |
| Sonnet | baseline | 1 | 0.5 | 0 | 8 |
| Sonnet | codecite | 2 | 0.5 | 0 | 7 |
| Sonnet | codegraph | 0 | 0 | 0 | 8 |
| Sonnet | codegraph-nohook | 0 | 0 | 0 | 8 |
| Sonnet | codecite-directive | 0 | 0.5 | 0 | 7 |
| Opus | baseline | 0 | 0 | 0 | 10.5 |
| Opus | codecite | 0 | 0 | 0 | 10 |
| Opus | codegraph | 0 | 0 | 0 | 9.5 |
| Opus | codegraph-nohook | 0 | 0 | 0 | 10 |
| Opus | codecite-directive | 0 | 0 | 0 | 10 |

Nothing much to displace: on these edit tasks the models search and read
through Bash (and build and test there), and their median Read and Grep
calls are 0 to 3 in every arm. "Do not Read a file shown here" has no
visible effect at this scale.

### Was anything deferred?

No. Every run's `system/init` event lists its tools directly, and
`ToolSearch` is listed in none of the 300:

- `codecite`: all 11 codecite tools in 60 of 60 runs, beside Claude Code's
  six built-ins (Bash, Edit, Glob, Grep, Read, Write). So the channels
  run's codecite tools weren't hidden behind tool search either: Sonnet and
  Opus saw them and didn't call them.
- `codegraph` and `codegraph-nohook`: `mcp__codegraph__codegraph_explore`
  alone, from the installer's user-level server, in 60 of 60 each.
- `codecite-directive`: exactly `mcp__codecite__search` and
  `mcp__codecite__read` in 60 of 60; `--disallowedTools` removes the other
  nine from the listing, not only from use.
- `baseline`: no MCP server.

The image build reused cached layers, so this run's log has no CodeGraph
index build time.

### What it means

- **The hook moves exposure, not the agent.** It puts CodeGraph's output
  in front of every model in every run, and the agent's own calls were
  lower with it (Sonnet 9 → 0, Haiku 15 → 8), probably because it already
  has the source. It is assist's lesson again: context added for the
  agent reaches every model, and nothing changes in pass rate at this
  depth.
- **CodeGraph's no-hook setup moved Sonnet, partly**: 9 of 15 runs. That
  setup bundles instructions, one tool, Read-shaped results and
  `alwaysLoad`, and this run can't single out the instructions. Opus
  barely moved under any arm (3 of 15 at most).
- **`codecite-directive` closed the gap with `codegraph-nohook` on one task
  of two.** For Sonnet it matched on `replay-identity-stack-449` (5/5) and
  not on `replay-identity-model-908-v2` (0/5 against 4/5); for Opus it
  didn't (0 against 3 of 15). At 5 runs per cell that is a lead, not a
  measure. It couldn't change codecite's own MCP instructions or the
  shape of `search`'s results, where the two arms still differ.

For #416: the evidence leans toward the instruction side (changes 2 and 3:
the two-tool surface, imperative server instructions and Read-shaped
results) as one bundle, since the directive was the first thing to get
Sonnet calling codecite. Build it and rerun before trusting it, at more
epochs if the per-task split stays. The prompt hook looks like exposure
rather than adoption, and assist already gives that. Opus didn't move and
pass rate showed nothing at 5 epochs, so whether the issue's "Sonnet and
Opus above #414" criterion should drop Opus is James's call.

## What CodeGraph does (research)

This part reads CodeGraph's shipped code and what its installer writes; it
ran no agent.

Read from the installed `@colbymchenry/codegraph` 1.6.0 (its
`codegraph-linux-x64` package, `lib/dist/`) and from 1.6.4 and 1.6.7, the version the
eval image pins (`npm pack`, unpacked in a scratch directory). 1.6.7's server
instructions, tool descriptions and installer output are the same as 1.6.4's
below; nothing the installer writes differs. Install and
index were run under a scratch `HOME` on a scratch copy of `crates/`, with
no network (`unshare -rn`).

### Findings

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
   is the hook calling CodeGraph, not the agent, including interactive
   sessions where the hook is installed globally.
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

- Does `claude -p` run `UserPromptSubmit` hooks? Answered: yes, in every
  run of both CodeGraph arms (above).
- Were codecite's MCP tools deferred in the channels run? Answered: no;
  all 11 were listed and `ToolSearch` was never present (above).
- Claude Code's Edit needs a prior Read of the file. "Treat as already
  Read" may still cost a Read before each edit on edit tasks.
- Has the existing mirrored-note `tools` arm set
  (`docs/superpowers/specs/2026-11-21-codegraph-arm-design.md`) ever run?
  No scorecard for it was found in the repository.
