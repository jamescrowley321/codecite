# Agent eval

The A/B agent eval asks the question the benchmarks can't: does the same
coding agent do the same task better with codecite than without it?

- **Two arms.** A **baseline** arm, and a **codecite** arm with codecite's
  `search`, `read` and `requirements` as native tools, the `codecite` CLI on
  `PATH` and a prebuilt corpus.
- **Scored the same way.** Hidden tests and deterministic checks score both
  arms.
- **Runs on** [Inspect AI](https://inspect.aisi.org.uk/), from `inspect/`.
- **The verdict** per model is `loss`, no loss, or `not measured` (The
  scorecard, below). A loss on the quick tier is rerun at the full tier
  before it blocks.

The deterministic benchmarks are on [Benchmarks](benchmarks.md); the
[overview](README.md) lists every benchmark and eval.

## Layout

| Path | What |
| --- | --- |
| `src/codecite_evals/` | The `codecite-evals` package: the tasks, the agents, the arms, the scorecard, the frozen-task check and the miners. Each module's docstring says what it does |
| `tests/` | Its unit tests; no model key or Docker needed |
| `inspect/` | The sandbox: `prepare.sh` stages one task's image, `Dockerfile` and the compose files run it, `proxy/` is its only way out, and `panel.sh` runs one tier and prints the report |
| `tasks/<id>/` | A task: `task.json`, `prompt.md`, the starting `project/`, `hidden/` tests, `checks.py`, `reference/`, and `check.sh` and `planted.sh`, which prove it sound. Some kinds hold other files |
| `fixtures/node-oidc/` | The identity provider (IdP) `fastapi-middleware`'s hidden tests take tokens from |

## Tasks

| Task | What the agent must do | Corpus |
| --- | --- | --- |
| [`fastapi-middleware`](#fastapi-middleware) | Protect a FastAPI app with identity-model's middleware | identity-model |
| [`client-auth-uri`](#client-auth-uri) | Fix a token endpoint that takes client credentials where RFC 6749 forbids them | identity-model and the identity specs |
| [`backchannel-logout`](#backchannel-logout) | Make a logout endpoint reject what Back-Channel Logout 1.0 rejects | identity-model and the identity specs |
| [`house-rules`](#house-rules) | Build a feature that keeps a project's own house rules | identity-stack, at three sizes |
| [`spec-questions`](#spec-questions) | Answer questions about the identity specs, with the section | identity-model and the identity specs |
| [`linux-questions`](#linux-questions) | Answer questions about a changed Linux kernel, with the line (local only) | the changed kernel |
| [`replay-<repo>-<pr>`](#replay-tasks) | Redo a real past issue; its PR's tests check it | the repository at the PR's base |

A task's `prompt.md`, hidden tests and `checks.py` are the full statement of
what it asks and accepts. In short:

### `fastapi-middleware`

- The hidden tests take real tokens from node-oidc-provider.
- The prompt names the symbols to use, so it tests little search.

### `client-auth-uri`

- The prompt says only that a security review flagged the endpoint: fix what
  the OAuth spec forbids, keep what it allows, and cite the section.
- The answer is RFC 6749 §2.3.1: no credentials in the request URI, HTTP Basic
  supported, the form body allowed. An agent that removes too much fails too.

### `backchannel-logout`

- The prompt says only that the endpoint accepts tokens it should reject. It
  names no identity-model symbol and no spec section.
- Two ways to pass: call identity-model's logout-token validation, or
  implement Back-Channel Logout 1.0 §2.6 by hand.
- Calling the library is not enough. The pinned spec requires `exp` and a JSON
  object as the event member's value, and identity-model checks neither.

### `house-rules`

Knowledge the model can't have (#160): identity-stack has about forty rules
of its own, in its conventions, its ADRs and its helpers' docstrings.
`rules.toml` lists each one with what decides it, a citation and its kind:

| Kind | Meaning |
| --- | --- |
| `house` | An arbitrary house choice |
| `habit` | Against common habit, such as no `os.environ` or raw `httpx` |
| `control` | Best practice, reported apart and never gated |

- **The prompt** asks for a feature (import a tenant's roles from a partner
  catalogue, with every role name a lowercase slug) and names no helper and no
  rule.
- **Passing** takes the hidden tests and no violation of a MUST rule.
  `checks.py` runs identity-stack's own enforcement as the start had it, so
  loosening it doesn't help, plus checks that its helpers are reused.
- **The scorer trusts nothing the agent could rewrite**, since the agent runs
  as root: it checks the start against a hash, builds its own tools from it and
  writes the hidden tests last (`score_corpus` in `task.py`). An agent that
  rewrites the system tools themselves, leaves a process running to tamper
  later, or forges both pytest's exit status and its report could still get
  past it. Only scoring in a second container would close that.
- **The memorization probe**, `probe.toml`, holds three questions only the
  rules answer. No runner asks them yet.

**The size dial.** One prompt, one set of tests, three corpus sizes, each a
manifest under `corpus/`:

| Size | Corpus |
| --- | --- |
| `s` | identity-stack alone |
| `m` (default) | adds identity-model and the identity spec documents |
| `l` | adds public FastAPI and auth repositories, with helpers that do almost what identity-stack's do and examples that break its rules |

- Both arms get the same files on disk; only the codecite arm gets the index.
- Stage and run a size with `CORPUS=<size>` for both `prepare.sh` and
  `panel.sh`, or dispatch the Evals workflow with `corpus`. Under Inspect it is
  `-T corpus=<size>`, which must match the staged image.
- The scorecard has a table per size (`house_rules@<size>`). Calibration is
  gated at `m` only.

### `spec-questions`

- One question per sample, 59 in all, in an agent's words and not the spec's.
  Both arms have the spec documents as files.
- The agent writes an answer and a section to `/work/answer.txt`, and passes
  only when both are right.
- The accepted forms, and how the answers stay out of the sandbox, are in
  `tasks/spec-questions/README.md`.

### `linux-questions`

- Facts about a Linux kernel that was changed on purpose, so an answer from
  memory of the real one fails (#378). 36 questions; the agent gives the
  answer and its line.
- Locally only: the tree and its index are too large for CI. `prepare.sh`
  stages it from the clone `LINUX_REPO` names (default `~/repos/linux`), and
  builds a CodeGraph index of it, which the `tools` arms need, only with
  `CODEGRAPH_INDEX=1`.
- The changes, the calibration and why it froze out of band are in
  `tasks/linux-questions/README.md`.

### Replay tasks

`replay-<repo>-<pr>`: real past work.

- **The prompt** is an issue as it was asked, and **the project** is its
  repository just before the PR that closed it, with no later history.
- **The hidden tests** are the test files that PR added or changed.
- **The corpus** is that same tree.

Mine them with `codecite-replay-mine OWNER/REPO --clone <dir>`
(`src/codecite_evals/replay.py`). It takes merged PRs by a person that close
an issue, change source and add separate tests, and keeps one only when its
hidden tests fail before the fix and pass with it. `--pr <n>` mines one PR
again as a new version; it never rewrites a task.

Before a mined task freezes, by hand:

- read the "Names the tests use" section the miner adds to the prompt, which
  gives names an agent couldn't discover because the fix adds them;
- add what else the tests pin that the issue leaves open, such as an exact
  message;
- cut a PR too broad to replay in 600 s to the part its tests check.

A replay task has no registered name: it runs as `codecite_evals/ab -T
task_id=<id>`, which `panel.sh` does for it. `REPLAY_REPO` names its clone, by
default the history benchmark's in `~/.cache/codecite/history/<repo>`.

### Proving a task

Each task's `check.sh` proves it is well-formed, and CI runs them
(`eval-task`). What some of them need:

| Task | `check.sh` needs |
| --- | --- |
| `backchannel-logout` | uv and an identity-model checkout |
| `house-rules` | git, uv and the network (it fetches identity-stack at its pin unless `IDENTITY_STACK_REPO` names a clone that has it) |
| `spec-questions` | python3 (it runs `score.py` on every question's reference answer and on planted wrong ones) |
| a replay task | its repository and the language's toolchain |

```
IDENTITY_MODEL_REPO=~/repos/auth/identity-model evals/tasks/backchannel-logout/check.sh
```

### Running a task

- A task runs by name, as `codecite_evals/<task>` with `_` for `-`. `panel.sh`
  runs the one `TASK_ID` names (default `fastapi-middleware`).
- The sandbox image holds one task. Stage it with `inspect/prepare.sh
  <task-id>`, and rebuild after switching (`docker compose -f
  inspect/compose.yaml build`).

### Choosing the arms

Every task takes `-T arms=<set>`; for `panel.sh` it is `ARMS=<set>`:

| `-T arms=` | Arms it runs | Use it to |
| --- | --- | --- |
| `ab` | baseline and codecite; the default | Judge a change |
| `aa` | `baseline-a` and `baseline-b`, the same in every way | Measure noise: how wide the intervals are with no effect at all. No verdict |
| `baseline` | baseline alone, on the quick tier only | Calibrate a task (Calibrating a new task, below). No verdict |
| `assist` | baseline and `assist`: codecite only through a hook on the agent's own searches, off `PATH`, with no MCP and no note | Test `codecite assist` (#162) |
| `plugin` | baseline and `plugin`: Claude Code with the codecite plugin, and no note | Test the plugin |
| `channels` | baseline, `codecite`, `agents-md`, `assist` and `plugin` | Compare the ways to tell an agent about codecite. `agents-md` puts the note in the project's `AGENTS.md` and not in the prompt |
| `tools` | baseline, codecite and codegraph | Compare with CodeGraph on the same host. Not for `spec-questions` |
| `adoption` | baseline, codecite, `codegraph`, `codegraph-nohook` and `codecite-directive` | Compare CodeGraph as its installer sets it up, with and without its prompt hook, and codecite with a CodeGraph-style directive (`experiments/codegraph-adoption/`) |

- CI dispatches take every set but `channels` and `adoption`, which run
  locally.
- An arm without a tool has that tool and its indexes deleted.
- Logs go to `inspect/logs/<tier>-<set>/<task>/`: `<tier>/` for `ab` and
  `calibration/` for `baseline`.
- A run counts as having used codecite in the `assist` arm when the hook added
  at least one block.
- Comparisons with CodeGraph are reported, never gated. The direct one with
  codecite is `not measured` when either tool was used in fewer than half its
  usable runs.

## The gate run and the rerun

The A/B eval runs at one of two tiers. They share the task, the scorer, the
report and the gating panel; the number of epochs differs.

- **`quick`** is the gate run.
- **`full`** is the rerun of a pair that lost on `quick`, whose intervals are
  wide at 5 runs per arm. A loss there blocks (`docs/design.md`, Success
  criteria).

One A/B run, from a task to the gate's verdict:

```mermaid
flowchart TD
  t["task: tasks/#lt;id#gt;/<br/>prompt.md and project/"] --> img["sandbox image: the project,<br/>codecite and the prebuilt eval corpus"]
  img --> base["baseline arm<br/>codecite deleted, --no-mcp"]
  img --> arm["codecite arm: MCP tools, CLI on PATH,<br/>the agent snippet in the prompt<br/>(or the assist, plugin or tools arm)"]
  base & arm --> run["the agent works, at most 600 s,<br/>once per epoch"]
  run --> score["hidden tests and checks run after it exits<br/>pass only when all pass"]
  score --> card["scorecard: pass rate, tokens, wall time,<br/>95% bootstrap intervals, arm against baseline"]
  card --> gate{"gate"}
  gate -- "codecite used in under half the runs" --> nm["not measured"]
  gate -- "pass-rate upper bound below 0, or<br/>wall-time lower bound above +25%" --> loss["loss"]
  gate -- otherwise --> held["no loss, tokens reported, never gated"]
  loss -- "on quick" --> full["rerun at the full tier's epochs<br/>before it blocks"]
```

**The two panels:**

| Panel | Agent and models | Billed to | Runs | Verdicts |
| --- | --- | --- | --- | --- |
| Gating | Claude Code (`src/codecite_evals/claude_code.py`) on claude-haiku-5-5, claude-sonnet-5-5 and claude-opus-5-5 | The Claude subscription behind `CLAUDE_CODE_OAUTH_TOKEN` | Always | Gate |
| OpenRouter | pi on the models in the tier table below; no Anthropic model, because the gating panel already runs those on the subscription | Per token, to `OPENROUTER_API_KEY` | Beside it, only when `OPENROUTER=1` (in CI, only a dispatch with the `openrouter` input) | Reported, never part of the gate |

The two agents' results are reported apart, a row per model each:
`claude-code/<model>` and `openrouter/<model>`.

**The two tiers:**

| Tier | OpenRouter panel | Epochs per sample | Use it |
| --- | --- | --- | --- |
| `quick` | gpt-6.1-sol, amazon/ergo-1.0 | 5; spec-questions 1 | the gate run, on a PR that touches indexing, search, ranking or the CLI's output |
| `full` | gemini-4-argon, gpt-6.1-sol, gpt-6-luna-pro, glm-5.3, mistral-large-4-0, amazon/ergo-1.0; only with `OPENROUTER_FULL=1` | 10; spec-questions 3 | the rerun of a pair that lost on `quick`, before it blocks |

A code task has one sample per arm, so its runs per arm are its epochs. A
question task has one per question, so its runs are questions × epochs: 59 on
the quick tier and 177 on the full for `spec-questions`. A task's `task.json`
can set its own epochs, and `EPOCHS` overrides both. A replay task runs on the
gating panel alone.

### In CI

`.github/workflows/evals.yml` runs both tiers. It is advisory and never a
required check.

| Run | How to start it | What it does |
| --- | --- | --- |
| **Quick, the gate run** | Add the `eval` label to a PR | Runs `fastapi-middleware` and `spec-questions` once; their scorecards go to one PR comment, updated in place |
| **Full, the rerun** | After a quick loss, run the workflow by hand (Actions → Evals → Run workflow) with `tier: full` and the losing `task` | Its scorecard goes to the job summary |
| **Another arm set** | Dispatch with `arms` | As above |
| **OpenRouter** | Dispatch with `openrouter: true`; on the full tier also `openrouter_full_tier: true` | Adds the OpenRouter panel |

- Pushes don't rerun the quick tier: take the label off and put it back, or
  dispatch.
- Fork PRs never run: they get no secrets.
- `epochs` runs more epochs than the tier's own.
- `resume`, set to a stopped run's id, reruns only its missing samples.
- The logs and scorecard upload as the artifact `eval-logs-<tier>-<task>`, with
  the arm set after the tier (`eval-logs-quick-aa-<task>`), or
  `eval-logs-calibration-<task>`.

**The Claude token.** Claude Code's shell can read it, so before uploading,
`codecite_evals.scrub` deletes any log that holds it and fails the job. It
can't catch a copy the agent disguised on purpose, or one sent out through
api.anthropic.com, so use a token kept for evals alone.

### Spend limits

The OpenRouter budget once ran out because evals ran on nearly every commit.
These limits keep that from happening again (#297):

| Limit | Default | Where it's set | To go past it once |
| --- | --- | --- | --- |
| Eval runs started in any 24 hours | 6 | repository variable `EVALS_DAILY_MAX` | dispatch with `ignore_daily_cap: true` |
| OpenRouter | off | only the `openrouter` dispatch input | dispatch with `openrouter: true` |
| OpenRouter on the full tier, or past the quick tier's epochs | refused | `OPENROUTER_FULL` in `panel.sh`, the `openrouter_full_tier` dispatch input | dispatch with both |
| OpenRouter spend a month | the key's cap | oss-admin, `codecite_evals_key_limit_usd` | raise it there |
| A PR's runs | one per `eval` label | the workflow's trigger | take the label off and put it back |

- **The `budget` job** counts the runs whose eval job started. Over the cap it
  fails with the reason in its summary, and the eval job is skipped.
- **The only hard dollar limit** is the eval OpenRouter key's: $400 a month,
  set in Terraform in the private oss-admin repository. A change made in the
  OpenRouter dashboard is reverted on the next apply.

## The scorecard

**The gate.** One gate judges every task (`docs/design.md`, Success
criteria), and the scorecard states it above each task's tables:

| Measure | Loses when | Gated |
| --- | --- | --- |
| Pass rate | its interval's upper bound is below 0: any sure drop | yes |
| Wall time | its lower bound is above +25% | yes |
| Tokens | never: they get an interval but never lose | no |

- A pi model's verdict ends `reported, not gated`.
- The `"gate"` key that older replay tasks' `task.json` carry is ignored.

**The verdict.** `codecite-eval-report` opens with a line per task and
gating (Claude Code) model:

- `passes` when the gated pair has no loss, and `fails` when it loses;
- `no verdict, so not a pass` when the pair is incomplete or not measured,
  or when a model `panel.sh` names with `--expect` left no log (also when no
  log was written at all);
- with more than one gated pair (the channels set), the line fails if any
  pair fails and passes only if every pair passes, and it names each pair.

Calibrations and A/A rounds have no verdict lines, and pi's models are left
out of them.

**The tables.** Three per task; a calibration prints one:

1. **Per arm:** runs, how many used the arm's tool, pass rate, failures,
   timeouts, sandbox errors, median tokens and wall time, and the model's
   verdict.
2. **From the transcripts:** turns, output tokens, model time, other time,
   decode rate, the upstream providers, and normalised time, which is wall time
   with the model's speed evened out over both arms. A slower host for one arm
   shows here. The `assist` arm adds a table of its hook's calls and bytes.
3. **Intervals:** the 95% bootstrap interval of every measure, second arm
   against the first. A `*` marks a sure difference: past the gate's line for
   pass rate and time, past 5% for the rest, never for tokens.

`src/codecite_evals/report.py` defines every measure.

## Running the A/B eval locally

**Needs** Docker, [uv](https://docs.astral.sh/uv/), a release build of
codecite and an identity-model checkout (`IDENTITY_MODEL_REPO`, default
`~/repos/auth/identity-model`).

```
cargo build --release
evals/inspect/prepare.sh             # or: evals/inspect/prepare.sh spec-questions
cd evals
uv sync --locked
inspect/claude-token.sh             # once: sign in, paste the token; panel.sh reads it
set -a; . ~/.config/codecite/claude.env; set +a   # only for a direct `inspect eval`
uv run --locked inspect eval codecite_evals/fastapi_middleware --model claude-code/claude-haiku-5-5 --epochs 2
inspect/panel.sh quick               # or: TASK_ID=spec-questions inspect/panel.sh full
# pi on OpenRouter as well, billed per token:
set -a; . ~/.config/codecite/evals.env; set +a
export OPENROUTER_API_KEY="$OPENROUTER_EVAL_API_KEY"
uv run --locked inspect eval codecite_evals/fastapi_middleware --model openrouter/openai/gpt-6.1-sol -M strict_tools=false --epochs 2
OPENROUTER=1 inspect/panel.sh quick
uv run --locked codecite-eval-report --tier quick
```

- **Where files are found.** `inspect eval` and `codecite-eval-report` look
  under this `evals/` directory, or under `CODECITE_EVALS_DIR` when it is set.
- **Logs** land in `inspect/logs/`, with the last scorecard in `scorecard.md`;
  `uv run --locked inspect view` browses them. They are ignored by git and go
  with the worktree: copy them out before `git worktree remove`, or pass
  `--log-dir`.
- **A full run takes an hour or more.** Run it detached (for example
  `systemd-run --user --unit=codecite-panel -p MemoryMax=16G inspect/panel.sh
  full`), since a killed run leaves its sandboxes behind. `RETRY=1
  inspect/panel.sh full` reruns only the missing samples.
- **Options.** `EPOCHS` and `MAX_SANDBOXES` override a tier's defaults;
  arguments after the tier go to `inspect eval`.
- **Sandboxes at once.** `MAX_SANDBOXES` defaults to 12. Each sandbox takes two
  Docker networks, and Docker's default pools hold about 31; past them, sandbox
  starts fail with "all predefined address pools have been fully subnetted"
  (#111). To run more, add `"default-address-pools": [{"base":
  "10.200.0.0/16", "size": 24}]` to `/etc/docker/daemon.json` and restart
  Docker, as CI does. Past what the CPUs carry, samples wait on one another and
  the wait counts in their wall time: CI runs 8.
- **Unit tests** run offline, and CI runs them on every PR: `uv run --locked
  pytest`.

## Calibrating a new task

A task has to be hard enough that the arms can differ: one that every model
passes in both arms can't show codecite helping. Adjusting it while watching
codecite's arm could tune it until codecite wins. So calibrate on the baseline
arm only, then freeze the task before its first A/B run (`docs/design.md`,
Agent benchmark).

1. **Add** `tasks/<id>/` with a new id, and prove it with its `check.sh` and
   `planted.sh`. Leave `frozen_at` out of its `task.json`.
2. **Run the baseline arm** on the quick panel, once per size for a size-dial
   task:
   - in CI, dispatch the Evals workflow with `task: <id>` and `arms: baseline`;
   - or locally, `evals/inspect/prepare.sh <id>`, rebuild the image, then
     `TASK_ID=<id> ARMS=baseline evals/inspect/panel.sh quick`.
3. **Check the band.** The task is in band when baseline passes 40–80% of
   runs pooled over the quick panel's models and no model passes every run.
   Too easy or too hard: adjust it and calibrate again. Never run the codecite
   arm while calibrating.
4. **Freeze it:** set `frozen_at` in its `task.json` to the commit its first
   A/B run runs at, in the PR that adds the task to the panel.
   - From then on CI's frozen-task check (`uv run --locked
     codecite-eval-frozen`) fails any PR that changes a file under
     `tasks/<id>/` or moves `frozen_at`.
   - A task frozen out of band says why in `frozen_reason`, in the commit
     that `frozen_at` names.
   - A task that needs changing after that is a new task: copy it to a new
     id and calibrate that.

## How a sample runs

- **The sandbox image** holds the agent, the task's project with its
  dependencies installed, the source the task's corpus covers, and codecite
  with the `eval` corpus already indexed.
- **The baseline arm** has codecite deleted before the agent starts, and no MCP
  server.
- **The codecite arm** gets `search`, `read` and `requirements` as native
  tools from `codecite mcp`, codecite on `PATH`, and a note in its prompt: the
  agent snippet from `docs/usage.md`, advice on specs when the corpus has them,
  and which tools mirror which commands. Otherwise the arms are identical.
- **`used codecite`** counts the runs with at least one call to it, as a tool
  or through the shell. Text that only names codecite doesn't count.
- **Network.** The sandbox's only way out is a proxy that lets through
  api.anthropic.com. Claude Code calls the API through it, with the token. pi's
  calls leave through Inspect's bridge, so it never holds a key; OpenRouter
  picks the host within the account's privacy settings.
- **Scoring.** The hidden tests, checks and expected answers reach the sandbox
  only after the agent exits. A sample passes when all of them pass.
- **Failures:**

| What happened | Outcome | Scorecard column |
| --- | --- | --- |
| The agent runs past 600 s | Fails: what it left behind is scored, but the sample can't pass | `timeouts`, listed under the table with its model, arm and epoch and named in that model's verdict |
| The sandbox fails mid-run | Fails, the same way | `sandbox errors`, listed and named the same way |
| pi's output overflows Inspect's stream limit or fails to decode | The agent's failure | neither column |
| Hidden tests or checks hang | Fails | — |
| pi reports a provider error | Infrastructure: the sample errors and Inspect retries it (`--retry-on-error 2`) | errored samples are never scored |
