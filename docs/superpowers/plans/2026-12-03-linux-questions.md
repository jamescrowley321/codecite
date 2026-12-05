# Linux question task: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A `linux-questions` eval task. Each sample asks one question about the Linux kernel at a pinned commit. The agent answers with the `path:line` of the definition, and the scorer checks it against a labelled line range.

**Architecture:** This is a new question-task kind, `repo-questions`. Prompts and scoring copy `spec-questions`. Staging copies replay tasks: `git archive` of a local clone into `/work/project`, with the `eval` corpus over that one commit. The image skips the CodeGraph index for this task, and the task refuses CodeGraph arms.

**Tech Stack:** Python 3.14 and Inspect AI (`evals/`), bash (`inspect/prepare.sh`), Docker (`inspect/Dockerfile`), stdlib-only scorer.

**Spec:** `docs/superpowers/specs/2026-12-03-linux-questions-design.md` (#378)

## Global Constraints

- Linux pin: `7d0a66e4bb9081d75c82ec4957c50034cb0ea449`. Local clone: `LINUX_REPO`, defaulting to `~/repos/linux`.
- Task id `linux-questions`, registered as `codecite_evals/linux_questions`.
- Answer file `/work/answer.txt`, exactly one non-blank line: `location: <path>:<line>`.
- Epochs `{"quick": 1, "full": 3}`.
- Sandbox: `config.COMPOSE_OFFLINE` (no network).
- Labels come from source alone, never from codecite or CodeGraph output. Questions never contain the definition's name.
- No `frozen_at` until calibration is done (`evals/README.md`, Calibrating a new task).
- CI's `eval-task` job runs `check.sh` without a Linux checkout, so `check.sh` must not need one.
- Before every push: `cd evals && uv run --locked pytest` passes. Also run cargo fmt, clippy and test (AGENTS.md), but only once #347's benchmark has finished.

## Review Focus

- An answer path given as `/work/project/fs/open.c` or `./fs/open.c` must score the same as `fs/open.c`. Task 1 tests this.
- A line on the definition's first or last line counts; one line outside the range fails. Task 1 tests this.
- `location: fs/open.c:1420:5` (with a column), or the path alone with no line, fails as malformed rather than crashing. Task 1 tests this.
- A question whose text contains the definition's identifier (or its parts joined by `_`) is refused by the set check. Task 2 tests this.
- `arms=tools` on this task must raise a clear error, not build a CodeGraph index of Linux (584 s, 9.7 GB peak RSS). Task 3 tests this.

---

### Task 1: The scorer

**Files:**
- Create: `evals/tasks/linux-questions/score.py`, `evals/tasks/linux-questions/planted.py`, `evals/tasks/linux-questions/check.sh`
- Test: `evals/tests/test_linux_questions.py`

**Interfaces:**
- Produces: `python3 -I score.py <expected.json> <answer file>`. `expected.json` is `{"accepted": [{"path": str, "start": int, "end": int}, ...]}`. It prints one JSON object `{"passed": bool, "reason": str, "location": str|None}`.

- [ ] **Step 1: Write the failing tests** in `tests/test_linux_questions.py`, running score.py as a subprocess the way `planted.py` in spec-questions does. With `accepted=[{"path":"fs/read_write.c","start":552,"end":570}]`, assert:
  - `test_exact_line_passes`: `location: fs/read_write.c:552` passes.
  - `test_range_edges`: lines 552 and 570 pass; 551 and 571 fail with reason `line outside the definition`.
  - `test_path_prefixes_stripped`: `/work/project/fs/read_write.c:560`, `./fs/read_write.c:560` and `` `fs/read_write.c:560` `` pass.
  - `test_wrong_path_fails`: `fs/open.c:560` fails with reason `wrong file`.
  - `test_malformed`: these fail with a reason starting `malformed`, never crashing: no file (reason `no answer file`), two lines, `location: fs/read_write.c`, `location: fs/read_write.c:552:5`, `answer: fs/read_write.c:552`, and prose.
  - `test_any_accepted_range`: with two accepted entries, a line in either passes.
- [ ] **Step 2:** Run `cd evals && uv run --locked pytest tests/test_linux_questions.py -q`. It must FAIL because score.py doesn't exist yet.
- [ ] **Step 3: Implement score.py** (stdlib only), with a module docstring like spec-questions' score.py. Clean values with the same `clean()` (whitespace, quotes, backticks, final full stop). Then strip a leading `/work/project/` or `./` from the path. Parse with `^(?P<path>[^:\s]+):(?P<line>[0-9]+)$`.
- [ ] **Step 4: Write `planted.py` and `check.sh`**, mirroring `tasks/spec-questions/`.
  - planted.py: for every question in `questions.toml`, the reference answer (`<first accepted path>:<its start>`) passes. Each of these fails: a wrong path, the line one past `end`, no file, and two lines.
  - check.sh: `exec python3 -I "$HERE/planted.py"`.
- [ ] **Step 5:** Run pytest again. It must PASS.
- [ ] **Step 6:** Commit with the message `feat(evals): score a linux-questions answer by file and line range (#378)`.

### Task 2: The questions and their set check

**Files:**
- Create: `evals/tasks/linux-questions/questions.toml`, `evals/tasks/linux-questions/README.md`, `evals/src/codecite_evals/repo_questions.py` (the set check, `python -m codecite_evals.repo_questions [--repo PATH]`)
- Test: `evals/tests/test_linux_questions.py` (add to it)

**Interfaces:**
- Produces:
  - `questions.toml`: `[[question]]` tables with `id`, `text`, `accepted` (a list of `{path, start, end}`), `name` (the definition's identifier, used only by the check, never sent to the sandbox) and `source` (`cases.json:<id>` or `draw:<seed>:<n>`).
  - `check_set(questions: list[dict]) -> list[str]`, the failures.
  - `check_against_tree(questions: list[dict], repo: Path, commit: str) -> list[str]`.

- [ ] **Step 1: Write the failing tests.**
  - `test_check_set_refuses_name_in_text`: a question whose text contains `vfs_read`, or `vfs read`, has a failure.
  - `test_check_set_minimums`: fewer than 24 questions fails; a duplicate id fails; `start > end` fails.
  - `test_check_against_tree`: on a temporary git repo with one C file, a label whose `start` line doesn't contain `name` fails, and one whose `start` line does passes.
- [ ] **Step 2:** Run pytest. It must FAIL.
- [ ] **Step 3: Implement `repo_questions.py`.**
  - `check_set` enforces:
    - at least 24 questions, with unique ids and every field present;
    - `1 <= start <= end` for every range;
    - text containing neither `name` nor `name` with `_` turned into spaces (case-insensitive);
    - no single top-level directory holding more than half the questions.
  - `check_against_tree` reads each file with `git -C repo show commit:path`. It requires `name` on line `start`, and `end` not past the file's end.
  - `main` runs both checks (the tree check only when `--repo` is given, defaulting to `$LINUX_REPO`). It prints one line per failure and exits non-zero if there is any.
- [ ] **Step 4:** Run pytest. It must PASS.
- [ ] **Step 5: Draw.** Run `python3 -I experiments/retrieval-generalization/sample.py ~/repos/linux linux --n 60 --seed 378 > /tmp/.../draws-378.json`, using the session scratchpad. Commit the draws as `evals/tasks/linux-questions/draws.json`, as the retrieval experiment does.
- [ ] **Step 6: Write the questions.**
  - From the existing cases, keep `linux-f255-linux-read-behaviour`, `linux-f255-linux-tcp-behaviour`, `linux-behaviour-0`, `linux-behaviour-3`, `linux-path-3` and `linux-f255-linux-rare-frozen`, each rewritten as a question an agent would ask. For `path`, say the directory in the question.
  - Add new questions from the draws, in draw order, until there are at least 30.
    - For each draw, read the definition in `~/repos/linux` at the pin, set `end` to its closing line, and write the question from its doc comment and body without naming it.
    - Reject, and record why in `README.md`: generated code, trivial wrappers (under 5 lines), `defs > 1` names the question can't tell apart, and macros.
  - Never run codecite or CodeGraph while writing.
- [ ] **Step 7: Verify.** Run `cd evals && LINUX_REPO=~/repos/linux uv run --locked python -m codecite_evals.repo_questions` and `bash tasks/linux-questions/check.sh`. Both must print no failures.
- [ ] **Step 8:** Commit with the message `feat(evals): label linux-questions from source at 7d0a66e (#378)`.

### Task 3: The Inspect task and the image

**Files:**
- Create: `evals/tasks/linux-questions/task.json`, `evals/tasks/linux-questions/prompt.md`
- Modify:
  - `evals/src/codecite_evals/repo_questions.py`: add the `@task`.
  - `evals/src/codecite_evals/_registry.py`.
  - `evals/inspect/prepare.sh`: a `repo-questions` branch.
  - `evals/inspect/Dockerfile`: one-commit project, plus `ARG CODEGRAPH_INDEX`.
- Test: `evals/tests/test_linux_questions.py`, `evals/tests/test_corpus_task.py` style for prepare (stub git).

**Interfaces:**
- Consumes: Task 1's `score.py` contract and Task 2's `questions.toml`.
- Produces:
  - `linux_questions(arms: str = "ab") -> Task`, with sample ids `<arm>:<question id>` and metadata `{"arm", "condition", "question"}`.
  - task.json, with keys:
    - `id`: `"linux-questions"`
    - `kind`: `"repo-questions"`
    - `repo`: `{"name": "linux", "commit": "7d0a66e4bb9081d75c82ec4957c50034cb0ea449", "env": "LINUX_REPO", "default": "~/repos/linux"}`
    - `prompt`: `"prompt.md"`
    - `questions`: `"questions.toml"`
    - `score`: `"score.py"`
    - `answer`: `"/work/answer.txt"`
    - `tree`: `"/work/project"`
    - `epochs`: `{"quick": 1, "full": 3}`

- [ ] **Step 1: Write the failing tests.**
  - `test_task_samples`: `linux_questions()` has 2 × N samples. Ids are `baseline:<id>` and `codecite:<id>`. No input contains `accepted` paths or `name`.
  - `test_codecite_note_only_in_codecite_arm`.
  - `test_tools_arms_refused`: `linux_questions(arms="tools")` raises `ValueError` mentioning codegraph.
  - `test_prepare_stages_repo_questions`: with a stub `LINUX_REPO` git repo, `prepare.sh linux-questions` writes:
    - `build/project` from the archive;
    - `build/corpus.toml` with one git source `url = "/work/project"` and `commit = "@COMMIT@"`;
    - `build/Dockerfile` with `ARG CODEGRAPH_INDEX=0` and `ARG ONE_COMMIT=1`.
- [ ] **Step 2:** Run pytest. It must FAIL.
- [ ] **Step 3: Implement.**
  - **The prompt**, in prompt.md: the Linux kernel source is in `{tree}`. Question: `{question}`. Find the definition that answers it and write exactly one line to `{answer_file}`: `location: <path>:<line>`, where `<path>` is relative to `{tree}` and `<line>` is a line of that definition. Don't use the network; stop once the file is written.
  - **The codecite note:** the `eval` corpus indexes `{tree}`. Use `codecite search eval "<query>"` and `codecite read eval "<citation>"`. A citation's path and line can go on the line as they are.
  - **The task, scorer and registry:** the `@task` mirrors `spec_task.spec_questions`, and refuses any arm with condition `codegraph`. The scorer mirrors `answer_and_section`, writing `{"accepted": ...}` to `/score/expected.json` after the agent exits. Register the task in `_registry.py`.
  - **prepare.sh:** add a `repo-questions` branch.
    - Archive `$LINUX_REPO` (the env named by `repo.env`, else `repo.default`, with `~` expanded) at `repo.commit` into `build/project`.
    - Write `corpus.toml` the way the replay branch does, without license.
    - Leave `warm.sh`, `documents.toml` and `specs.tsv` empty.
    - `sed` the Dockerfile's `ARG CODEGRAPH_INDEX=1` to `0` and `ARG ONE_COMMIT=0` to `1`.
  - **Dockerfile:**
    - Add `ARG ONE_COMMIT=0` and `ARG CODEGRAPH_INDEX=1`.
    - Make the project's `git init`/commit step run when `LANGUAGE != none` or `ONE_COMMIT = 1`, skipping `warm.sh` when it's empty.
    - Wrap the CodeGraph `init` loop in `if [ "$CODEGRAPH_INDEX" = 1 ]`. Keep the CodeGraph install itself, because task.py strips it per arm.
- [ ] **Step 4:** Run pytest (all of `evals/tests`). It must PASS.
- [ ] **Step 5: Smoke the image** (only after #347's benchmark has finished: the machine must be quiet).
  - Run `cargo build --release`, then `LINUX_REPO=~/repos/linux evals/inspect/prepare.sh linux-questions` and `docker compose -f evals/inspect/compose.yaml build`.
  - Record the build time and image size in the task's README.
  - Then run one baseline sample: `uv run --locked inspect eval codecite_evals/linux_questions -T arms=baseline --model claude-code/claude-haiku-5-5 --limit 1 --epochs 1`. It must be scored with no sandbox error.
- [ ] **Step 6:** Commit with the message `feat(evals): run linux-questions in the sandbox over a one-commit Linux tree (#378)`.

### Task 4: Docs, then calibrate

**Files:**
- Modify: `evals/README.md` (Tasks section, plus the `eval-task` note that the job is check.sh only), `.github/workflows/ci.yml` (add `linux-questions` to the `eval-task` matrix, so CI runs only its check.sh)

- [ ] **Step 1: Document** `linux-questions` in `evals/README.md`'s Tasks list: what it asks, the answer format, scoring, that it runs locally only (`LINUX_REPO`), and that CodeGraph arms are refused.
- [ ] **Step 2: Add the task to the `eval-task` matrix.** If the job's steps need identity-model for this task, gate them on the task kind, the way they're already gated.
- [ ] **Step 3:** Push, then open the PR against `main` with `Closes #378`, the acceptance criteria and the provenance section.
- [ ] **Step 4: Calibrate**, baseline only: `TASK_ID=linux-questions ARMS=baseline OPENROUTER=1 evals/inspect/panel.sh quick`. Post the calibration table on the PR.
  - In band (40–80% pooled, with no model passing every run): set `frozen_at` in the PR that runs the first A/B.
  - Out of band: draw harder questions (Task 2, Step 6) and calibrate again. Never run the codecite arm before freezing.
- [ ] **Step 5: First A/B**, after freezing: `TASK_ID=linux-questions OPENROUTER=1 evals/inspect/panel.sh full`. Post the scorecard on the PR, with the Ergo row called out.
