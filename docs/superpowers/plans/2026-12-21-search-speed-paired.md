# search-speed: five tools, paired differences, correctness as its own pass (#496)

`experiments/search-speed` times 13 tools, compares pooled medians, runs in a
fixed order and scores answers inside the timing loop. This plan cuts it to a
fixed plan over five tools, with paired statistics and a separate score pass.

## Decisions

- **Five tools:** `codecite search`, `codecite def`, `rg -l`, `git grep -l`,
  zoekt, all from side-by-side's adapters. `rg -n`, `git grep -n`,
  `codecite grep` and the semantic and graph tools leave this harness.
- **Two fixed plans** in code, `QUICK` (300 s) and `FULL` (1800 s): a list of
  (repository, state, rounds). `run` takes `--full`, `--seed` and `--detach`
  and no other knob. The small repository is `codecite`.
- **The limit is a check.** One `Limit` on a monotonic clock. Each call's
  timeout is the smaller of 60 s and the time left. Passing the limit raises,
  naming the step, and nothing is written.
- **Rounds from measured cost.** A warm round costs about 0.6 s (codecite),
  2.4 s (Keycloak), 2.9 s (Kubernetes) and 10 s (Linux); a cold round about
  2 s, 9 s and 75 s on codecite, Keycloak and Linux. 16 warm, 8 server and 8
  cold rounds keep the 30-minute plan well inside its limit.
- **Order.** Each question runs through every tool back to back. The order is
  a Williams design over the four programs, labelled from a recorded seed,
  moved on by one sequence per question and per round; codecite's two
  commands share a place and take turns to go first. Every step has a
  multiple of 8 rounds, over which each program takes each position and
  follows each other program equally often on every question. A plain
  rotation balances position only.
- **`run` never indexes.** `check_ready` probes each repository's tree and
  indexes and stops with the `prepare` command.
- **Server state.** Renamed from hot. `codecite mcp` and `zoekt-webserver`
  only, compared with each other only. The MCP client stops its clock before
  parsing the reply, as the HTTP client does.
- **Paired statistics** in `paired.py`: a question's time is the median of its
  rounds; the difference is codecite minus the other tool per question; the
  report gives the median, a percentile bootstrap 95% interval over questions
  (10,000 resamples, fixed seed) and a verdict. An interval that spans zero is
  no difference. Under five questions there is no verdict.
- **Score pass** in `score.py`: one call per tool and question, `rg --sort
  path`, reciprocal rank of the first answer file over the whole list, files
  and bytes returned. Failures are counted apart. The headline is symbols and
  natural-language questions; rare and broad terms (labelled by `git grep`'s
  own output) and misses are shown apart. No time or date in its files.
- **Results** are one directory per plan (`results/quick`, `results/full`) and
  `results/score`, each written whole. No merging.
- **Failures** are recorded on the row and shown in every table. No tool is
  strict and none is skipped: a missing program stops the run.
- **Kept:** `prepare` (less version records), `label`, `validate` (all
  repositories), `compare` (now `codecite search` and `codecite def`), `docs`.

## Steps

1. `paired.py` and its tests; check it against the 2026-12-20 calls.
2. Cut `adapters.py` to the five tools; add the score command and server
   requests. Align `mcp.py`'s timing with `webserver.py`'s.
3. Rewrite `bench.py`: plans, `Limit`, `check_ready`, `round_calls`,
   `measure_step`, `run_plan`. Delete shares, budgets, index fit and rebuild,
   the quiet wait and `quiet.py`.
4. Rewrite `results.py` (one directory per run, summary tables), add
   `score.py`, rewrite `docs.py` and `cli.py`. Trim `compare.py` and
   `labels.py` to what is left.
5. Rewrite the tests beside each module.
6. Run `run`, `run --full` once, `score` twice (the outputs must match), then
   `docs`. Commit the results.
7. Update the README, `docs/comparison.md`'s introduction,
   `evals/benchmarks.md`, `AGENTS.md` and `docs/design.md`.
