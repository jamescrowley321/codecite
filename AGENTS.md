# AGENTS.md

Guidance for AI coding agents working in this repository.

## What this is

codecite: a single Rust binary, run inside a repository, that indexes its code
and documents into one SQLite file per corpus and answers with ranked, cited
results over a CLI, which AI agents also use, and an MCP server. Read `docs/design.md` before any non-trivial change.

## Where things live

| What | Where |
| --- | --- |
| Why and what: goals, architecture, decisions | `docs/design.md` — living, edited in place |
| How to use it: the everyday guide | `docs/usage.md` — living, edited in place; keep it short |
| Every manifest field, command option, MCP tool and hook recipe | `docs/reference/` — one page per task, indexed by `docs/reference.md`; living, edited in place |
| Specs: section citations, `requirements`, `diff`, example corpora | `docs/specs.md` — living, edited in place |
| What each index is, what it costs and where it stops, for users | `docs/how-it-works.md` — living, edited in place |
| How codecite compares with other tools, verdict first | `docs/comparison.md` — generated: its blocks come from each experiment's `docs` command (`side-by-side`, `deltas`, `search-speed`); edit the generators, not the blocks |
| Where codecite is going, in what order and why | `docs/roadmap.md` — living, edited in place; progress stays in the milestones |
| The docs' examples, regenerated from real runs | `scripts/docs-examples/` (see its `README.md`) — run by hand, never in CI |
| Work and status | GitHub milestones and issues — the only place status lives |
| Design for one open question | `docs/superpowers/specs/YYYY-MM-DD-<topic>-design.md` |
| Steps for one issue | `docs/superpowers/plans/YYYY-MM-DD-<topic>.md` |
| A/B agent eval and retrieval benchmark | `evals/` (see `evals/README.md`) |
| Experiments and spikes, with their scripts and results | `experiments/<topic>/` — kept for re-running or scaling up |
| Autonomous loop over the open issues | `ralph/` (see `ralph/README.md`) |
| Working issues in Claude Code cloud sessions | `docs/cloud-sessions.md` |
| Documentation site, published to <https://jamescrowley321.github.io/codecite/> | `website/` — renders `README.md`, `docs/usage.md`, `docs/how-it-works.md`, `docs/comparison.md`, `docs/reference.md`, `docs/reference/*.md`, `docs/specs.md`, `docs/roadmap.md`, `docs/design.md`, `evals/README.md`, `evals/benchmarks.md` and `evals/agent-eval.md` in place, so edit those files, never a copy |

Specs and plans are committed with the PR that implements them and frozen once
it merges. Do not go back and update them; update `docs/design.md` instead.

## Planning

Pick the flow by size, using the superpowers skills:

- **Small fix:** issue → branch → PR.
- **Normal work:** issue → `superpowers:writing-plans` → execute.
- **Open design question:** `superpowers:brainstorming` → spec → plan → execute.

Rules:

- No status words (pending, done, blocked) in any doc. Status is the issue's
  state and its milestone.
- No private ID schemes (FR-1, T12, EPIC-3). Refer to issues by number (`#12`)
  and milestones by name.
- The code wins over the docs. When they disagree, fix the doc in the same PR.
- No vendored methodology. Skills come from installed plugins; this repo holds
  only what they produce.

## Git

- Work on a `<type>/<short-description>` branch in its own worktree under
  `~/repos/codecite-worktrees/`. The primary checkout at `~/repos/codecite`
  stays on a clean `main`. A Claude Code cloud session works on its own
  branch in its own checkout instead.
- Never force-push. James and other sessions push to the same branches; fetch
  before you push.
- Conventional commits. Every change lands through a squash-merged PR; the PR
  title becomes the commit.
- `main` is protected: a PR merges only when it is up to date with `main` and
  the CI and security gates pass (`fmt`, `clippy`, `test`, `deny`, `zizmor`,
  `gitleaks`, `dependency-review`, CodeQL, OSV-Scanner). Renaming a gate's job
  means renaming its required check in oss-admin in step. A PR that changes
  only `docs/` (except `docs/usage.md`, which tests read), root Markdown or
  `ralph/*.md` skips the Rust, eval, benchmark
  and CodeQL work (`scripts/ci-docs-only.sh`); those checks report as passed.
  James can also admin-merge past pending checks.

## Rules for every artifact

- Name no client or outside project in commits, PRs, issues or docs. The
  public corpora codecite indexes are fine; anything else is "another project".
- Every PR body has an AI provenance section naming the harness and the model,
  and the box `- [x] A human has reviewed this change and is accountable for
  it`, ticked. James has delegated the tick for agent PRs; the Policy lens
  blocks without it.

## Working an issue end to end

This is how an agent, local or in a Claude Code cloud session, takes one
issue from open to a reviewed PR. Ralph (`ralph/`) runs the same steps in a
loop.

1. **Pick.** Take the issue James names, or else the next open issue in the
   earliest open milestone. A cloud session takes only an issue labelled
   `cloud-ready`, as `scripts/cloud-launch.sh` checks. Read it and
   `docs/design.md`.
2. **Plan.** Follow Planning above. If the superpowers skills aren't
   installed, as in a cloud session, write the plan by hand in
   `docs/superpowers/plans/` and commit it with the PR.
3. **Build test-first.** Before every push, run what CI runs:
   `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D
   warnings` and `cargo test --workspace --locked`.
4. **Open the PR against `main`**, never stacked. Only the ralph loop stacks its PRs (`ralph/README.md`). Use a conventional title and put `Closes #<n>`, the issue's
   acceptance criteria and the provenance section in the body.
5. **Read the feedback.** CI and the blind peer review come back on the PR.
   `claude.yml` runs the review when the PR opens and posts one comment,
   "Blind peer review — PR #<n>", with a table per lens and a `Verdict:` line
   (PASS or BLOCK). Fix every MUST FIX at its cause, test-first. Lenses see
   only diff hunks, so before fixing a "missing" line read the whole file; for
   a false positive, reply on the PR saying why. Fix every SHOULD FIX and
   actionable NITPICK (an Acceptance Criteria NITPICK that only restates a
   pass needs nothing). After pushing fixes, comment `@claude review this PR`
   to get a fresh review of the new head. After three review rounds, stop and
   summarise what's left in a PR comment.
6. **Report the benchmarks, then ask for an eval.** If the PR changes
   indexing, search, ranking or the CLI's output, the deterministic benchmarks
   come first: say in the PR what the `bench` job's retrieval benchmark
   (recall@10) and history benchmark (against git grep and the popular-files
   floor) report: the job's gate compares both with the committed baseline,
   lists the queries that flipped and fails on a loss beyond a paired sign
   test (`evals/benchmarks.md`, The bench gate). A smaller drop it lists still
   blocks the merge until it is fixed or James accepts it, and a `bench` job
   that fails to run counts as a drop. A PR that means to move a number
   commits the new baseline in the same diff. For speed, run
   `uv run search-speed compare` in `experiments/search-speed` with `main`'s
   binary as `--base` and the branch's as `--head`, and put its report in the
   PR; a line it calls slower counts as a drop. It times `codecite search`
   and `codecite def`. It gives no verdict on a line with under 30 pairs
   or one it had no budget left for, names those lines and exits 1; run it
   again with more rounds or more budget before reading the report as a pass. For codecite against `rg`, `git grep` and zoekt, run
   `uv run search-speed run` there (5 minutes; `--full` is 30) and put its
   paired differences in the PR. Then add the `eval` label. The eval workflow runs the
   quick A/B eval, the gate run, once, on the gating panel (Claude Code on
   Haiku, Sonnet and Opus), and keeps its scorecard in one PR comment; to
   rerun it on a new head, take the label off and put it back. At most
   `EVALS_DAILY_MAX` runs (default 6) start in any 24 hours. OpenRouter bills
   per token and runs only on a dispatch with `openrouter: true`, never on a
   PR's label (`evals/agent-eval.md`, Spend limits). A quick loss is rerun at the
   full tier's epochs (10 by default) before it blocks (the workflow
   dispatched with `tier: full` on the losing task), so say so on the PR.
   Tokens are reported and never decide the verdict.
7. **Stop there.** James merges. Don't merge your own PR.

## Repository settings

GitHub settings for this repo are managed in Terraform in the private
`oss-admin` repo (`terraform/codecite`). Change them there, not in the GitHub UI.
