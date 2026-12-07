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

Co-change, which depends on the query rather than the repository, is tried
below.

## Probe

`probe.py` runs `probe search -o json --max-results 50 --allow-tests` (probe-code
0.6.0) in each pinned tree, on the raw query text ("raw") and on the grep
baseline's word list ("words"). Like codecite, it is scored on the first 10
distinct files of a 50-result search. Recall@10 / Recall@1:

| Repository | n | codecite | grep | popular | Probe raw | Probe words | Probe p50 raw / words |
| --- | ---: | --- | --- | --- | --- | --- | --- |
| blind-peer-review | 36 | 0.89 / 0.36 | 0.61 / 0.11 | 0.44 / 0.25 | 0.17 / 0.03 | 0.19 / 0.03 | 1.4 / 1.4 s |
| codecite | 44 | 0.57 / 0.25 | 0.32 / 0.07 | 0.86 / 0.27 | 0.25 / 0.11 | 0.52 / 0.20 | 3.0 / 5.2 s |
| identity-model | 48 | 0.77 / 0.27 | 0.54 / 0.10 | 0.58 / 0.27 | 0.29 / 0.10 | 0.46 / 0.12 | 4.4 / 4.1 s |
| identity-stack | 46 | 0.67 / 0.26 | 0.41 / 0.04 | 0.46 / 0.00 | 0.33 / 0.13 | 0.46 / 0.09 | 2.6 / 4.2 s |
| terraform-provider-descope | 32 | 0.84 / 0.41 | 0.62 / 0.19 | 0.78 / 0.12 | 0.34 / 0.12 | 0.34 / 0.12 | 1.1 / 1.3 s |
| all five | 206 | **0.74** / 0.30 | 0.49 / 0.10 | 0.62 / 0.18 | 0.28 / 0.10 | 0.41 / 0.12 | |

- codecite leads Probe by 0.33 Recall@10 pooled, and on every repository.
- Probe answers in 1 to 5 s per query (ten runs in parallel on 22 cores);
  codecite answers in milliseconds after a 0.4 to 1.6 s index.
- Probe panics on a YAML file holding `—` (`src/language/yaml.rs:203`, "byte
  index is not a char boundary"), so 24 of blind-peer-review's 36 searches
  returned nothing. Its row there measures that bug, not its ranking.
- The word list does better than the raw text, and both do worse than the
  `git grep` baseline.

## Semble and Codanna

`others.py` runs [Semble](https://github.com/MinishLab/semble) 0.9.0
(`semble search --top-k 50`, over all files and over code only, its default)
and [Codanna](https://github.com/bartolli/codanna) 0.18.0
(`codanna mcp semantic_search_with_context limit:50`, which searches code
symbols only; its document search needs a separate collection). Each is
indexed once per tree first and scored as above. Recall@10:

| Repository | n | codecite | grep | popular | Probe words | Semble all | Semble code | Codanna |
| --- | ---: | --- | --- | --- | --- | --- | --- | --- |
| blind-peer-review | 36 | 0.89 | 0.61 | 0.44 | 0.19 | 0.83 | 0.47 | 0.28 |
| codecite | 44 | 0.57 | 0.32 | 0.86 | 0.52 | 0.48 | 0.48 | 0.43 |
| identity-model | 48 | 0.77 | 0.54 | 0.58 | 0.46 | 0.67 | 0.50 | 0.44 |
| identity-stack | 46 | 0.67 | 0.41 | 0.46 | 0.46 | 0.63 | 0.54 | 0.33 |
| terraform-provider-descope | 32 | 0.84 | 0.62 | 0.78 | 0.34 | 0.81 | 0.16 | 0.09 |
| all | 206 | **0.74** | 0.49 | 0.62 | 0.41 | 0.67 | 0.45 | 0.33 |
| queries with a code answer | 186 | **0.76** | 0.52 | 0.61 | 0.43 | 0.69 | 0.49 | 0.37 |

- Semble over all files is the closest: 0.07 behind codecite pooled and
  behind on every repository. Restricted to code, its default, it drops to
  0.45, so most of its strength here comes from reading docs with the code.
- Codanna trails even on queries with a code answer (0.37): its semantic
  search covers symbols, mostly through their doc comments.
- codecite and Semble overlap heavily. Of 206 queries both hit 126, codecite
  alone 26, Semble alone 12, neither 42. Fusing the two could reach at most
  0.80, so a hybrid has about 0.06 of headroom here.
- Per call, including process start, ten jobs in parallel on 22 cores:
  Semble about 2 s (1.5 to 7 s to index), Codanna about 1.1 s (3.6 to 36 s
  to index). codecite answers in milliseconds.

## Embedding fusion, Semble's way

`fusion.py` embeds every codecite chunk (path plus text) with Semble's static
model, `minishlab/blink-code-16M-int8` (model2vec), ranks chunks by cosine to
the query, and fuses that with `codecite search --limit 50` by Semble's rule:
`alpha * RRF(dense) + (1 - alpha) * RRF(codecite)`, k = 60. At `alpha = 0` it
reproduces codecite. Recall@10 / Recall@1 (`results/embedding-fusion/`):

| alpha | 0 (codecite) | 0.1 | 0.2 | 0.3 | 0.5 | 1 (dense only) |
| --- | --- | --- | --- | --- | --- | --- |
| all five (206) | 0.74 / 0.30 | 0.75 / 0.30 | **0.76** / 0.29 | 0.75 / 0.30 | 0.75 / 0.29 | 0.68 / 0.23 |
| all but codecite (162) | 0.78 / 0.31 | 0.79 / 0.31 | **0.80** / 0.30 | 0.78 / 0.31 | 0.77 / 0.31 | 0.72 / 0.24 |

- Fusion gains 0.02 Recall@10 at alpha 0.2, 4 queries of 206, with Recall@1
  flat. Small enough to be noise at this size.
- The static model alone scores 0.68, level with Semble itself (0.67).
- Embedding is cheap: 1,400 to 9,900 chunks in 0.03 to 0.8 s on the CPU,
  with a 16M-parameter model.

## Co-change

`cochange.py` counts, from history up to each pin, how often two files changed
in one commit (commits over 20 files skipped), and lifts the partners of
codecite's top 3 files. Two forms (`results/cochange/table.md`):

- **Re-rank**, partners scored `beta * RRF(hit) * P(partner | hit)`: never
  helps pooled (0.74 at beta 0, 0.73 at best) and costs Recall@1 at every
  beta (0.30 to 0.17 at beta 0.25), since a top hit's partners outrank it.
- **Tail**, codecite keeps its first N files and partners fill the rest:
  0.73 to 0.75 for N from 9 to 7, so within one or two queries of codecite.
  It lifts codecite's own repository (0.57 to 0.64) and costs identity-stack
  (0.67 to 0.63).

Neither is worth building on this benchmark.

## Re-running

Run every step from the repository root. `<scratch>` is any directory; the
history corpora go in `<scratch>/xdg`, and `<trees>` holds each repository
extracted at its pinned commit (`git archive <commit> | tar -x`).

    cargo build --release --locked -p codecite -p codecite-bench
    # keep the corpora that evals/history/run.sh would index and delete
    XDG_DATA_HOME=<scratch>/xdg target/release/codecite index history-<repo> --manifest <staged manifest.toml>
    python3 -I experiments/change-frequency-prior/sweep.py <scratch> . target/release 0 0.5 1 2 4

The staged manifest is the committed one without `use` and `license`, as
`run.sh` writes it. `sweep.py` reads the clones from `HISTORY_CLONES`
(default `~/.cache/codecite/history`), like `run.sh`.

Per-query outcomes are in `results/prior-<repo>-a<alpha>.json` and
`results/probe-<raw|clean>-<repo>.json`, `results/semble-<all|code>-<repo>.json` and
`results/codanna-<repo>.json`. Probe comes from npm `@probelabs/probe`:

    REPO=<repo> [CLEAN=1] python3 -I experiments/change-frequency-prior/probe.py <probe> evals/history <trees> <out.json> --allow-tests
    REPO=<repo> python3 -I experiments/change-frequency-prior/others.py <semble-all|semble-code|codanna> evals/history <trees> <out.json>

Codanna writes `.codanna/` into the tree it indexes, so give it its own copy.

    # Semble's uv tool env has model2vec and numpy
    $(uv tool dir)/semble/bin/python experiments/change-frequency-prior/fusion.py <scratch>/xdg target/release/codecite evals/history experiments/change-frequency-prior/results/embedding-fusion 0 0.1 0.2 0.3 0.5 1
    python3 -I experiments/change-frequency-prior/cochange.py experiments/change-frequency-prior/results/embedding-fusion evals/history experiments/change-frequency-prior/results/cochange 0 0.25 0.5 1 2 4
