# Side-by-side CLI comparison: plan (#440)

Design: `docs/superpowers/specs/2026-12-11-side-by-side-design.md`.

1. **Install the missing tools, user-local, pinned.** zoekt with
   `go install` (record the module version), Probe 0.6.0 with
   `cargo install --locked`, ck 0.8.1 (its release binary needs glibc 2.38,
   so run it against Homebrew's glibc if the system's is older). Record what
   fails and why.
2. **Adapters, test-first.** Capture each tool's output on one question at
   blind-peer-review's pin into `tests/samples/`; write a parser test per
   tool, then `tools.py` until they pass. Commands: text tools get the
   question, grep tools the keywords, `codecite def` symbols only; cap ten.
3. **Keyword rule, test-first.** Tests for symbols, code-like tokens,
   stemming, stop words, the cap of three; then `keywords.py`;
   `side-by-side keywords` writes `keywords.json`; a test checks it is
   current.
4. **Questions.** Load history, describe and the generic cases (scored, with
   an answer; not `path` or `no-result`), split generic into symbol and
   plain.
5. **Runner.** Trees at the pins, excludes for every tool's in-tree index,
   index once per tool (codecite last), round 0 scored with command, files
   and first lines kept, timed warm rounds shuffled with a fixed seed,
   quiet wait per repository, `--detach`. A failed install, index or call is
   recorded, never fatal.
6. **Scorecard, transcripts, docs.** R@1, R@10, MRR, listed, p50 files,
   p50 ms, p50 bytes, failures; codecite search against each tool; per
   repository. Transcripts by rule. `docs` splices a marked block into
   `docs/how-it-works.md`; tests on fixtures.
7. **Run.** Small repositories in full, committed. Large repositories
   detached; commit when done, or name the log in the PR.
8. **Docs.** Move the comparison up in `docs/how-it-works.md`: the new block
   first, cli-vs-rg's speed tables under it. Fix the README's comparison
   lines. README for the experiment with the rule and the rerun commands.
9. **Checks.** `uv run pytest && uv run ruff check` here; cli-vs-rg's own
   tests still pass with its block moved.
