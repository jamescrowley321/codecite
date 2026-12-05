# Linux question task: design

Issue: #378.

## Why

Every eval task today runs on small corpora: identity-model, identity-stack and
the identity spec documents. The retrieval benchmark
(`experiments/retrieval-generalization/`) shows that codecite's scale limits
appear only on Linux (1.37M chunks: behaviour search p50 561 ms, p95 957 ms;
answers in long chunks rank low). No agent has been measured on a repository
that size. James wants to know where codecite stands there, on Claude Code and
on the OpenRouter panel, Amazon Ergo especially.

## Goals

- An A/B task over the Linux kernel at `7d0a66e4bb9081d75c82ec4957c50034cb0ea449`
  (6.18), the pin the retrieval benchmark and #255 already use.
- It measures finding code in a huge tree: pass rate, tokens and time per arm,
  per model.
- It runs on the quick and full tiers, with `OPENROUTER=1`, through the usual
  `prepare.sh` and `panel.sh`.

## Non-goals

- Building, booting or testing the kernel. The task asks where code is, not
  how to change it.
- Running it in CI. The Linux tree and its index (about 2.5 GB) are run locally.
  CI runs only the task's unit tests, which need no Linux checkout.
- Gating codecite on it now. Like every new task, it is calibrated, then
  frozen, then A/B'd, and its verdict follows the existing rules.

## Anti-goals

- Questions tuned to codecite. Labels come from source alone, never from
  codecite's or CodeGraph's output (the retrieval benchmark's rule).
- Questions the model answers from memory. A file-and-line answer at a pinned
  revision can't be recalled; the agent has to look.

## Approach

Three were considered:

1. **A question task shaped like `spec-questions`** (chosen). One question per
   sample. The agent writes the path and line of the definition that answers
   it. No build, no network, one small scorer. It reuses the existing
   machinery for question tasks: questions kept out of the image, scored after
   the agent exits, one epoch per question on quick and three on full.
2. **A coding task on Linux** (change a driver, build it). Correctness would
   need a kernel build per sample: minutes of CPU and gigabytes per sandbox,
   too heavy for ≤14 concurrent sandboxes. Rejected.
3. **Replay tasks mined from Linux history.** The miner needs GitHub PRs with
   separate tests; Linux has neither. Rejected.

## Questions

- **Kept from the retrieval benchmark:** its non-exact Linux cases
  (`behaviour`, `path`, `term`) except the one whose query is the name itself,
  6 in all, each rewritten as an agent would ask it, and keeping its label.
- **New:** about 25 behaviour questions drawn with
  `experiments/retrieval-generalization/sample.py` at a new seed. Each draw is
  a definition in a non-test source file (`.c` or `.h`). Its question paraphrases what the
  definition does, from its doc comment and body, without naming it, written
  before any tool runs on the question. A person reads the line each label
  points at, and rejects draws that are generated code, test code, trivial
  wrappers, or names that also define elsewhere in a way the question can't
  tell apart.
- **No exact-name questions.** "Where is `vfs_read` defined" is one `rg`
  away in either arm and would mostly measure output size.
- Each question records `id`, `text`, `accepted` (one or more `path` plus
  `start`–`end` line ranges, each covering a whole definition), `source` (the
  case id or draw it came from), and the drawing seed.

## Answer and scoring

The answer file holds exactly one line:

    location: <path>:<line>

The path is relative to the tree's root. A sample passes when the path is
accepted and the line falls inside the accepted range. Comparison ignores
surrounding whitespace, quotes and backticks, and a leading `./` or the
tree's absolute prefix. A missing file, a second line or prose fails. A codecite
citation scores as its path and first line. The scorer reads the answer file
back after the agent exits and judges it on the host, so nothing left in the
sandbox decides it.

## The sandbox

- The tree is staged as `git archive` of the pin (no history) at
  `/work/project`, the same bytes in both arms.
- The codecite arm's image indexes it at build time with the `eval` corpus
  covering exactly that tree. The baseline arm strips codecite and its index,
  as every task does. Both arms have the shell, `grep` and `rg`.
- No network (`inspect/compose-offline.yaml`), as `spec-questions`.
- The agent's time limit stays the usual 600 s.

## Calibration and freezing

Baseline arm only, on the quick panel. The band (40–80% pooled, no model
passing every run) is the existing rule. If baseline passes everything, the
behaviour questions are too easy: draw harder ones (deeper in `drivers/`,
names that recur) and calibrate again. Freeze before the first A/B run.

## Left to the builder

- The prompt's exact wording, modelled on `spec-questions/prompt.md`.
- How `prepare.sh` stages a git tree that isn't identity-model (a
  `corpus.repo` with a local clone path, as replay tasks take
  `REPLAY_REPO`).
- The image build's disk and time on this host, measured and recorded in the
  task's README.
