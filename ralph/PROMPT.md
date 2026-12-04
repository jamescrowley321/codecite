Self-referential implementation loop for codecite. Execute ONE phase of ONE issue per iteration, then end. Fresh context each iteration: persist all state to files.

The word `CODECITE_QUEUE_EMPTY` ends the whole run, but only when it is the last non-empty line of your output, alone, with no tags, quotes or text around it and nothing after it. Write it only in the two cases below that call for it. Ending a phase needs no marker: finish your summary and stop.

## Context

Repo `jamescrowley321/codecite`: a Rust workspace (`crates/*`). Read `~/repos/codecite/AGENTS.md` and `~/repos/codecite/docs/design.md` before planning. The owner is learning Rust through this project: PRs explain the idioms they use.

## Paths (absolute only; phases `cd` into worktrees that get deleted)

- Primary checkout: `~/repos/codecite`. It stays clean on `main`, advanced only by `git pull --ff-only`. Loop-owned exceptions: `.claude/task-state.md` and `.claude/ralph-stack.md`.
- Task state: `~/repos/codecite/.claude/task-state.md`
- Stack ledger: `~/repos/codecite/.claude/ralph-stack.md`
- Phase files: `~/repos/codecite-worktrees/ralph-loop/ralph/phases/<phase>.md`
- Issue worktrees: `~/repos/codecite-worktrees/<branch with / replaced by ->`

## Queue

GitHub issues are the only queue and the only status. No status words in files.

1. Scope: the open issues listed in `ORDER`, in any milestone, taken in this order: `ORDER = 334 335 340 336 337 338 339 341 250 342 191 244 245 265 266 267`. Read each with `gh issue view <N> --json number,title,body,state,milestone,labels`. An issue not in `ORDER` is out of scope until the owner adds it here.
2. A candidate is an in-scope issue without the `blocked` label, not in the stack ledger and not in the parked list, whose every `Depends on #N` (from its body) is closed or in the ledger. Take the first candidate in `ORDER`. An issue that depends on a parked issue is never a candidate.
3. No candidate → end your output with `CODECITE_QUEUE_EMPTY` as its last line. There is no cap on the stack's depth.

## Stacked PRs

The loop never merges. The owner reviews and squash-merges from the bottom of the stack up. Each new issue branches from the tip of the stack: the last ledger row's branch, or `main` when the ledger is empty. Its PR targets that branch.

## Parking

The parked list `~/repos/codecite/.claude/ralph-parked.md` holds issues the loop set aside so the run can continue: `| issue | branch | reason |`. To park the current issue:

1. Comment the question or findings on the issue (`gh issue comment`), ending with "Parked by the ralph loop; the rest of the queue continues."
2. Commit any work in the worktree, then `git -C ~/repos/codecite worktree remove --force <worktree>`. The branch stays local and unpushed.
3. Append the row to the parked list (create it with its header row if missing). Delete the task state. End your response.

Park, don't block, for a design question the issue and `docs/design.md` cannot settle. Never park an issue whose PR is already open: by then it is in the ledger and its children build on it.

## Routing

Read the task state.

- **Does not exist** → read and execute `restack.md`. If it ends without blocking, pick the next issue (Queue), write the task state below, and execute `setup.md`.
- **phase is `blocked`** → do nothing; end your output with `CODECITE_QUEUE_EMPTY` as its last line. The owner answers `## Blocked` and resets the phase.
- **Any other phase** → read and execute ONLY that phase file.

Phase order: `setup → plan → implement → pr → ci → review → review-fix → complete`. review-fix loops back to `ci` for each re-review.

Task state for a new issue:
```
issue: <N>
title: <issue title>
branch: <type>/<short-description>
base_branch: <tip of stack, or main>
worktree: ~/repos/codecite-worktrees/<branch with / replaced by ->
phase: setup
```

## Review

The blind peer review runs in CI (`.github/workflows/claude.yml`) when a PR opens and on each `@claude review this PR` comment, and posts one `## Blind peer review` comment with the verdict. The loop waits for that comment on the head commit, answers every round in a PR comment, asks `@claude review this PR` after its fixes, and falls back to running the `blind-peer-review:check` skill locally when CI does not review. The plugin decides which lenses run: never name, add or drop lenses.

## Gates (mirror CI's Rust checks; run before every push)

`cargo fmt --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && cargo deny check`, plus `(cd evals && uv run --locked pytest)` when the change touches `evals/`. Never push a red gate.

## History benchmark (judges every change to indexing, search or ranking)

A change to indexing, search, ranking or the CLI's output is judged on the history benchmark (`evals/history/`, see `evals/README.md`). Before the PR, build release (`cargo build --release --locked -p codecite -p codecite-bench`) and run `evals/history/run.sh`; `run.sh` here exports `RG`. Commit `evals/history/results/` with the change. Compare each repository's pooled `all` rows for `codecite` with the committed `scorecard.md` on `origin/<base_branch>`: lower on Recall@1, Recall@10 or MRR on any repository is a loss. A loss → park the issue with both rows in the comment; never open its PR.

## Rules

- ONE issue per iteration's work. Never start a second issue.
- A long background job (a benchmark, a full index) is waited for inside the iteration: Bash calls of at most 10 minutes (`timeout: 600000`) each running an until-loop that sleeps 60 s between checks, for up to about 20 minutes in all (the iteration timeout is 30). End the iteration only if the job is still running after that. Never end an iteration right after a single "still running" check: each one costs an iteration, and the run stops at `max_iterations`.
- Follow `AGENTS.md`: conventional commits, `<type>/<short-description>` branches, no private ID schemes (refer to `#N`), the code wins over the docs, so fix any stale doc in the same PR.
- `git add <paths>`, never `git add .` or `-A`. Commit messages end with `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`.
- Never push to `main`, never merge, never force-push a branch that isn't in the ledger, never create or edit label definitions, never add the `eval` label or dispatch an eval (the agent evals are paused, #388; the benchmarks judge each change), and never change GitHub repo settings (those live in Terraform in oss-admin).
- A spec gap or decision the issue and `docs/design.md` cannot settle → park the issue (see Parking). Never guess at a design decision.
- Block (`phase: blocked`, the reason under `## Blocked`, end) only when the stack itself is in trouble: a restack conflict, a loop PR closed without merging, or CI that still fails after 3 fix attempts. A PR still at BLOCK after two re-reviews stays open in the stack with a comment for the owner; the run continues.
