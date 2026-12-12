# Side-by-side: the same question to every code-search tool

## Intent

codecite's docs and comparisons mostly set it against `rg`. On speed,
cli-vs-rg times it against `rg`, `git grep` and CodeGraph, but never checks
that the fast answer is the right one. On quality, CI compares it with a
word-count `git grep` ranking and a popular-files floor, and the tools an
agent could install instead (Probe, Semble, Codanna) ran once, in #410. The
benchmark audit (#421, `experiments/benchmark-audit/README.md`) ranks these
gaps first and second.

The answer here is a side-by-side run: the same labelled question goes to
several real code-search tools as plain CLI calls, each is scored on
whether it found the answer, and its time and output size sit beside the
score. Two products come out of it: a scorecard, the numbers that decide
things, and a few transcripts, one question with each tool's exact command
and the first lines it printed, for the docs.

## Goals

- Score codecite, `rg -l`, `git grep -l`, zoekt, CodeGraph, Semble, Codanna,
  Probe and ck on the questions other benchmarks already froze:
  `evals/history/` (206), `evals/describe/` (200) and
  `experiments/retrieval-generalization/` (its scored cases on Linux,
  Keycloak, Django, ripgrep and Excalidraw). No new labels.
- Each tool through its own CLI, at the repository root, at its defaults,
  capped at ten results where it has a cap, the way an agent shelling out
  would call it.
- Recall@1, Recall@10 and MRR at file level, p50 warm ms, p50 output bytes
  and failures, per tool per question set.
- Grep-like tools get keywords picked by one written rule, committed for
  review, so the comparison with `rg` is the comparison with an agent's grep
  and not with a strawman.
- Adapters (command line and output parser per tool) in one importable
  module that #427 and #423 reuse.
- `docs/how-it-works.md` leads its comparison with this scorecard, with the
  cli-vs-rg speed tables as the supporting part, and shows where codecite
  loses.
- A tool that can't be installed, can't index or crashes is recorded and the
  run goes on.

## Non-goals

- Tuning codecite, or any tool, on these numbers.
- Cold-cache timing and MCP servers: cli-vs-rg measures those, and #427
  extends it.
- Line-level scoring: the adapters keep line ranges, scoring them is a
  later step (audit gap 6).
- A CI gate. This runs by hand; #423 brings the cheap engines into
  `codecite-bench` and CI.
- Writing labels, or LLM-chosen keywords.

## Approaches considered

1. **Extend cli-vs-rg** (#427). Add zoekt, a correctness check and
   natural-language questions to the speed harness. Cheapest change, but
   cli-vs-rg's questions are single tokens chosen for speed classes and
   carry no answers, so correctness would need new labels, and its cold
   and hot states multiply the run time of slow tools.
2. **A new harness on the labelled sets** (this one). Questions and answers
   come from the history, describe and generic sets; every tool is a CLI
   adapter; warm timing only. It answers "which tool finds the right file"
   directly and gives the docs transcripts.
3. **codecite-bench engines** (#423). Add plain BM25, zoekt and Semble as
   engines in the Rust bench beside `--grep` and `--popular`, so CI scores
   every ranking change against them. Best for regressions, worst for
   transcripts and for slow tools CI can't run.

James chose all three, in order: this harness first, since it measures the
gap that matters and produces the adapters the other two reuse; then #427
(cli-vs-rg imports the adapters for its zoekt and correctness work); then
#423 (codecite-bench engines for the cheap tools, with this harness's
results as the by-hand reference).

## Design

`experiments/side-by-side/`, a uv + Click project like cli-vs-rg, no shell
wrappers.

- `tools.py`: one adapter per tool. `argv(query, ctx)` gives the command or
  `None` when the tool doesn't take the question; `parse(stdout, tree)`
  gives `Hit(path, start, end)` best first; `index_argv`, `env`, `clean` and
  `writes` (what it leaves in the tree) cover the rest. No timing, scoring
  or question logic, so other harnesses can import it.
- `keywords.py`: the extraction rule (symbols give their parts; otherwise
  code-like tokens first, then the longest content words, stemmed to a
  prefix; at most three). `keywords.json` is its committed output, and a
  test fails when they drift.
- `questions.py`: loads the three sets and the committed keywords.
- `run.py`: private work trees at each pin under the run directory, every
  tool's index built once (time recorded), then a scored round 0 that keeps
  each call's command, files and first lines, and timed warm rounds. The
  quiet-machine wait comes from cli-vs-rg.
- `score.py`, `transcripts.py`, `docs.py`: the scorecard, the transcripts
  (picked by a written rule: a symbol lookup, a plain-English question, the
  question where codecite loses to the most tools) and the generated block
  in `docs/how-it-works.md`.

Small repositories run in full and their results are committed. The large
run (Linux, Keycloak, Django, ripgrep, Excalidraw) goes detached with
`--detach`; its results are committed when it finishes.
