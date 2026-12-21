# search-speed: `run` finishes inside a time limit and no longer indexes (#489)

`search-speed run` took 5 h 45 min on 2026-12-20: 34 minutes indexing every tool,
a 3-minute quiet wait before each of eight repositories, and a 600 s budget per
tool, state and repository (Linux alone over 2.5 hours). It measured two things at
once, index cost and lookup speed. Lookup speed matters more for now, so the two
are split and the search run gets a hard limit.

## Decisions

- **Two commands.** `run` times lookups only. `prepare` stays the index
  benchmark and is unchanged apart from recording each tool's version.
- **A time limit, enforced.** `--time-limit` (default 1800 s) on a monotonic
  clock, injected in tests. The quiet check, index rebuilds, `validate` and
  `measure` all count.
- **Equal shares, recomputed.** Before each (repository, state) step, the time
  left, less a 15 s tail for the last writes, is divided equally among the steps
  still to run. Unused time rolls forward; repositories already run small to
  large.
- **A step ends when its share is spent**, wherever in a round. A call's timeout
  is the smaller of `--call-timeout` and the step's time left, and a call cut off
  by the step's end is dropped, not recorded as a failure.
- **A tool's share of a step** is twice an equal split among the step's tools,
  never above `--budget`. Strict tools (codecite, `rg`, `git grep`) are exempt;
  the step's end stops everyone.
- **One quiet check per run**, 30 s of quiet by default.
- **Cold has no untimed round.** Every cold call evicts first.
- **Caps, not promises:** 5 warm, 5 hot, 3 cold, 1 cold on Linux.
- **Honest results.** Metadata records, per repository and state, the cap, the
  rounds completed, the timed calls and where the step stopped. `summary.md`
  prints them; the docs generator states the limit and the range of rounds
  completed instead of a fixed count. Metadata without the new fields renders as
  before, so the committed results and `docs/comparison.md` are untouched.
- **Index reuse.** `run` rebuilds codecite's index only when the corpus is
  missing or a probe search fails naming its schema version; another tool's when
  the index is missing or the tool's version differs from the one recorded at
  build time. Rebuilds take at most half the time left; a tool that can't be
  built in that is skipped and named. A rebuild's cost goes to the run directory,
  not to `results/index.json`.
- **`run --index` is gone**: a full rebuild does not fit the limit. `prepare`
  does it.

## Steps

1. Tests first, with a fake clock and fake calls: the limit, the tool share, the
   step's end, the share rolling forward, a repository with no time left, hot
   servers under a step limit, index reuse and each reason to rebuild, the CLI's
   order and defaults, the summary and docs text for old and new metadata.
2. `bench.py`: `Limit`, `tool_share`, the step deadline in `measure_state`, the
   scheduler in `measure`, `ensure_indexes` with `codecite_fit` and `index_fit`.
3. `mcp.py`, `webserver.py`: a per-call timeout.
4. `results.py`, `docs.py`: steps in the metadata merge, the summary and the
   provenance sentence.
5. `cli.py`: `--time-limit`, the new defaults, `run` without `prepare`.
6. README: the two commands, the time limit, index reuse, Rerun.
