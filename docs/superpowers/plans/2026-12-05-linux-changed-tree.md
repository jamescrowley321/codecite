# Linux question task on a changed tree: implementation plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Rework the `linux-questions` task (#378, PR #384) so it asks for facts that a recorded set of changes made different from the real kernel, scores the answer and its location, and reports how often a failure is the real kernel's answer.

**Architecture:** A stdlib-only module, `changed_tree.py`, applies `changes.toml` to the `git archive` of the pin and checks the result. `prepare.sh` stages the changed tree as the image's one commit. `repo_questions.py` judges a two-line answer (answer, then location) and labels each failure with a reason, including `from memory`. `report.py` adds a `from memory` column to the calibration table.

**Tech Stack:** Python 3.12+ (stdlib for `changed_tree.py`), Inspect AI, pytest, bash (`prepare.sh`).

**Spec:** `docs/superpowers/specs/2026-12-05-linux-changed-tree-design.md`

## Global Constraints

- Branch `feat/linux-questions-eval`, worktree `~/repos/codecite-worktrees/linux-questions`, PR #384 rewritten in place. Never force-push; fetch before pushing.
- Pin `7d0a66e4bb9081d75c82ec4957c50034cb0ea449`. The task id stays `linux-questions`.
- `changes.toml` and `questions.toml` are hidden data: nothing that builds the image copies them.
- Nothing the agent sees names the real pin. The codecite prompt's example citation loses the `7d0a66e4bb90` hash, and the prompt says only "the Linux kernel source": no version and no warning.
- About 30 questions over about 40 changes. Every one of the six kinds (`rename`, `value`, `errno`, `remove`, `move`, `twin`) is represented.
- Questions and labels are written from source alone, never from codecite or CodeGraph output.
- Failure reasons are checked in this order: `malformed`, `from memory`, `wrong answer`, `wrong location`. The `from memory` share is counted over failed runs.
- At most three calibration rounds. If the task is still out of band after the third, stop and report to James.
- Before every push: `cd evals && uv run --locked pytest`. The Rust gates don't apply, because nothing under `crates/` changes.
- Conventional commits ending `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.

## Review Focus

1. **A rename that leaves a substring.** If `tcp_v4_connect` becomes `tcp_v4_open_active` but `tcp_v4_connect_init` stays, `grep tcp_v4_connect` still leads to the area. `check` fails on any **substring** occurrence of a renamed identifier, not only whole words, so the author renames related identifiers too (the `also` field) or picks another target. Test: `test_check_fails_on_a_leftover_substring`.
2. **An identifier in a file name.** A renamed identifier that is also part of a path, such as a file named after it, leaks through `find`. `check` scans paths as well as contents. Test: `test_check_fails_on_an_old_name_in_a_path`.
3. **Kernel files that aren't UTF-8, and symlinks.** The tree has Latin-1 files, binary blobs and symlinks. The engine works on bytes, never follows or writes through a symlink, and skips any file with a NUL byte. Tests: `test_rename_reaches_a_latin1_file` and `test_symlinks_are_left_alone`.
4. **Answers in ordinary forms.** `64` for `0x40`, `EOPNOTSUPP` for `-EOPNOTSUPP`, `` `Yes`. `` for `yes`, and a codecite citation carrying the changed tree's own commit hash are all accepted. Test: `test_judge_answer_forms`.
5. **An anchor that matches more than once or not at all.** An `edit` whose `find` occurs a number of times other than its `count` (default 1) stops the whole apply with the change id. It never applies the change partially. Test: `test_edit_anchor_must_match_count`.

---

### Task 1: The changed-tree engine

**Files:**
- Create: `evals/src/codecite_evals/changed_tree.py`
- Test: `evals/tests/test_changed_tree.py`

**Interfaces:**
- Produces:
  - `load(path: Path) -> list[dict]`: the `[[change]]` tables of a `changes.toml`, validated (unique `id`, a known `kind`, required fields).
  - `apply(changes: list[dict], tree: Path) -> None`: changes the tree in place, in declared order. It raises `ChangeError(f"{id}: …")` before writing anything for a change that can't apply.
  - `check(changes: list[dict], tree: Path) -> list[str]`: failures, empty when sound.
  - CLI: `python3 -I changed_tree.py apply|check <changes.toml> <tree>`, exiting 1 on failures. Stdlib only, with no `codecite_evals` imports, because `prepare.sh` runs it with the host's `python3`.

`changes.toml` format. Every change has `id`, `kind` and `questions` (the question ids it serves):

```toml
[[change]]            # rename: whole word, every file and path in the tree
id = "rename-tcp-connect"; kind = "rename"; questions = ["..."]
old = "tcp_v4_connect"; new = "tcp_v4_open_active"
also = [{ old = "tcp_v4_connect_init", new = "tcp_v4_open_active_init" }]

[[change]]            # value / errno / remove: exact-text edits
id = "value-syn-retries"; kind = "value"; questions = ["..."]
name = "TCP_SYN_RETRIES"; old = "6"; new = "5"
edits = [{ path = "include/net/tcp.h", find = "#define TCP_SYN_RETRIES\t 6", replace = "#define TCP_SYN_RETRIES\t 5" }]

[[change]]            # move: cut a block (begin line .. first end line after it), insert after an anchor
id = "move-x"; kind = "move"; questions = ["..."]
path = "a/b.c"; begin = "int x_fn(void)"; end = "}"; to = "a/c.c"; after = "#include \"b.h\"\n"
edits = []            # include and Makefile lines the move needs

[[change]]            # twin: copy a block, rename inside the copy, edit it, insert after the original
id = "twin-y"; kind = "twin"; questions = ["..."]
path = "a/b.c"; begin = "static int y(void)"; end = "}"
rename = { old = "y", new = "y_locked" }; edits = [{ find = "...", replace = "..." }]
```

For `value` and `errno`, `old` and `new` are the values. `remove` edits have an empty `replace`. Every `find` must occur exactly `count` times (default 1).

- [ ] **Step 1: Write the failing tests** in `test_changed_tree.py`, each on a tiny tree built in `tmp_path`:
  - `test_rename_reaches_every_file_and_comment`: `old` is gone from `.c`, `.h`, `Kconfig` and `Documentation/x.rst`, and `new` is in each.
  - `test_rename_refuses_a_new_name_already_in_the_tree`: raises `ChangeError` matching the change id, and leaves the tree unchanged.
  - `test_edit_anchor_must_match_count`: zero and two matches each raise, and the tree is unchanged.
  - `test_move_cuts_and_inserts`: the block is in `to` after the anchor and gone from `path`.
  - `test_twin_copies_renames_and_edits`: both definitions exist, and the copy has the new name and the edit.
  - `test_check_passes_a_sound_tree`: `check` returns `[]` after `apply`.
  - `test_check_fails_on_a_leftover_substring`: Review Focus 1.
  - `test_check_fails_on_an_old_name_in_a_path`: Review Focus 2.
  - `test_check_fails_when_a_value_comment_states_the_old_value`: a line holding both `name` and `old` as whole words fails.
  - `test_rename_reaches_a_latin1_file` and `test_symlinks_are_left_alone`: Review Focus 3.
  - `test_apply_is_deterministic`: applying twice to two copies gives identical bytes.
- [ ] **Step 2: Run** `cd evals && uv run --locked pytest tests/test_changed_tree.py -v`. Expected: FAIL (no module).
- [ ] **Step 3: Implement** `load`, `apply`, `check` and the CLI in `changed_tree.py`. Walk files sorted, skip symlinks and any file holding a NUL byte, and work on bytes. Rename all of a change's `old`→`new` pairs in one compiled pass, using the boundary `(?<![A-Za-z0-9_])old(?![A-Za-z0-9_])`. Validate every anchor of a change before writing any file.
- [ ] **Step 4: Run the tests.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(evals): apply and check a recorded set of changes to a source tree`.

### Task 2: The two-line judge, scorer and prompt

**Files:**
- Modify: `evals/src/codecite_evals/repo_questions.py` (`judge`, `location` scorer, `prompt`, `check_labels`, `main`, module docstring)
- Modify: `evals/tasks/linux-questions/prompt.md`, `evals/tasks/linux-questions/task.json` (add `"changes": "changes.toml"`)
- Test: `evals/tests/test_linux_questions.py`

**Interfaces:**
- Consumes: `changed_tree.load`, `changed_tree.apply` (Task 1).
- Produces:
  - `judge(question: dict, text: str | None, tree: str) -> tuple[bool, str, str | None, str | None]` returns (passed, reason, answer, location). The reason is one of `malformed: …`, `from memory`, `wrong answer`, `wrong location` or `correct`.
  - The scorer's `Score.metadata` gains `"kind": question["kind"]` and `"reason"`.
  - `check_labels(questions: list[dict], tree: Path) -> list[str]` now reads files from a directory, not a commit. It also fails a question whose `memory` matches one of its `answer` forms, and one whose `changes` name an unknown change id.
  - `main` archives the pin from `--repo` into a temp dir, applies the changes and runs `check` and `check_labels` on the result.

A question in `questions.toml` has `id`, `text`, `kind` (one of the six), `changes`, `answer` (a list of forms), `memory`, `accepted` (`{path, start, def, end}` in the changed tree), `name` (the identifier on the `def` line, in the changed tree) and `source`.

- [ ] **Step 1: Write the failing tests**, replacing `test_judge` and `test_check_labels`:
  - `test_judge` parametrised over a question with answer `["64"]`, memory `"128"` and the `READ` range. The two lines right → `correct`. Memory answer with the right location → `from memory`. Memory answer with a wrong location → `from memory`. `32` → `wrong answer`. Right answer at `fs/open.c:1` → `wrong location`. `None`, `""`, a single `location:` line, three lines, a repeated key and prose → reason starts with `malformed`.
  - `test_judge_answer_forms`: Review Focus 4, including `location: linux@0123456789ab:fs/read_write.c#L550-L581`.
  - `test_prompt_names_no_pin`: no sample input contains `7d0a66e4` or `6.18`, in either arm.
  - `test_check_labels` on a directory tree, with the existing cases, plus `memory` equal to an answer form → failure, and an unknown change id → failure.
- [ ] **Step 2: Run** `uv run --locked pytest tests/test_linux_questions.py -v`. Expected: FAIL.
- [ ] **Step 3: Implement.** The answer comparison follows `spec-questions/score.py`'s `clean`. Numbers compare by `int(x, 0)` value when both sides parse, and errno forms compare with the leading `-` removed. `prompt.md` asks for the two lines and says the answer is one word or value, with no units or explanation, as in `spec-questions/prompt.md`. The codecite addendum keeps "A codecite citation may go on the `location:` line as it is", without an example hash.
- [ ] **Step 4: Run the tests.** Expected: PASS (`test_samples_carry_the_question_but_not_the_answer` must still pass, and stop any `answer` or `memory` from reaching a sample).
- [ ] **Step 5: Commit** `feat(evals): judge a linux-questions answer and its location, and name a failure from memory`.

### Task 3: The `from memory` column

**Files:**
- Modify: `evals/src/codecite_evals/report.py` (`Run`, `scorecard`, `calibration`)
- Test: `evals/tests/test_report.py`

**Interfaces:**
- Consumes: `Score.metadata["kind"]` and `["reason"]` (Task 2).
- Produces: `Run.kind: str | None = None` and `Run.reason: str | None = None`. `calibration()` adds a `from memory` column, `n of m` over that model's failed runs, only when some run of the task has a `kind`. Below the pooled line it adds `From memory by kind: rename 2 of 5, value 4 of 6, …`, listing only the kinds that have failures.

- [ ] **Step 1: Write the failing tests:**
  - `test_calibration_from_memory_column`: built `Run`s with kinds and reasons give the column `3 of 4` and the by-kind line.
  - `test_calibration_without_kinds_is_unchanged`: the existing table's header and rows are byte-identical.
- [ ] **Step 2: Run** `uv run --locked pytest tests/test_report.py -v`. Expected: FAIL.
- [ ] **Step 3: Implement.** Read `kind` and `reason` from `score.metadata` where `Run` is built.
- [ ] **Step 4: Run the tests.** Expected: PASS.
- [ ] **Step 5: Commit** `feat(evals): report how often a calibration failure is the real kernel's answer`.

### Task 4: Stage the changed tree

**Files:**
- Modify: `evals/inspect/prepare.sh` (the `repo-questions` branch and its header comment)

**Interfaces:**
- Consumes: the `changed_tree.py` CLI (Task 1) and `task.json`'s `changes` (Task 2).

- [ ] **Step 1:** After `git archive … | tar -x`, when `task.json` has `changes`, run `python3 -I "$EVALS/src/codecite_evals/changed_tree.py" apply "$TASK/$CHANGES" "$HERE/build/project"`, then `check`. A failure from either exits 1 with `prepare:` and the CLI's message. The `changes.toml` and `questions.toml` never go under `build/`.
- [ ] **Step 2: Verify** with a one-change stub `changes.toml`. Run `LINUX_REPO=~/repos/linux evals/inspect/prepare.sh linux-questions`. Expected: `staged build/ …`; `grep -rw <old> evals/inspect/build/project` finds nothing; and `ls evals/inspect/build` shows no `changes.toml` or `questions.toml`.
- [ ] **Step 3: Commit** `feat(evals): stage linux-questions' changed tree`.

### Task 5: Write the changes and the questions

**Files:**
- Create: `evals/tasks/linux-questions/changes.toml`
- Rewrite: `evals/tasks/linux-questions/questions.toml` (header comment and every question)
- Test: `evals/tests/test_linux_questions.py`

**Interfaces:**
- Consumes: the formats from Tasks 1 and 2.

- [ ] **Step 1: Write the failing test** `test_question_set_shape`, which needs no Linux tree:
  - 28–32 questions;
  - every kind is used at least 3 times, except `move` at least 2;
  - every question's `changes` exist;
  - every change serves at least one question;
  - no `memory` is among its `answer` forms;
  - no question's `text` contains its `name`, its `memory` or any `rename` change's `new` identifier.

  Also write `test_every_question_scores_its_reference_and_memory`, the spec's `planted.py` proof done in pytest, because this task judges on the host, not with a `score.py` in the sandbox. For each real question:
  - `answer[0]` at `accepted[0]`'s `def` line → `correct`;
  - `memory` at the same location → `from memory`;
  - `answer[0]` at a path outside every range → `wrong location`.
- [ ] **Step 2: Run it.** Expected: FAIL.
- [ ] **Step 3: Author** about 40 changes and 30 questions, within the spec's rules (plausible, consistent, small, targeted). The retrieval benchmark's six cases and the `draws.json` definitions are starting points. Read each definition at the pin, decide the change, write the question from the changed source, and set `memory` from the real one.
- [ ] **Step 4: Run** `uv run --locked pytest tests/test_linux_questions.py -v` and `LINUX_REPO=~/repos/linux uv run --locked python -m codecite_evals.repo_questions`. Expected: PASS, and `30 questions: labels match the changed tree`.
- [ ] **Step 5: Commit** `feat(evals): ask linux-questions about a deliberately changed kernel`.

### Task 6: Calibrate and record

**Files:**
- Modify: `evals/tasks/linux-questions/README.md`
- Create: `evals/inspect/logs/calibration/linux-questions/scorecard.md` (replace)

- [ ] **Step 1:** Run `evals/inspect/prepare.sh linux-questions`, build the image, then run baseline calibration on the quick panel, detached under `systemd-run` with `ARMS=baseline` and at most 7 sandboxes, as for the first calibration.
- [ ] **Step 2:** Run `uv run --locked codecite-eval-report` on the logs. Record the pooled rate, the band and the `from memory` share in the scorecard and the README.
- [ ] **Step 3:** If out of band, adjust under the spec's calibration rules and repeat, for at most three rounds in all. Then stop and report the numbers to James.
- [ ] **Step 4:** Rewrite the README for the changed tree: what changes and why, the change kinds, how `--check` and the label check work, and the calibration rounds. Drop the location-only text.
- [ ] **Step 5: Commit** `docs(evals): record linux-questions' calibration on the changed tree`. Fetch, push, and update #384's body: what the task now measures, `Closes #378`, the AI provenance section with the ticked box, and a note that the benchmarks don't apply because indexing, search, ranking and CLI output are untouched.
