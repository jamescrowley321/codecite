# search-speed: a quick tier that compares two binaries (#460)

A `main` vs `vnext` comparison with `search-speed run` took about five hours on
2026-12-18. Per arm: 46 minutes waiting for a quiet machine, about 63 of untimed
overhead, 39 of timed calls; Linux alone took 85 minutes. The question a PR asks
is narrower: did this change make codecite faster or slower?

## Decisions

- **A new subcommand, `compare`, beside `run`.** `run` keeps measuring every tool;
  `compare` measures two codecite binaries. It reuses `bench`'s trees, questions,
  labels, command lines, eviction, timing and scoring, so the two can't drift.
- **Interleave, don't wait.** Each call runs with both binaries back to back. The
  order is drawn per call and flips every round. Pairs share the machine state, so
  no quiet wait is needed; the load at the start and end is recorded.
- **Paired statistics.** The change is the median head/base ratio over matched
  pairs; a two-sided exact sign test over the pairs decides faster or slower
  (p < 0.01 and at least 2%).
- **An index per binary**, stamped with the binary's sha256 and the commit, and
  reused only while both match.
- **Default scope:** warm on the five small repositories, Keycloak and Kubernetes;
  cold on the small ones; five timed rounds; a 900 s budget checked between
  (repository, state) steps.

## Steps

1. Tests first (`tests/test_compare.py`): plan, arm order, sign test, summary,
   flips, report, interleaved measuring, per-arm cold eviction, a failed call
   recorded not raised, the budget, writing results; CLI options in
   `tests/test_cli.py`.
2. `src/search_speed/compare.py` and the `compare` command in `cli.py`.
3. README section; AGENTS.md's speed step points at `compare`.
4. Run it for real on `main` vs `vnext` and give the wall time in the PR.
