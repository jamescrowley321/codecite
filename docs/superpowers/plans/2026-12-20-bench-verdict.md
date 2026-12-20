# CI bench and scorecard summaries lead with a verdict

Issue #479, spec item 7 of
`docs/superpowers/specs/2026-12-18-docs-four-part-rebuild-design.md`.

**Goal:** the `bench` job's step summary and the eval scorecard open with a
verdict, worded like `docs/comparison.md`'s: what won, what lost, and whether
the gate passed. Numbers and gate logic stay as they are; only order and
wording change.

## Bench job

GitHub joins a job's step summaries in step order, and the gate runs last,
so a verdict can only come first if one step writes the whole summary.

1. **Tests first** (`crates/codecite-bench/src/gate.rs`, `tests/gate.rs`):
   a verdict for a retrieval win, a loss that fails, a loss that doesn't, a
   tie (no flips), a history repository against its baseline and both
   floors, and a summary with a benchmark's verdict missing, which must read
   as a failed gate.
2. **`Gate::verdict`**: one bullet per benchmark, `passed` or `failed`, with
   Recall@10 at head and at baseline (read from each report's `all`, the
   same number the tables print), the queries that flipped, and, for
   history, codecite against `git grep` and the popular-files floor per
   repository. Flips against a floor are named only when codecite loses to
   it, as the gate's table already does.
3. **`--compare … --verdict FILE`** writes that verdict as JSON beside the
   unchanged gate table. **`--summary DIR`** prints `## Verdict`, a headline
   (the gate passed only when both benchmarks wrote a passing verdict; a
   missing one reads "no result" and fails the headline), then every part
   `DIR/*.md` in name order.
4. **`ci.yml`**: each step writes its part to `$RUNNER_TEMP/summary/`
   instead of `$GITHUB_STEP_SUMMARY`; a last step, run always, writes the
   summary with `--summary`, or a failed verdict when the binary never built.

## Eval scorecard

5. **Tests first** (`evals/tests/test_report.py`): the scorecard starts with
   a verdict line per gating (Claude Code) model: no loss, a loss, an
   incomplete or unmeasured pair ("no verdict, not a pass"), and a gating
   model named with `--expect` that has no log.
6. **`report.scorecard`** collects each gated pair's verdict as `table`
   already computes it and prints them first; `panel.sh` passes the panel
   with `--expect`.

## Docs

7. `evals/README.md`: The bench gate and The scorecard say the summary
   leads with the verdict.

Run `cargo fmt --check`, clippy, `cargo test --workspace --locked` and
`uv run pytest` in `evals/` before pushing.
