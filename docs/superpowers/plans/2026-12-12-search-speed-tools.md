# search-speed: every code-search tool, scored, with natural-language questions (#427)

Issue #427, from gap 5 of the benchmark audit (`experiments/benchmark-audit/README.md`):
search-speed set an index against scanners only, never checked that a fast answer was right,
and asked only one-token questions. Builds on #441 (`experiments/side-by-side`), whose
adapters it reuses.

## Decisions

- **Shared adapters, not copied.** search-speed takes `experiments/side-by-side` as an editable
  uv path dependency and imports `side_by_side.tools` (adapters), `side_by_side.run`
  (`measured`, `capped`, `index_repo`, `exclude`, `versions`) and `side_by_side.questions`
  (the natural-language questions with their labels and keywords). side-by-side is not
  edited. Moving the module to a third package would touch #441's files for no gain: a path
  dependency gives both projects one copy today.
- **Only what side-by-side lacks is added**, in `src/search_speed/adapters.py`: `rg -n`,
  `git grep -n` and `codecite grep` (they print lines, not files), the hot request and reply
  parser per server, and `zoekt-webserver` as the third server (`src/search_speed/webserver.py`,
  its JSON API over one kept-alive HTTP connection, ready on `/readyz`).
- **Labels from git grep alone.** One-token answers are derived from the pinned commit with
  `git grep` and a per-language definition pattern (`src/search_speed/labels.py`), joined with
  fts-tuning's frozen answers; no timed tool decides what is right. Committed as
  `labels.json`; `validate` derives them again from each prepared tree and refuses a
  mismatch.
- **Natural-language questions are reused, not written**: five `evals/describe` questions per
  history repository (fixed seed) and every retrieval-generalization plain-English case on
  Keycloak and Linux, named by id in `questions.json`.
- **Failures.** codecite, `rg` and `git grep` failing still stops the run; any other tool's
  failure is recorded on its row, scored wrong and left out of its latency, as side-by-side
  does.
- **Docs.** The generator adds a "right, and how fast" table per kind of question, a cold /
  warm / hot table and an index-cost table, only when the results are scored, so the page
  stays as it is until the full run lands.

## Steps

1. Path dependency on side-by-side; lock with CI's uv (0.12.5).
2. `labels.py` with tests on each language's patterns and on a fixture repository;
   `search-speed label` writes `labels.json`.
3. `adapters.py`, `webserver.py`, with parser and fake-server tests.
4. `bench.py`: command lines from the adapters, prepare through `index_repo`, label checks
   in `validate`, scoring and CPU/RSS per call, cold eviction of each tool's index, hot
   servers with peak RSS, `--tool` subsets.
5. `results.py` and `docs.py`: share right, failures, index cost; old results render as
   before (`docs --check` passes on the committed page).
6. README and `docs/design.md`.
7. Smoke on one small repository only (a long measurement was running on the machine); the
   full run is launched later.
