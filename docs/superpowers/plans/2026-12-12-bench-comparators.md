# Standing quality comparators on the history and describe benchmarks: plan (#423)

Depends on #441 (`experiments/side-by-side`), whose adapters and keyword rule
this reuses.

1. **Plain BM25 over files, in `codecite-bench`, test-first.** A new engine,
   `--bm25 <git dir> --commit <sha>`, beside `--grep` and `--popular`: every
   text blob of the commit is one document (its path and its text, split as
   FTS5's `unicode61` splits, lowercased), ranked by Okapi BM25 with
   Pyserini's defaults (k1 0.9, b 0.4), the baseline of SWE-bench. No
   chunking, role weights or name boost, so the gap to codecite is what those
   add. Tests: tokenising, a ranking on a tiny repository, binaries skipped.
2. **History.** `evals/history/run.sh` runs it after grep as
   `<repo>-bm25files.json`. The scorecard shows it, plus a pooled table per
   engine. The gate's code is untouched: it reads only `codecite`, `grep`
   and `popular`.
3. **Describe.** A `bm25files` comparator per repository from the history
   clone (`--clones`, default `$HISTORY_CLONES` or
   `~/.cache/codecite/history`, cloned when missing), and a Comparators
   table beside codecite's BM25 and hybrid. A comparator that can't run is
   noted, never fails the repository.
4. **Committed comparators.** A small uv project, `evals/comparators`, that
   imports `side_by_side` from `experiments/side-by-side` by path: its
   adapters, question loader, keywords, work-tree and call helpers. It runs
   one tool over one benchmark by hand and writes a codecite-bench-shaped
   report with the tool's version, the date, the pin and the queries file's
   sha256. History reports go to `evals/history/results/<repo>-<tool>.json`;
   describe reports to `evals/describe/comparators/`. Both scorecards show
   them as committed, with version and date, and flag one whose queries file
   changed since.
5. **CI.** Plain BM25 runs in the `bench` job with nothing new to install.
   zoekt and Semble run by hand: zoekt has no tagged release, so CI would
   build an untagged Go module tree on every PR for numbers that change only
   when the queries or the pins do.
6. **Run** zoekt and Semble on the five small repositories (nice 19, one at
   a time), commit the reports, and regenerate both scorecards.
7. **Docs.** `evals/README.md`: the comparators, how to rerun them, and that
   they never gate.
8. **Checks.** `cargo fmt --check`, clippy, `cargo test`; `uv run pytest &&
   uv run ruff check` in `evals/comparators`; `uv run pytest` in `evals`.
