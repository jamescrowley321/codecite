# agent channels

Which way of telling a coding agent about codecite gets it used, and does
using it change pass rate, tokens or time? Track B of
`docs/superpowers/specs/2026-12-06-embedding-index-and-agent-channels-design.md`,
on today's BM25 engine.

Five arms, each told about codecite differently:

| Arm | How the agent learns about codecite |
| --- | --- |
| `baseline` | It doesn't: no binary, no note |
| `codecite` | The prompt's paragraph, the binary on PATH and the MCP server |
| `agents-md` | A section in the task repository's `AGENTS.md`, imported by `CLAUDE.md` (`evals/agents-md/codecite.md`); no prompt note |
| `assist` | A PostToolUse hook that adds codecite's results to the agent's own Grep, Glob and Bash searches; no note anywhere |
| `plugin` | The codecite plugin: its skill and hooks |

Four replay tasks (`replay-identity-model-908-v2`,
`replay-identity-stack-449`, `replay-terraform-provider-descope-75-v2`,
`replay-codecite-189-v2`), Claude Code on Haiku, Sonnet and Opus, 5 epochs
each: 300 runs, no sandbox errors, no retries. The scorecards, with every
interval, are in `results/`.

## Results

### Did the agent call codecite?

A run counts when the agent called codecite itself: an MCP tool or the
binary in Bash. For `assist` that is the agent's own call, not the hook,
and it is 0 by design: that arm has no binary on PATH and no MCP server.
Pooled over the three tasks where use can be measured (15 runs per cell):

| Model | baseline | codecite | agents-md | assist | plugin |
| --- | ---: | ---: | ---: | ---: | ---: |
| Haiku | 0/15 | 12/15 | 11/15 | 0/15 (by design) | 10/15 |
| Sonnet | 0/15 | 0/15 | 0/15 | 0/15 (by design) | 0/15 |
| Opus | 0/15 | 0/15 | 0/15 | 0/15 (by design) | 0/15 |

- **Sonnet and Opus never called codecite**, whichever way they were told.
  This matches the kernel question eval (Sonnet 1 of 18 questions, Opus 0 of 18).
- **Haiku did**, about equally under the prompt note, `AGENTS.md` and the
  plugin (10 to 12 of 15).
- **The assist hook fired in every `assist` run** (60 of 60), so every model
  saw codecite's results there, though none asked for them.
- `replay-codecite-189-v2` is left out of this table. Its task edits
  codecite's own CLI, so agents run the binary they build and edit help text
  that names `codecite`, and the counter counts both: baseline "uses"
  codecite in 3 to 5 of 5 runs. The only clean signal there is the MCP
  tools, which Haiku's `codecite` arm called in 2 of 5 runs and Haiku's
`plugin` arm in 1 (one `context` call). That repository
  also has an `AGENTS.md` of its own, so the `agents-md` arm adds to existing
  guidance there instead of being the only guidance.

### Pass rate, tokens and time

Pooled over all four tasks (20 runs per cell). Tokens and time are medians
across tasks of different sizes, so read them as a rough level, not a
measure of one task.

| Model | Arm | Pass | Median tokens | Median time |
| --- | --- | ---: | ---: | ---: |
| Haiku | baseline | 11/20 | 482k | 137s |
| Haiku | codecite | 14/20 | 647k | 127s |
| Haiku | agents-md | 10/20 | 666k | 129s |
| Haiku | assist | 13/20 | 478k | 126s |
| Haiku | plugin | 14/20 | 667k | 158s |
| Sonnet | baseline | 20/20 | 166k | 80s |
| Sonnet | codecite | 20/20 | 194k | 55s |
| Sonnet | agents-md | 16/20 | 207k | 70s |
| Sonnet | assist | 18/20 | 167k | 81s |
| Sonnet | plugin | 18/20 | 255k | 76s |
| Opus | baseline | 18/20 | 283k | 175s |
| Opus | codecite | 17/20 | 361k | 145s |
| Opus | agents-md | 20/20 | 341k | 156s |
| Opus | assist | 19/20 | 293k | 158s |
| Opus | plugin | 16/20 | 439k | 153s |

Per task, codecite use · pass, out of 5 (use on `replay-codecite-189-v2`
is inflated, as above):

| Task | Model | baseline | codecite | agents-md | assist | plugin |
| --- | --- | --- | --- | --- | --- | --- |
| `replay-identity-model-908-v2` | Haiku | 0 · 5 | 2 · 5 | 3 · 5 | 0 · 5 | 4 · 5 |
| | Sonnet | 0 · 5 | 0 · 5 | 0 · 5 | 0 · 5 | 0 · 5 |
| | Opus | 0 · 5 | 0 · 5 | 0 · 5 | 0 · 5 | 0 · 5 |
| `replay-identity-stack-449` | Haiku | 0 · 0 | 5 · 0 | 5 · 0 | 0 · 1 | 2 · 0 |
| | Sonnet | 0 · 5 | 0 · 5 | 0 · 3 | 0 · 4 | 0 · 3 |
| | Opus | 0 · 4 | 0 · 2 | 0 · 5 | 0 · 4 | 0 · 1 |
| `replay-terraform-provider-descope-75-v2` | Haiku | 0 · 4 | 5 · 5 | 3 · 1 | 0 · 4 | 4 · 5 |
| | Sonnet | 0 · 5 | 0 · 5 | 0 · 4 | 0 · 4 | 0 · 5 |
| | Opus | 0 · 5 | 0 · 5 | 0 · 5 | 0 · 5 | 0 · 5 |
| `replay-codecite-189-v2` | Haiku | 3 · 2 | 4 · 4 | 0 · 4 | 5 · 3 | 3 · 4 |
| | Sonnet | 5 · 5 | 5 · 5 | 5 · 4 | 5 · 5 | 5 · 5 |
| | Opus | 4 · 4 | 4 · 5 | 4 · 5 | 5 · 5 | 3 · 5 |

- **No arm moves pass rate in a way 5 epochs can show.** All 12 `assist`
  pairs and the 5 measured `codecite` pairs are "no loss"; `codecite`
  against baseline wasn't measured in 7 of 12 cells because the agent never
  called it. 4 of the 120 pairwise comparisons have a starred pass-rate
  interval, and those gaps don't follow codecite use. Haiku's `agents-md`
  passed 1 of 5 on the Terraform task against 5 of 5 for `codecite` and
  `plugin`; its four failures split two with codecite, two without, and the
  other two arms used it in nearly every run and passed. On
  `replay-identity-stack-449`, Opus passed 5 of 5 under `agents-md`, 2 of 5
  under `codecite` and 1 of 5 under `plugin`, and called codecite in none of
  those runs. Arms that never touched codecite swing from 20% to 100% on the
  same task: that is the noise at this depth.
- **`agents-md` may cost pass rate of its own.** Its treatment is the
  instruction file it adds, not codecite use, and it has the lowest pooled
  pass rate for Haiku (10/20) and Sonnet (16/20 against baseline's 20/20,
  with no codecite calls), though the highest for Opus (20/20). The extra
  instruction file can't be ruled out as a cause at this depth (Sonnet's
  16/20 against 20/20 is p≈0.1).
- **The plugin costs tokens whether or not it is used.** It has the highest
  median tokens for every model (Haiku +38%, level with `agents-md`; Sonnet
  +54%; Opus +55% over baseline, pooled), though Sonnet and Opus never
  called codecite under it. Its skill and hooks add context to every run.
- **Assist costs about nothing.** Its median tokens are within a few
  percent of baseline for all three models, though it adds codecite's
  results to every run.
- **Time does not separate the arms.** Every time interval against baseline
  includes zero but one: Opus's `codecite` arm on `replay-codecite-189-v2`
  was faster than a baseline whose runs ran long, one to a timeout.

### What the assist hook added

Medians per run (tokens are bytes / 4, an estimate):

| Task | Model | Searches | Blocks | Tokens added |
| --- | --- | ---: | ---: | ---: |
| `replay-identity-model-908-v2` | Haiku | 4 | 3 | 511 |
| | Sonnet | 2 | 2 | 474 |
| | Opus | 4 | 4 | 758 |
| `replay-identity-stack-449` | Haiku | 6 | 5 | 1,028 |
| | Sonnet | 4 | 3 | 670 |
| | Opus | 5 | 4 | 782 |
| `replay-terraform-provider-descope-75-v2` | Haiku | 6 | 5 | 1,378 |
| | Sonnet | 5 | 5 | 1,011 |
| | Opus | 6 | 6 | 1,442 |
| `replay-codecite-189-v2` | Haiku | 11 | 10 | 2,159 |
| | Sonnet | 9 | 7 | 1,361 |
| | Opus | 13 | 12 | 2,321 |

Half a thousand to two thousand tokens a run, small against runs of
100k to 2M tokens.

## What it means

- **Telling the agent is not enough for Sonnet and Opus.** No note, file or
  skill got either to call codecite on these tasks. Only Haiku follows the
  instruction, and for Haiku the prompt note, `AGENTS.md` and the plugin
  work about as well as each other.
- **Assist is the only channel that reaches every model.** It puts
  codecite's results in front of the agent on every run, with no change in
  tokens or pass rate this run can see.
- **Rerun `assist` with embeddings**, because it is the only channel that
  reaches Sonnet and Opus. Its premises, stated plainly:
  - It "gets codecite used most" (the spec's rule) only because the hook
    firing counts as use, which is 60 of 60 by construction. Nothing here
    measured whether agents acted on what the hook added.
  - The hook's queries are the agent's own grep and glob patterns
    (identifiers, regexes), where embeddings may help least.
  - So the rerun tests whether a better ranking changes what the hook adds,
    and whether that changes pass rate, tokens or time. A null result is
    possible.
- If a second arm is wanted, `codecite` (the prompt note) is the one for
  Haiku. `agents-md` matches it on use, but its own instruction file can't be
  ruled out as costing pass rate (above); the plugin adds tokens without
  adding use.
- **No extra 5-epoch rerun.** The plan reruns an arm whose use differs from
  `codecite`'s or whose pass rate moves at 5 epochs. This quick tier already
  ran 5 epochs, and the pass-rate gaps above don't follow codecite use, so a
  rerun at the same depth would mostly resample the noise. Settling the
  `agents-md` question needs more epochs than this run had.

Limits:

- 5 epochs × 4 tasks per model: 20 runs a cell, 5 per task. The intervals in
  `results/` are wide; a few runs flip a pass rate by 20 points.
- `agents-md` and `plugin` are reported, not gated, in the scorecards: their
  rows carry intervals but no verdict.
- The scorecard's "used tool" column counts a hook block as use for
  `assist`, and the binary built from the task on
  `replay-codecite-189-v2`. The tables here count the agent's own calls
  and leave that task out of use.
- `replay-codecite-189-v2`'s repository has an `AGENTS.md` already.
- Claude Code only; the replay tasks are small repositories where grep
  already does well.

## Re-run

From the repository root, with Docker and the Claude token set up as in
`evals/agent-eval.md` (Running the A/B eval locally):

```sh
experiments/agent-channels/launch.sh            # all four tasks, detached
TASKS=replay-identity-stack-449 experiments/agent-channels/launch.sh
RETRY=1 TASKS=<task> experiments/agent-channels/launch.sh   # finish unfinished samples
```

`launch.sh` starts `run.sh` as a user systemd unit and logs to
`run-<timestamp>.log` here (gitignored). `run.sh` runs
`ARMS=channels MAX_SANDBOXES=7 evals/inspect/panel.sh quick` per task, one
task after another, and copies each scorecard to `results/<task>.md`. Logs go
to `evals/inspect/logs/quick-channels/<task>/`; move a task's directory
aside before a fresh run, since `run.sh` refuses to mix runs. Wait with
`systemctl --user is-active agent-channels-<timestamp>`; a full run takes
about two hours.
