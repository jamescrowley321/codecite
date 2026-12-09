# Agent channel A/B (experiment) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Measure how agents have to be told about codecite, and through what, before they use it: five channels on today's BM25 engine.

**Architecture:** One new eval arm, `agents-md`, writes a codecite section into the task repository's `AGENTS.md` and makes `CLAUDE.md` import it. A five-condition arm set runs it beside `baseline`, `codecite` (prompt note), `assist` (hook) and `plugin` on the replay tasks. Results are written up as an experiment.

**Tech Stack:** Python 3 with uv, Inspect AI, Docker sandboxes, `evals/inspect/panel.sh`.

**Spec:** `docs/superpowers/specs/2026-12-06-embedding-index-and-agent-channels-design.md` (track B). Approved as an experiment.

## Global Constraints

- No change to codecite itself; today's engine.
- Arms: `baseline`, `codecite`, `agents-md`, `assist`, `plugin`. The `agents-md` text is one fixed file in `evals/`, reviewed like a prompt: what codecite is, when it beats grep (plain-words questions, unknown names, large repositories), and the call order.
- Claude Code reads `CLAUDE.md`: the arm appends the section to `AGENTS.md` (creating it if absent) and makes sure `CLAUDE.md` contains `@AGENTS.md` (creating it, or adding the line once).
- Tasks: `replay-identity-model-908-v2`, `replay-identity-stack-449`, `replay-terraform-provider-descope-75-v2`, `replay-codecite-189-v2`. The changed-kernel subset is added only after #384 merges (not in this plan).
- Quick panel (Claude Code on Haiku, Sonnet, Opus), local runs detached with `systemd-run --user` and `-E PATH="$PATH"`, at most 7 sandboxes for offline-compose tasks. Report results first; no cost chatter.
- Name no client or outside project. Conventional commits ending `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Before pushing: `cd evals && uv run --locked pytest`.

## Review Focus

1. A task repository that already has an `AGENTS.md` or a `CLAUDE.md` (with or without `@AGENTS.md`): the section is appended once and the import added once, existing text untouched. Test in Task 1.
2. The `agents-md` arm under pi (not Claude Code): pi reads `AGENTS.md` natively; the arm must work there or refuse clearly, as `plugin` does. Test in Task 1.
3. The arm's write lands in the repository the agent works in, not the image's other paths, and before the agent starts. Test in Task 1.
4. A five-arm run's report: verdicts compare each arm with `baseline`, and "used tool" counts mean the right thing per arm (`assist` counts hook blocks added; `agents-md` counts codecite calls). Test in Task 2.
5. A rerun of one arm (`RETRY=1`) doesn't mix logs from different arm sets. Checked in Task 3's run.

---

### Task 1: The `agents-md` arm

**Files:**
- Create: `evals/agents-md/codecite.md` (the section)
- Modify: `evals/src/codecite_evals/config.py` (`ARMS`), `evals/src/codecite_evals/task.py` (stage the section), `evals/src/codecite_evals/claude_code.py` and `pi_command` in `task.py` if they branch on condition (the arm runs like `codecite`: binary on PATH, MCP available, no prompt note)
- Test: `evals/tests/test_agents_md.py`

**Interfaces:**
- Produces: `ARMS["channels"] = (("baseline","baseline"), ("codecite","codecite"), ("agents-md","agents-md"), ("assist","assist"), ("plugin","plugin"))`; `stage_agents_md(repo: str) -> list[str]` returns the shell commands that write the section and the import (pure, so it is testable without a sandbox), run by a solver before `coding_agent()`.

- [ ] **Step 1: Failing tests:** `the_section_is_appended_to_an_existing_agents_md_once`; `claude_md_is_created_with_the_import`; `an_existing_import_is_not_duplicated`; `the_prompt_has_no_codecite_note_in_the_agents_md_arm`; `the_channels_arm_set_has_five_conditions`; `pi_runs_or_refuses_the_agents_md_arm_clearly` (pi reads `AGENTS.md` itself, so it should run without the import). Run the commands from `stage_agents_md` in a temp dir with `bash` to assert the resulting files.
- [ ] **Step 2:** `cd evals && uv run --locked pytest tests/test_agents_md.py -v` → FAIL.
- [ ] **Step 3:** Write `evals/agents-md/codecite.md` (under 25 lines, in the voice of a repository's own instructions) and implement.
- [ ] **Step 4:** Whole suite passes.
- [ ] **Step 5:** Commit `feat(evals): add an agents-md arm that tells the agent about codecite in the repository's own instructions`.

### Task 2: Five-arm reporting

**Files:**
- Modify: `evals/src/codecite_evals/report.py`
- Test: `evals/tests/test_report.py`

**Interfaces:**
- Consumes: Task 1's arm names.

- [ ] **Step 1: Failing test:** `a_five_arm_scorecard_compares_each_arm_with_baseline` (fixture logs for the five arms; each non-baseline row has a `vs baseline` verdict; the `used tool` column counts hook blocks for `assist` and codecite calls for the others). If the report already does this for the three-arm `tools` set, the test passes at once: record that and skip Step 3.
- [ ] **Step 2:** FAIL (or pass, see above). **Step 3:** Implement. **Step 4:** Pass.
- [ ] **Step 5:** Commit `feat(evals): report a five-arm channel run against baseline`.

### Task 3: Run and write up

**Files:**
- Create: `experiments/agent-channels/README.md`, `experiments/agent-channels/run.sh`, `experiments/agent-channels/results/` (scorecards)

- [ ] **Step 1:** `run.sh` stages and runs each replay task with `ARMS=channels MAX_SANDBOXES=7 inspect/panel.sh quick`, detached via `systemd-run --user -E PATH="$PATH"`, and copies each scorecard into `results/`.
- [ ] **Step 2:** Run it. Expected: one scorecard per task with five rows per model, no sandbox errors (rerun sandbox errors with `RETRY=1`).
- [ ] **Step 3:** Any arm whose codecite use differs from `codecite`'s by more than 3 runs in 12 per model, or whose pass rate moves, is rerun at 5 epochs on the same tasks.
- [ ] **Step 4:** `README.md`: results first (per arm and model: share of runs using codecite, pass rate, median tokens and time), then what it means for which channel to rerun with embeddings, then how to re-run.
- [ ] **Step 5:** Commit `test(evals): measure five ways of telling agents about codecite`; push; open the PR against main (Refs the spec), with the results table, provenance section and ticked box, ending `🤖 Generated with [Claude Code](https://claude.com/claude-code)`. Stop; James merges.
