# evals

codecite only earns its place if an agent does better with it than without
it, so it is measured, not assumed (see
[Evaluation plan](../docs/design.md#evaluation-plan) in the design).

Two kinds of measurement keep it honest:

- **[Benchmarks](benchmarks.md):** deterministic, no model. CI runs them on
  every PR, and the bench gate fails a PR that loses recall.
- **[Agent eval](agent-eval.md):** the same coding agent does the same task
  with and without codecite, scored by hidden tests. It runs when a PR asks
  for it.

## What each one tells you

| Benchmark or eval | What it tells you | Where it runs | Gates |
| --- | --- | --- | --- |
| [Retrieval benchmark](benchmarks.md#retrieval-benchmark) (`retrieval/`) | Whether codecite still ranks the labelled answers to hand-written queries as well as the committed baseline | CI, every PR (`bench` job) | Yes: fails on a regression against `retrieval/baseline.json` |
| [History benchmark](benchmarks.md#history-benchmark) (`history/`) | Whether codecite finds the files a merged PR changed, from its title or issue, as well as before and better than `git grep` and the popular-files floor | CI, every PR (`bench` job) | Yes: fails on a regression against the committed results |
| [Describe benchmark](benchmarks.md#describe-benchmark) (`describe/`, `describe-terms/`) | How BM25, dense and hybrid search do on 227 queries that describe a behaviour without naming it, and on 27 of them asked in the project's usual terms | CI, every PR; dense and hybrid only when the embedding cache is warm | No |
| [Comparators](benchmarks.md#comparators) (`comparators/`) | Where codecite stands against plain BM25 over files, zoekt and Semble | BM25 in CI with every run; zoekt and Semble by hand, locally | No: reported only |
| [Assist latency](benchmarks.md#assist-latency) | Whether `codecite assist` is fast enough to run on every search | Locally, `experiments/assist-latency/` | No: a p95 guardrail of 150 ms |
| [A/B agent eval](agent-eval.md) (`inspect/`) | Whether an agent passes more often, or runs slower, with codecite than without it | The `eval` label on a PR (quick tier); a dispatch (full tier); locally | Advisory workflow; a quick loss is rerun at the full tier before it blocks |

## Reading the verdicts

- **The bench gate passes:** no comparison lost Recall@10 beyond a paired
  sign test, no repository newly loses to `git grep` or the popular-files
  floor, and no repository went missing. A smaller drop is still listed and counts as a
  drop for review. See [The bench gate](benchmarks.md#the-bench-gate).
- **The bench gate fails:** it names the queries that flipped. Either fix
  the loss, or, when the PR means to move a number, commit the new baseline
  in the same diff.
- **An A/B verdict per model** is one of:
  - **loss:** the pass-rate interval's upper bound is below 0, or the
    wall-time interval's lower bound is above +25%;
  - **no loss:** tokens reported, never gated;
  - **not measured:** the agent used codecite in under half its runs.

  See [The scorecard](agent-eval.md#the-scorecard).
