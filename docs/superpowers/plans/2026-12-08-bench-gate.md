# Bench gate Implementation Plan

**Goal:** The CI `bench` job fails on a retrieval (Recall@10) or history-benchmark regression against a committed baseline (#390), listing the queries that flipped with a paired sign test and failing only on a loss beyond significance (#426).

**Architecture:** A `--compare BASELINE HEAD` mode in `codecite-bench` (`src/gate.rs`). It reads two `--json` reports (retrieval) or two history results directories, pairs outcomes by query id, counts Recall@10 hits won and lost, and computes the exact one-sided sign test over the flipped queries. A comparison fails when it loses more than it wins with p < 0.05. Retrieval: every query and each class. History, per repository: codecite against baseline, and codecite against `grep` and `popular` at head, failing only when the loss is new.

**Baseline:** committed, not a `main` artifact. `evals/retrieval/baseline.json` is new; the history baseline is the already-committed `evals/history/results/<repo>-<engine>.json`, copied aside before `run.sh` rewrites it. A PR that moves a number commits the new baseline in the same diff. The job uploads its reports as `bench-reports` for refreshing.

## Tasks

- [ ] Tests first: unit tests for the sign test, pairing, flips, per-class failure and Markdown; integration tests running the binary on retrieval reports and history directories (significant drop fails, one query passes, an updated baseline passes, a new loss to grep fails, a standing one doesn't, a missing repository fails).
- [ ] `src/gate.rs` and the `--compare` flag in `src/main.rs`.
- [ ] Regenerate the baseline on `main`'s code: `evals/retrieval/baseline.json` and `evals/history/results`.
- [ ] `.github/workflows/ci.yml`: write the retrieval JSON, copy the history baseline aside, a gate step after the describe benchmark (runs even if describe failed), upload the reports.
- [ ] Docs: `evals/README.md` (The bench gate), `docs/design.md`, `AGENTS.md` step 6.
- [ ] `bench` keeps its job name, so no required-check rename; making it required is an oss-admin change.
