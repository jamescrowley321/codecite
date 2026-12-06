# Change-frequency prior and Probe on the history benchmark

Two questions, asked on the history benchmark's 206 queries (`evals/history/`,
five repositories, each query a merged PR's title or issue, its answers the
files the PR changed):

1. Does a prior on how often a file changes lift codecite's ranking?
2. How does [Probe](https://github.com/probelabs/probe) (ripgrep plus
   tree-sitter plus BM25 at query time, no index) compare?

## Change-frequency prior

`sweep.py` copies each history corpus, scales every `document.role_weight` by

    prior(path) = ((1 + ln(1 + n)) / (1 + ln(1 + n_max))) ** alpha

where `n` is the commits that touched the path up to the corpus's pinned
commit (no later history), then scores it with `codecite-bench`. The prior is
at most 1, so the pre-cut's `MAX_ROLE_WEIGHT` bound still holds and the
spike ranks exactly as the feature would. At `alpha = 0` it reproduces CI's
scorecard.

Recall@10 (`results/table.md` has Recall@1 and MRR):

| Repository | 0 | 0.5 | 1 | 2 | 4 |
| --- | --- | --- | --- | --- | --- |
| blind-peer-review | **0.89** | 0.81 | 0.81 | 0.72 | 0.61 |
| codecite | 0.57 | 0.66 | **0.70** | 0.64 | 0.55 |
| identity-model | **0.77** | 0.65 | 0.60 | 0.50 | 0.31 |
| identity-stack | 0.67 | **0.70** | 0.65 | 0.61 | 0.52 |
| terraform-provider-descope | **0.84** | 0.81 | **0.84** | 0.69 | 0.59 |
| all five | **0.74** | 0.71 | 0.71 | 0.62 | 0.50 |
| all but codecite | **0.78** | 0.73 | 0.71 | — | — |

A global prior lifts only codecite's own repository, where a few hub files
(`AGENTS.md`, `ci.yml`, `main.rs`, `store.rs`) change in most PRs, and costs
the others, identity-model most. It is not worth shipping.

The popular-files floor that beats codecite on its own repository (0.86)
ranks files by how often the *other queries'* PRs changed them, which are
later than the pinned commit. Built from past commits only, as here, the
signal doesn't reach that.

Left to try: co-change, files that historically change with the top hits,
which depends on the query rather than on the repository.

## Probe

`probe.py` runs `probe search --max-results 10 --allow-tests -o json`
(probe-code 0.6.0) in each pinned tree, on the raw query text and on the
grep baseline's word list. It was stopped before it finished, so there is no
recall: an 8-word query took 1 to 2.5 minutes on a repository of about 200
files, and a 30-word issue body ran for over 10 minutes without answering.
codecite indexes each of these repositories in 0.4 to 1.6 s and answers in
milliseconds. For prose-length queries, searching at query time is not
viable.

## Re-running

    cargo build --release --locked -p codecite -p codecite-bench
    # index each history corpus into <scratch>/xdg as evals/history/run.sh does, then
    python3 -I sweep.py <scratch> <repo-root> target/release 0 0.5 1 2 4

Per-query outcomes are in `results/prior-<repo>-a<alpha>.json`.
