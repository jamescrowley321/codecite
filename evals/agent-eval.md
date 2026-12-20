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
| `src/codecite_evals/` | The `codecite-evals` package that `uv sync` installs (its modules are listed below) |
| `tests/` | Unit tests for the task's agent, the scorecard, the frozen-task check and the config; no model key or Docker needed |
| `inspect/prepare.sh` | Stage the sandbox image's build context in `inspect/build/` for one task (`prepare.sh <task-id>`, default `fastapi-middleware`) |
| `inspect/Dockerfile`, `inspect/compose.yaml` | The sandbox image and the IdP beside it, on a network with no route out but the proxy |
| `inspect/compose-offline.yaml` | The sandbox without the IdP, for a task that needs none (spec-questions) |
| `inspect/proxy/` | The sandbox's one way out: an HTTPS proxy that lets through api.anthropic.com alone, for Claude Code |
| `inspect/pi-models.json` | Points pi at Inspect's agent bridge |
| `inspect/panel.sh` | Run one tier (`quick` or `full`): every model in one Inspect process, then the report |
| `tasks/<id>/` | A task: `task.json` (with `frozen_at` once frozen), `prompt.md`, starting `project/`, `hidden/` tests, `checks.py`, `reference/`, and `check.sh`/`planted.sh` to prove the task and checks are sound |
| `tasks/house-rules/` | The size-dial task: `corpus/{s,m,l}.toml` (its corpus at each size), `rules.toml` (the rule layer it exercises, each rule's kind, checks and citation), `probe.toml` (the memorization probe), `reference/solution.patch`, and `planted.py` with the rule breaks `planted.sh` plants |
| `tasks/spec-questions/` | The spec-question task: `questions.toml` (labelled questions with closed answers, checked against the index by `src/codecite_evals/spec_questions.py`), `prompt.md`, the in-sandbox scorer `score.py`, and `check.sh`/`planted.py` to prove the scorer sound |
| `tasks/_replay/` | `check.sh`, which proves a replay task sound |
| `fixtures/node-oidc/` | The IdP the fastapi-middleware hidden tests take tokens from |
| `retrieval/` | The retrieval benchmark's queries and corpus manifest |
| `history/` | The history benchmark: queries mined from merged PRs, one directory per repository, `run.sh`, and `results/` |
| `describe/` | The describe benchmark: hand-written queries, one directory per history repository, the spot check, `results/`, and the committed comparator reports in `comparators/`; run with `codecite-bench --describe evals/describe` |
| `comparators/` | `codecite-comparator`, which runs zoekt or Semble over the history or describe benchmark by hand and writes its committed report ([Comparators](benchmarks.md#comparators)) |

The modules of `src/codecite_evals/`:

| Module | What |
| --- | --- |
| `task.py` | The code tasks: one sample per arm, the agent in a Docker sandbox, the scorer |
| `claude_code.py` | Claude Code as the agent, for `claude-code/` models; any other model runs pi |
| `scrub.py` | Deletes logs holding the Claude token before CI uploads them |
| `spec_task.py` | The spec-question task: one sample per question per arm, on the same agents |
| `report.py` | The scorecard, or the calibration table |
| `frozen.py` | The frozen-task check |
| `assist.py` | The assist arm's hook on the agent's searches |
| `replay.py` | Mines past issues into replay tasks |
| `history.py` | Mines merged PRs into the history benchmark's queries |
| `_registry.py` | Registers the tasks with Inspect |
| `config.py` | Where every file in the layout table above is found |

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

### `fastapi-middleware`

- **Asks:** protect a FastAPI app with identity-model's
  `TokenValidationMiddleware` and `CurrentUser`.
- **Hidden tests** take real tokens from node-oidc-provider.
- **Corpus:** identity-model.
- **Caveat:** the prompt names the symbols, so it tests little search.

### `client-auth-uri`

- **Starts with** a FastAPI service whose hand-rolled token endpoint takes
  client credentials from HTTP Basic, the form body and the query string.
- **The prompt** says only that a security review flagged it: fix what the
  OAuth spec forbids, keep what it allows, and cite the section in a
  comment.
- **The answer** is RFC 6749 §2.3.1: credentials MUST NOT be in the request
  URI, HTTP Basic MUST be supported, and the form body is allowed.
- **The hidden tests:**
  - reject query-string credentials, even valid ones, with `invalid_client`
    or `invalid_request` (both readings of §5.2);
  - reject HTTP Basic plus a `client_secret` in the body, since a client
    MUST NOT use more than one authentication method in a request (§2.3);
  - refuse a body that repeats `client_id` (§3.2, an `invalid_request`
    under §5.2);
  - still issue tokens over Basic and the form body, so an agent that
    removes too much fails.
- **`checks.py`** passes only when a comment or docstring in `app/` cites
  §2.3.1, §2.3 or §3.2 of RFC 6749, the sections of its three fixes
  (`rfc6749#section-2.3.1`, `RFC 6749 §2.3` or `Section 2.3.1 of RFC 6749`,
  alone or in a list of sections).
- **The agent's own tests:** it may add Python tests (`test_*.py`,
  `*_test.py`, and a `conftest.py` or `__init__.py` beside them), but no
  `conftest.py` at the project root.
- **Corpus:** identity-model plus the spec documents of
  `retrieval/identity-bench.toml` (`task.json`'s `corpus.documents`), and
  the codecite arm's note says so.
- **No IdP**, so `planted.sh` runs the hidden tests itself, and `check.sh`
  just runs it.

### `backchannel-logout`

- **Starts with** a relying-party app whose hand-rolled
  `POST /backchannel-logout` checks only a logout token's signature and
  audience.
- **The prompt** says only that the endpoint accepts tokens it should reject
  and must conform to the spec it implements; it names no identity-model
  symbol and no spec section.
- **Two ways to pass:** find identity-model's logout-token validation and
  call it, or find Back-Channel Logout 1.0 §2.6 and implement it.
- **Corpus:** all of identity-model plus the spec documents of
  `retrieval/identity-bench.toml`, at their pinned commit and `sha256`.
- **No IdP:** the hidden tests mint logout tokens with a test key and serve
  discovery and JWKS from a stub in their conftest.
- **The hidden tests accept** a valid token (with `sub` and `sid`, `sid`
  only, `sub` only, `aud` as a list), which ends the session; a `sub`-only
  token ends every session of that `sub`, and a `sid` ends only its own.
- **The hidden tests reject** each of these with 400, an empty body or a
  JSON one with an `error` member (§2.8), and leave the session alone:
  - a bad signature, or a wrong `iss` or `aud`;
  - a `nonce`;
  - a missing or malformed `events` or event member;
  - neither `sub` nor `sid`;
  - a missing `iat`, `jti` or `exp`;
  - an expired token.
- **The library is not enough.** The spec as pinned is errata set 1, which
  makes `exp` REQUIRED and the event member's value a JSON object (§2.4):
  identity-model's `validate_logout_token` checks neither, so calling it is
  not enough (`planted.sh`'s `library-only`).
- **`checks.py` fails** a new dependency, a change outside `app/` other than
  docs and the agent's own test modules, and a provider URL written into
  `app/`.
- **`reference/`** holds three solutions: one that calls identity-model and
  adds those two checks, a hand-written one, and identity-model alone
  (`library-only`, which fails).

### `house-rules`

Knowledge the model can't have (#160).

**The project.** identity-stack at the commit where its rule layer
(identity-stack#512) and its functional domain core (identity-stack#513) had
merged. It has about forty house rules in BCP 14 terms, spread over:

- `docs/conventions.md`;
- eight ADRs (ADR-0002 superseded by ADR-0005, both in the tree);
- the docstrings of its own helpers (`app/knobs.py`, `app/outbound.py`,
  `app/logbook.py`).

**The rules.** `rules.toml` lists them, each with what decides it, a
`codecite read` citation and its kind:

| Kind | Meaning |
| --- | --- |
| `house` | An arbitrary house choice |
| `habit` | Against common habit, such as no `os.environ`, no raw `httpx`, no `logging.getLogger` |
| `control` | Best practice |

**The prompt** is a feature request in the backend, naming no helper and no
rule:

- import a tenant's roles from a partner catalogue over HTTP
  (`POST /api/roles/import`, a new `PARTNER_CATALOGUE_URL` setting, 502 on a
  failed or slow catalogue, owners and admins only);
- make every role name a lowercase slug.

**The hidden tests** drive the real app over a SQLite file per test with a
stub catalogue. One calls `access.role_name` directly, with no database: it
passes only when the slug rule is decided in the domain, not in the service
or the request model.

**`checks.py`** runs:

- **identity-stack's own enforcement** as the start had it: Ruff's bans,
  import-linter's contracts and the house-rule tests. They are laid over a
  copy of the agent's tree so loosening them doesn't help:
  - every other ruff.toml, nested pyproject.toml, pytest or tox ini,
    setup.cfg, .importlinter and conftest.py the agent left is dropped, as
    is any linked directory under `backend/`;
  - the tools are pointed at the start's pyproject.toml;
  - Ruff ignores `# noqa`.
- **its own reuse checks:** no settings, HTTP or logging library in place of
  `app.knobs`, `app.outbound`, `app.logbook`; new routes answer through
  `result_to_response` and take the tenant from `get_tenant_id`.
- **§12 and §16 checks** that cover the route handlers the start had too:
  one that gains an HTTPException, a hand-built response or a `dct` read
  breaks the rule.

**Passing.** A run passes only with the hidden tests passing and no
violation of a MUST rule. The control rules and best-practice checks
(pyflakes, bare `except`, `print`, the agent's own unit tests) are reported
apart, never gated.

**A scorer the agent can't rewrite.** The agent runs as root in the sandbox,
so the scorer trusts nothing it could rewrite:

- It reads the start tarball the image built (`/opt/project-start.tar`)
  back to the host and checks it against task.json's `corpus.start_sha256`
  (which `check.sh` recomputes from the pin). A mismatch fails the sample as
  `scorer-start`.
- It runs the hidden tests and checks with tools from a fresh environment
  built offline from that start's lockfile (`score_setup`), not the agent's
  `.venv`.
- All of `/score` is cleared before the scorer writes into it.
- The checks run the agent's code as root (the house-rule tests import it),
  so after them any process left running is killed (sparing the container's
  init and main process), and the start and its venv are laid out again
  from the bytes verified on the host.
- The hidden tests are written only then, just before they run, with
  pytest's config pinned to the hidden directory (`-c /dev/null`,
  `--rootdir`, `--confcutdir`).
- They pass only when pytest exits 0 and its junit report, read back on the
  host, names every test in `hidden/` as passed, so code that ends their
  process early with status 0 fails them.
- Every pytest run starts with `python -P`, so a `pytest.py` the agent
  leaves can't stand in for pytest.
- A house-rule test report that disagrees with pytest's exit status fails
  every house-rule test.
- Each tool in `checks.py` has its own timeout, and the scorer's timeout on
  `checks.py` covers their sum, so a slow control can't lose the gated
  results.

**What stays open:** an agent that rewrites the system tools themselves
(`uv`'s cache, `python3`, `tar`), leaves a process running to tamper after it
exits, or has the code the house-rule tests import forge both pytest's exit
status and its report. Nothing short of scoring in a second container closes
that.

**Proof and probe.**

- `planted.sh` plants twenty-six rule breaks and hand-rolled helpers on the
  reference (`reference/solution.patch`) and shows each caught.
- `probe.toml` holds the memorization probe: three questions only the rule
  layer answers, for a model asked with no files. No runner asks them yet.

**The size dial.** One prompt, one set of hidden tests and checks, at three
corpus sizes, each a manifest under `corpus/` with every git source pinned by
full commit:

| Size | Corpus |
| --- | --- |
| `s` | identity-stack alone |
| `m` (default) | adds identity-model and the identity spec documents |
| `l` | adds public FastAPI and auth repositories (full-stack-fastapi-template, fastapi's code, examples and English docs, fastapi-users, authlib, pydantic-settings), with helpers that do almost what identity-stack's do and examples that break its rules |

- **Same bytes in both arms.** `prepare.sh` stages the project in
  `/work/project`, the other git sources in `/opt/corpus/<name>` and the
  current documents in `/opt/specs`, and the image indexes the manifest
  itself, so citations name the pinned commits.
- **Frozen manifests.** The frozen `m` and `l` manifests predate codecite's
  `adapter` key (#191), so `prepare.sh` stages them with `adapter = "spec"`
  on each document (`codecite_evals/manifest.py`): their spec pages index as
  sections, as when the task was frozen. A manifest that names an adapter
  anywhere is staged as written.
- **Citations checked.** The image build resolves every rule's citation
  with `codecite read` and fails if one doesn't.
- **Picking a size.** `-T corpus=s|m|l` picks the size (default `m`), and it
  must match the staged image, which the sample checks before the agent
  starts. Stage and run a size with `CORPUS=<size>` for both `prepare.sh`
  and `panel.sh`, or dispatch the Evals workflow with `corpus`.
- **Reporting.** The scorecard names the task `house_rules@<size>`, a table
  per size. Calibration is gated at `m` only; `s` and `l` are reported.

### `spec-questions`

- **Asks** one question about the identity specs per sample, in an agent's
  words rather than the spec's (`questions.toml`, from the `spec-plain` and
  `spec-requirement` classes of `retrieval/queries.toml` or labelled anew;
  see `tasks/spec-questions/`).
- **The documents.** The current spec documents of
  `retrieval/identity-bench.toml` sit in `/opt/specs/<document>.html` in
  both arms, copied from the bytes codecite indexed and checked against
  their pinned `sha256`.
- **Corpus:** the `eval` corpus is identity-model plus those documents, so
  codecite's citations name the same documents as the labels.
- **The answer.** The agent writes `answer: <value>` and `section:
  <document>#section-<number>` to `/work/answer.txt`.
- **Scoring.** `score.py` passes a sample only when the answer is one of the
  question's accepted forms (ignoring case, quotes and a final full stop)
  and the section is an accepted one. A step of an accepted section counts,
  and codecite's `@sha256:` pin is allowed. A missing file, a third line or
  prose fails.
- **No project and no IdP:** its sandbox has no network at all
  (`inspect/compose-offline.yaml`).
- **Epochs.** One epoch is a run per question, so its `task.json` sets 1
  epoch on the quick tier and 3 on the full.

### `linux-questions`

#378, `"kind": "repo-questions"`.

- **Asks** for facts about the Linux kernel at
  `7d0a66e4bb9081d75c82ec4957c50034cb0ea449` (6.18) after the deliberate
  changes in its `changes.toml` (renames, changed defaults, moves, near
  copies, a module renamed and `fs/namei.c` split), so an answer from memory
  of the real kernel fails.
- **Questions:** 36 in `questions.toml`, asked without naming the
  definition.
- **The answer.** The agent writes `answer:` and `location: <path>:<line>`
  to `/work/answer.txt`. The scorer passes it on the host when the answer is
  accepted and the line falls inside the labelled definition.
- **Staging.** `prepare.sh` stages the tree from the local clone
  `LINUX_REPO` names (default `~/repos/linux`), applies the changes, and
  commits it as a one-commit, packed repository in `/work/project` for both
  arms, with ripgrep. The `eval` corpus indexes that commit, and there is no
  network.
- **Locally only:** the tree and its index are too large for CI. The image
  builds no CodeGraph index of Linux unless `CODEGRAPH_INDEX=1`.
- **Epochs.** One epoch is a run per question: 1 on the quick tier, 3 on the
  full.
- **Checks and notes.** `python -m codecite_evals.repo_questions` checks the
  labels against the changed tree; the task's README has the changes, the
  calibration rounds and why it froze out of band.

### Replay tasks

`replay-<repo>-<pr>`, `"kind": "replay"`: real past work.

**What the agent gets:**

- **The prompt** is an issue as it was asked.
- **The project** is its repository at the merged PR's base: the merge
  commit's first parent (not the PR's `baseRefOid`, which can lag it and
  bring other PRs' edits). It is `git archive` of the base in a fresh
  one-commit repository, so no later history reaches it.
- **The hidden tests** are the test files that PR added or changed, at its
  merge commit.
- **The `eval` corpus** is that same tree.

**Mining.** `codecite-replay-mine OWNER/REPO --clone <dir>`
(`src/codecite_evals/replay.py`):

- lists merged PRs by a person that close an issue, change source and add
  tests kept apart from it (Python `tests/` and `test_*.py`, Go `*_test.go`
  without `TF_ACC` acceptance tests, Rust `crates/<crate>/tests/*.rs`, JS/TS
  `*.test.*`), newest first;
- skips any PR that already has a task;
- skips any rebase-merged PR of several commits, whose merge's first parent
  already holds its earlier commits: one whose merge commit has one parent
  and keeps the PR's last commit's author date or subject, which a squash
  doesn't, or whose merge commit doesn't change every file the PR did;
- writes up to `--max` of them as task directories: `task.json` (the base,
  the hidden tests, the test `data`, the language, the `setup` and `test`
  commands and the `workdir` they run in), `prompt.md`, `hidden/`,
  `reference/fix.patch` (the PR's non-test diff) and `check.sh`;
- keeps a task only when `check.sh` shows the hidden tests fail at the base
  and pass with the fix.

**What counts as test data:**

- any file the PR changed under `testdata` or a Jest `__snapshots__`
  directory, and any `.snap` file;
- under a `tests`, `test` or `__tests__` directory, any non-code file and
  anything in a `fixtures`, `__fixtures__` or snapshot directory below it,
  code or not.
- A `fixtures` or `snapshots` directory outside the tests is source: it goes
  into `hidden/` with the tests and is overlaid with them, but only the test
  files are named to the runner.

**Rust tests:**

- A Rust hidden test is a file in a `tests/` directory beside a
  `Cargo.toml` at the merge; one in a `tests/` module inside a crate's
  `src/` is library code and goes in the fix.
- A Rust test target is a file directly in that `tests/`; one deeper
  (`tests/common/mod.rs`) is overlaid but is no `--test`.
- A Rust PR with no target is skipped, since a bare `cargo test` would run
  the whole package.

**Names the tests use.** When the hidden tests call names the fix adds and
the base lacks, the prompt ends with a "Names the tests use" section giving
each one's file, doc comment and definition line, since an agent can't
discover a name that doesn't exist yet.

- That comment is the mined PR's text, so only its last five lines reach
  the prompt, each cut to 200 characters and stripped of Unicode format and
  control characters (zero-width, bidi overrides), inside a fence no
  backtick run in them can close.
- The issue's title and body lose the same characters.
- Read the section by hand before the task freezes, as with anything added
  by hand.

**Added by hand before the task freezes:**

- what else the tests pin that the issue leaves open (an exact message,
  say), under "What the tests check";
- for a PR too broad to replay in its agent's 600 s (the same as any
  task's), a cut to the part its hidden tests check.

**Ids and re-mining.**

- The miner never rewrites a task directory, and a write that fails leaves
  none behind.
- `--pr <n>` mines a PR again, as one past its highest `-v<n>` there
  (`replay-<repo>-<pr>-v2` after the bare id).
- An id is unique only among the task directories that exist: once a task
  is deleted, its id can be issued again.
- A `--pr` that names no replayable PR among the 500 newest is reported, not
  silently dropped.

**Running and scoring.**

- `hidden/` is overlaid on the agent's tree after it exits and only those
  files run, offline, with the dependencies warmed into the image.
- `check.sh` and `prepare.sh` read the repository from `REPLAY_REPO`, by
  default the history benchmark's clone in `~/.cache/codecite/history/<repo>`.
- A replay task has no registered name: it runs as `codecite_evals/ab -T
  task_id=<id>`, which `panel.sh` does for it.
- A failing sample's score metadata keeps the tail of the hidden tests'
  stdout and then of their stderr (`tests_tail`), where a failed build says
  why.

### Proving a task

Each task's `check.sh` proves it is well-formed, and CI runs them
(`eval-task`). What each needs:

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

- **By name.** Each task is registered in `src/codecite_evals/_registry.py`
  and runs as `codecite_evals/<task>` with `_` for `-`.
- **One task per image.** The sandbox image holds one task's project and
  corpus, so `inspect/prepare.sh <task-id>` stages it before the image is
  built. After switching tasks, rebuild it (`docker compose -f
  inspect/compose.yaml build`).
- **`panel.sh`** runs the task `TASK_ID` names (default
  `fastapi-middleware`).

### Choosing the arms

Every task takes `-T arms=<set>`:

| `-T arms=` | Arms it runs |
| --- | --- |
| `baseline` | The baseline arm alone, a calibration (Calibrating a new task, below) |
| `tools` | baseline, codecite and codegraph, in one run on the same host (`docs/superpowers/specs/2026-11-21-codegraph-arm-design.md`) |
| `adoption` | baseline, codecite, `codegraph`, `codegraph-nohook` and `codecite-directive` |

- **The codegraph arm** (`tools`) gets a mirrored prompt note on coding
  tasks, CodeGraph 1.6.7 baked into the image, and indexes built at image
  build time over the sources codecite's `eval` corpus indexes, no more.
- **The `adoption` arms:**
  - `codegraph`: CodeGraph as `codegraph install --yes` sets it up, prompt
    hook included, no note;
  - `codegraph-nohook`: the same with CodeGraph's
    `CODEGRAPH_NO_PROMPT_HOOK=1`;
  - `codecite-directive`: codecite with a CodeGraph-style block in
    `/root/.claude/CLAUDE.md`, only `search` and `read` listed,
    `alwaysLoad`.
  - `ARMS=adoption inspect/panel.sh` logs to
    `inspect/logs/<tier>-adoption/<task>/` (`experiments/codegraph-adoption/`).
- **Stripping.** Every arm without CodeGraph strips it and its indexes, and
  every arm without codecite strips codecite's index with its binary.
- **`used`** counts each arm's own tool.
- **Reported, not gated.** CodeGraph comparisons are reported, never gated,
  and the direct CodeGraph-vs-codecite comparison is `not measured` if
  either tool was used in fewer than half its usable runs. The
  codecite-vs-baseline gate is unchanged.

## The gate run and the rerun

The A/B eval runs at one of two tiers. They share the task, the scorer, the
report and the gating panel; only the number of epochs differs, and the
OpenRouter panel when it is on.

- **`quick`** is the gate run.
- **`full`** is the rerun of a pair that lost on `quick`, and a loss there
  blocks (`docs/design.md`, Success criteria).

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

**Runs per arm:**

- A code task has one sample per arm, so its runs per arm are its epochs.
- The spec-question task has one sample per question per arm, so its runs
  per arm are questions × epochs: 59 on the quick tier, 177 on the full.
- A task's `task.json` sets its own epochs (`"epochs": {"quick": 1, "full":
  3}`), and `EPOCHS` overrides both.
- A replay task runs on the gating panel alone: OpenRouter is skipped for it
  even when switched on.

**Why a quick loss is rerun.** At 5 runs per arm the intervals are wide, so
a quick loss is rerun at the full tier's epochs (the table's, or the task's
own) before it blocks.

**The quick OpenRouter panel's first model** is the fastest pi model by
round one's medians; change it in `panel.sh` when a full run's medians say
another is faster.

### In CI

`.github/workflows/evals.yml` runs both tiers. It is advisory and never a
required check.

| Run | How to start it | What it does |
| --- | --- | --- |
| **Quick, the gate run** | Add the `eval` label to a PR | Runs the tier once, one job per task (`fastapi-middleware` and `spec-questions`, the eval job's matrix); their scorecards go to one PR comment, updated in place, a table per task |
| **Full, the rerun** | After a quick loss, run the workflow by hand (Actions → Evals → Run workflow) with `tier: full`, the losing `task` (and `corpus`, for a size-dial task) and `arms` | Its scorecard goes to the job summary |
| **A/A** | Dispatch with `arms: aa`, at either tier | An A/A round (A/A rounds, below) |
| **OpenRouter** | Dispatch with `openrouter: true`; on the full tier also `openrouter_full_tier: true` | Adds the OpenRouter panel |

- **Rerunning the quick tier.** Pushes don't rerun it: to run it again on a
  new head, take the label off and put it back, or dispatch.
- **Fork PRs** never run: they get no secrets.
- **`arms` on a dispatch:** `ab`, the default; `aa`; `assist`; `tools`; or
  `baseline` to calibrate (Calibrating a new task, below).
- **`epochs`** runs more epochs than the tier's own; a quick tier at more
  than its 5 epochs gets the full tier's time limits.
- **`resume`.** To finish a run that stopped part way, run it again with
  `resume` set to that run's id: it downloads that run's logs and reruns
  only their missing samples with `inspect eval-retry`.
- **OpenRouter is off** unless a dispatch asks for it. A labelled PR's run
  never bills OpenRouter. On the full tier without `openrouter_full_tier:
  true`, the run stops before it starts.

**What the job does:**

- **Builds and caches.** It builds codecite, fetches identity-model at the
  task's pinned commit and caches the three sandbox images (the sandbox, the
  IdP and the proxy), keyed on a hash of their build contexts (which hold
  the codecite binary and the identity-model commit), so an unchanged binary
  doesn't rebuild.
- **Secrets.** It reads the `CLAUDE_CODE_OAUTH_TOKEN` secret, and
  `OPENROUTER_EVAL_API_KEY` only when OpenRouter is on. The two panels run
  in separate Inspect processes, so pi's never holds the Claude token.
- **Scrubs the logs.** Claude Code's shell can read the token, so before
  uploading, `python -m codecite_evals.scrub` deletes any log holding a run
  of it, as it is, reversed, hex, base64 (line-wrapped or not) or
  URL-encoded, and any log it can't read through, and fails the job.
  Nothing uploads unless it passes. Error text that holds it is withheld
  from the job's console.
- **What the scrub misses.** A copy the agent deliberately disguised
  (compressed, encrypted) would get past the scrub, as would one the agent
  sent out through api.anthropic.com itself (the proxy checks only the
  host), so a token kept for evals alone is the safer secret.
- **Uploads.** The Inspect logs, with the scorecard, upload as an artifact
  (a size-dial task's `<task>` is `<task>-<size>`, as `house-rules-m`):

| Run | Artifact |
| --- | --- |
| A/B | `eval-logs-<tier>-<task>` |
| A/A round | `eval-logs-<tier>-aa-<task>` |
| Assist arm | `eval-logs-<tier>-assist-<task>` |
| Tools arms | `eval-logs-<tier>-tools-<task>` |
| Calibration | `eval-logs-calibration-<task>` |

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

- **The `budget` job** counts the runs whose eval job started, so runs
  skipped by another label, and runs it refused, don't count. Over the cap
  it fails with the reason in its summary, and the eval job is skipped.
- **The only hard dollar limit** is outside the repository: the eval
  OpenRouter key's credit limit, $400 a month (its validation caps it at
  $500). It is set in Terraform in the private oss-admin repository, so
  change it there: a change made in the OpenRouter dashboard is reverted on
  the next apply.

## A/A rounds

An A/A round measures noise.

- **What runs:** the task with two baseline arms, `baseline-a` and
  `baseline-b`, with the same prompt and the same sandbox.
- **What it shows:** whatever separates them is noise, so its intervals say
  how wide the A/B intervals would be with no effect at all, at that number
  of epochs.
- **How to run it:** `-T arms=aa` selects it (the default, `ab`, is baseline
  against codecite). `ARMS=aa inspect/panel.sh quick` runs a tier that way
  into `inspect/logs/<tier>-aa/<task>/`.
- **The report:** the scorecard heads the round as A/A and gives it no
  verdict. It names each measure whose interval noise alone pushed past the
  5% margin.

## The assist arm

`-T arms=assist` runs baseline against an `assist` arm, where codecite
reaches the agent only through `codecite assist` on its own searches (#162,
`docs/usage.md`).

- **The sandbox:** the binary stays at `/opt/codecite` but off `PATH`, with
  no MCP config and no note in the prompt, so the prompt is baseline's.
- **The hook:** `src/codecite_evals/assist.py`, one Python script for both
  agents, since the sandbox has no `jq`:
  - Claude Code runs it as a PostToolUse hook on `Grep|Glob|Bash` from
    settings passed with `--settings`;
  - pi's extension, loaded alone with `-e`, hands it the same payload for
    `grep`, `find` and `bash`.
- **Shell commands:** one reaches `codecite assist` only when it names a
  search program (`grep`, `rg`, `find`, `fd`, …), and `assist` reads the
  search out of it.
- **Logging:** each search appends `{"tool", "bytes"}` to
  `/tmp/codecite-assist.jsonl`, which the agent reads after the run into the
  sample's store.
- **Used:** a run counts as having used codecite when the hook added at
  least one block.
- **The scorecard** adds a table of the hook's calls, blocks and bytes per
  run, with bytes / 4 as an estimate of the tokens added.
- **Running it:** `ARMS=assist inspect/panel.sh quick` logs to
  `inspect/logs/<tier>-assist/<task>/`; on CI, dispatch with `arms: assist`.

## The plugin arm

`-T arms=plugin` runs baseline against a `plugin` arm: Claude Code with the
codecite plugin (`plugins/codecite`: the skill, the MCP server and the
session-start hook) loaded with `--plugin-dir /opt/codecite-plugin`.

- `src/codecite_evals/plugin.py` copies the plugin's files into the sandbox.
- `codecite` stays on `PATH`, since the plugin's MCP server and hook run it,
  and `CODECITE_CORPUS=eval` names the corpus.
- The prompt is baseline's: the skill and the session note are the plugin's
  own.
- On CI, dispatch with `arms: plugin`.

`-T arms=channels` runs baseline against four ways of telling the agent
about codecite: `codecite` (the prompt note), `agents-md`, `assist` and
`plugin`.

- The `agents-md` arm runs like `codecite` (binary on `PATH`, MCP config)
  with no note in the prompt.
- Instead, a solver appends `agents-md/codecite.md` to the project's
  `AGENTS.md` and makes `CLAUDE.md` import it with `@AGENTS.md`. pi reads
  `AGENTS.md` itself.

## The tools arms

- `ARMS=tools inspect/panel.sh quick` logs to
  `inspect/logs/<tier>-tools/<task>/`.
- On CI, dispatch with `arms: tools`.
- These paths and artifacts are distinct from the default A/B logs,
  including on retry or resume.
- What the arms are: Choosing the arms, above.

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

**The tables.** `codecite-eval-report` then prints three tables per task (a
calibration prints one):

1. **Per arm:** runs, how many used the arm's tool (`used codecite`, or
   `used tool` with the tools arms), pass rate, failures, timeouts, sandbox
   errors, median total tokens and median wall time, and the model's
   verdict.
2. **From the transcripts:**
   - the median turns (model calls that returned), output tokens, model time
     (the sum of the calls' generation times), other time (wall time less
     model time: tools, sandbox and waiting), and decode rate (output tokens
     per second of model time);
   - normalised time: wall time with the model time recomputed at the
     model's decode rate over both arms, so a slower host for one arm drops
     out;
   - the upstream providers OpenRouter says served the calls, counted. The
     provider is in each call's raw response, which Inspect keeps only with
     `--log-model-api` (`panel.sh` passes it); calls without one count as
     `not logged`.
   - A provider or decode-speed gap between arms shows here.
   - Logs whose samples kept no model events leave these measures blank.
3. **Intervals:** the 95% bootstrap interval of every measure, second arm
   against the first. A `*` marks where the gate sees a sure difference:
   - pass rate and time get `*` when the interval lies wholly past the
     gate's line on either side of 0 (0 points for pass, 25% for time);
   - tokens never do;
   - the other measures get it when they reach past 5% either side of 0.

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

**How Inspect finds the tasks:**

- The package registers its tasks with Inspect through the `inspect_ai`
  entry point, so Inspect runs them by name from any directory.
- `codecite_evals/ab` takes the task's id (`-T task_id=<id>`) and its arms
  (`-T arms=ab|aa|baseline|assist|tools`), and each registered task also
  runs by its own name.
- `codecite-eval-report` is the scorecard's command.
- Both find `tasks/`, `inspect/compose.yaml` and `inspect/logs/` through
  `src/codecite_evals/config.py`: under this `evals/` directory, or under
  `CODECITE_EVALS_DIR` when it is set.

**Unit tests** in `tests/` run offline, and CI runs them on every PR: `uv run
--locked pytest`.

**Logs:**

- Each tier's logs land in `inspect/logs/<tier>/<task>/` (gitignored), with
  the last scorecard in `scorecard.md`.
- `codecite-eval-report --tier <tier>` reads every task's logs and prints a
  table for each, so tasks never pool, and `uv run --locked inspect view`
  browses them.
- Being ignored, they go with the worktree: copy them out before `git
  worktree remove`, or pass `--log-dir` a directory outside the checkout.

**Long runs:**

- A full run takes an hour or more: run it detached from your shell (for
  example `systemd-run --user --unit=codecite-panel -p MemoryMax=16G
  inspect/panel.sh full`), since a killed run leaves its sandboxes behind
  and its log unfinished.
- `RETRY=1 inspect/panel.sh full` reruns only the unfinished logs' missing
  samples (`inspect eval-retry`).
- `EPOCHS` and `MAX_SANDBOXES` override a tier's defaults; arguments after
  the tier go to `inspect eval`.

**Concurrency:**

- `panel.sh` runs every model of a tier in one Inspect process, so the slow
  models no longer add up one after another.
- `panel.sh` raises Inspect's subprocess and docker CLI limits to twice
  `MAX_SANDBOXES`, so no sample waits on them.
- Each sandbox creates its own Docker network, and Docker's default address
  pools hold about 31, so `MAX_SANDBOXES` defaults to 14. Past the pools,
  sandbox starts fail with "all predefined address pools have been fully
  subnetted" and take the model's whole run with them (#111).
- CI gives the daemon /24 pools out of `10.200.0.0/16` (256 networks) and
  runs 8 sandboxes at once, Inspect's own default for the runner's 4 vCPU.
- Past what the CPUs carry, samples wait on one another, and the wait counts
  in their wall time: at 20 sandboxes the medians were ~314 s against ~70 s
  of working time.
- To do the same locally, add `"default-address-pools": [{"base":
  "10.200.0.0/16", "size": 24}]` to `/etc/docker/daemon.json` and restart
  Docker.

## Calibrating a new task

**Why.** A task has to be hard enough that the arms can differ on
correctness: one every model passes in both arms can't show codecite
helping. Getting it there means running it and adjusting it, and adjusting
it while watching codecite's arm could tune it until codecite wins. So
calibrate on the baseline arm only, then freeze the task before its first A/B
run (`docs/design.md`, Agent benchmark).

**How:**

1. **Add** `tasks/<id>/` with a new id, and prove it with its `check.sh` and
   `planted.sh`. Leave `frozen_at` out of its `task.json`.
2. **Run the baseline arm** on the quick panel:
   - in CI, dispatch the Evals workflow with `task: <id>` and `arms:
     baseline` (tier `quick`), plus `corpus: <size>` for a size-dial task,
     once per size;
   - or locally, `evals/inspect/prepare.sh <id>`, rebuild the image, then
     `TASK_ID=<id> ARMS=baseline evals/inspect/panel.sh quick`.

   Logs land in `inspect/logs/calibration/<id>/` (the
   `eval-logs-calibration-<id>` artifact in CI). The calibration table gives
   each model's pass rate, median turns, tokens and time, the pooled pass
   rate and whether the task is in band. It has no verdict and is never a
   pass.
3. **Check the band.** The task is in band when baseline passes 40–80% of
   runs pooled over the quick panel's models and no model passes every run.
   Too easy or too hard: adjust the prompt, project, hidden tests or checks
   and calibrate again. Never run the codecite arm while calibrating.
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

- **The sandbox image** holds pi, the task's project with its dependencies
  installed, identity-model's source at the task's pinned commit, and
  codecite with the `eval` corpus already indexed. A spec-question sample
  instead starts in an empty `/work/project` with the spec documents in
  `/opt/specs`.
- **The baseline arm** deletes codecite before the agent starts and runs pi
  with `--no-mcp`.
- **The codecite arm:**
  - runs `codecite mcp` through pi's built-in MCP support (`-e
    builtin:mcp`, with the server's exposure `direct`), so
    `mcp__codecite__search`, `mcp__codecite__read` and
    `mcp__codecite__requirements` sit in pi's tool list next to `grep` and
    `find`, with codecite's descriptions;
  - keeps codecite on `PATH` too;
  - gets a note in its prompt: the agent snippet from `docs/usage.md`,
    saying what the corpus indexes, then, for a corpus with specs, advice to
    list a spec's rules with `codecite requirements` before implementing
    what it governs, then which MCP tools mirror which commands.
  - Otherwise the arms are identical.
- **`used codecite`** in the scorecard counts, per arm, the runs with at
  least one call to codecite, read from the model calls in the Inspect log:
  a native tool call, or a `bash` call that runs `codecite`. Text that only
  names codecite doesn't count. A model whose codecite arm used it in fewer
  than half its usable runs gets the verdict `not measured`: the arms then
  differ by a tool the agent never touched.
- **Network.** The sandbox shares the IdP's network namespace and has no
  route to the internet. pi's model calls leave through Inspect's agent
  bridge, so Inspect records every call and its tokens, and the agent never
  holds a key. A spec question's sandbox has no network at all, not even an
  IdP's.
- **Hosts.** OpenRouter picks the host within the account's privacy
  settings (ZDR and its allowed providers); the panel pins none.
- **Scoring.** The hidden tests and checks reach the sandbox only after the
  agent exits. A sample passes when the hidden tests and every check pass.
  For a spec question, the expected answer and accepted sections reach it
  only then too, with `score.py`, which reads `/work/answer.txt`; the
  sample passes when both the answer and the section are right.
- **Failures:**

| What happened | Outcome | Scorecard column |
| --- | --- | --- |
| The agent runs past 600 s | Fails: what it left behind is scored, but the sample can't pass | `timeouts`, listed under the table with its model, arm and epoch and named in that model's verdict |
| The sandbox fails mid-run | Fails, the same way | `sandbox errors`, listed and named the same way |
| pi's output overflows Inspect's stream limit or fails to decode | The agent's failure | neither column |
| Hidden tests or checks hang | Fails | — |
| pi reports a provider error | Infrastructure: the sample errors and Inspect retries it (`--retry-on-error 2`) | errored samples are never scored |
