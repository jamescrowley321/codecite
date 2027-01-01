# Describe benchmark

## Results (provisional)

**Provisional until James has reviewed [`spot-check.md`](spot-check.md).** The
numbers below are the first run of the whole benchmark. Nothing was tuned
between runs.

Ship rule: ships (still opt-in) only when pooled hybrid Recall@10 beats BM25 on
this benchmark, no repository drops by more than 2 queries (0.05), and the
history and retrieval benchmarks show no loss.

### Describe: 200 queries, five repositories

Recall@10 and MRR over each query's top 10 distinct files. bge-small-en-v1.5,
CPU, RRF fusion of dense and BM25 (`codecite 0.0.1 (embeddings:
bge-small-en-v1.5@5c38ec7)`). Full scorecard and per-query outcomes:
[`results/`](results/).

| Repository | Queries | BM25 R@10 | Dense R@10 | Hybrid R@10 | BM25 MRR | Dense MRR | Hybrid MRR |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| blind-peer-review | 40 | 0.85 | 0.85 | 0.88 | 0.65 | 0.62 | 0.70 |
| codecite | 40 | 0.88 | 0.90 | 0.88 | 0.52 | 0.59 | 0.66 |
| identity-model | 40 | 0.85 | 0.80 | 0.90 | 0.41 | 0.41 | 0.59 |
| identity-stack | 40 | 0.70 | 0.80 | 0.80 | 0.49 | 0.52 | 0.60 |
| terraform-provider-descope | 40 | 0.55 | 0.65 | 0.55 | 0.31 | 0.35 | 0.35 |
| **pooled** | 200 | 0.77 | 0.80 | 0.80 | 0.48 | 0.50 | 0.58 |

Hybrid lifts pooled Recall@10 by 0.035 (153 to 160 hits, 7 queries of 200) and
pooled MRR by 0.10. The gain in Recall@10 is small and rests on identity-stack (+4 queries),
identity-model (+2) and blind-peer-review (+1); codecite and
terraform-provider-descope are unchanged. Dense alone beats BM25 on three
repositories and loses on identity-model.

### Duende: one C# repository, asked two ways

27 questions on [DuendeSoftware/foss](https://github.com/DuendeSoftware/foss),
each asked twice: here, naming nothing in the code, and in
[`../describe-terms/`](../describe-terms/), in the project's usual terms
("refresh token", "discovery document"), with the same answers. The pooled
figures above and in [`results/`](results/) leave it out; a run over
`evals/describe`, as in CI, pools all six repositories.

| Questions | Search | R@1 | R@10 | MRR |
| --- | --- | ---: | ---: | ---: |
| `describe/`: named nothing | BM25 | 0.04 | 0.48 | 0.14 |
| `describe/`: named nothing | Dense | 0.07 | 0.30 | 0.11 |
| `describe/`: named nothing | Hybrid | 0.07 | 0.48 | 0.21 |
| `describe-terms/`: usual terms | BM25 | 0.37 | 0.85 | 0.51 |
| `describe-terms/`: usual terms | Dense | 0.41 | 0.74 | 0.50 |
| `describe-terms/`: usual terms | Hybrid | 0.56 | 0.93 | 0.66 |

- **Wording decides most of it.** The same questions in the project's terms
  find their file in the top 10 far more often, under every kind of search.
- **Hybrid helps once the terms are there.** Without them it adds nothing to
  Recall@10.
- **The second set is an upper estimate.** It was reworded after the first
  set was scored, by an author who had read the code. The first set was
  committed before any search was run on it.
- Per-question outcomes: [`duende-foss/results/`](duende-foss/results/)
  and [`../describe-terms/results/`](../describe-terms/results/).

### Ship rule

| Clause | Result |
| --- | --- |
| Pooled hybrid R@10 beats BM25 | Pass: 0.80 against 0.77 |
| No repository drops by more than 2 queries | Pass: the largest drop is 0 queries |
| History benchmark shows no loss | Pass: Recall@10 is equal or higher on every repository (below) |
| Retrieval benchmark shows no loss | Pass on quality: Recall@10 is equal or higher in every class (below) |

Verdict: the four quality clauses pass, but the ship decision is open. Every
fresh CLI process that searches an embedded corpus takes about 250 to 275 ms,
against 6 to 13 ms for BM25: 20 to 40 times slower (below). Under `AGENTS.md` a
slowdown counts as a drop, and a drop blocks the merge until James accepts it.
That acceptance has not been given. Two facts bear on it: the index is opt-in,
and `codecite assist`'s p90 of 260 to 330 ms is under the spec's 500 ms
threshold. `experiments/search-speed`, the speed comparison `AGENTS.md` asks for,
was not run.

### Index time and size

Both indexes on a shared machine at load 8 to 15, so the embedding times
overstate an idle machine's. Embedding runs after the BM25 index is published;
"time" is the whole `codecite index` run.

| Repository | Chunks | BM25 time | BM25 size | With embeddings: time | Size | Growth |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| blind-peer-review | 1382 | 0.3 s | 3.2 MiB | 325.4 s | 3.9 MiB | 1.2x |
| codecite | 2233 | 0.5 s | 4.7 MiB | 399.9 s | 5.9 MiB | 1.3x |
| identity-model | 9910 | 1.3 s | 14.3 MiB | 1373.4 s | 19.8 MiB | 1.4x |
| identity-stack | 3723 | 0.6 s | 5.6 MiB | 415.1 s | 7.7 MiB | 1.4x |
| terraform-provider-descope | 3830 | 0.6 s | 4.8 MiB | 321.6 s | 6.9 MiB | 1.4x |

### History benchmark, without and with embeddings

Recall@10 of `codecite` ("all" class), from `evals/history/run.sh` and, for the
embedding arm, `HISTORY_EMBEDDINGS=1 evals/history/run.sh`. The `git grep` and
popular-files floors are unchanged by embeddings.
Scorecards: [`history-bm25-scorecard.md`](results/history-bm25-scorecard.md),
[`history-embeddings-scorecard.md`](results/history-embeddings-scorecard.md).

| Repository | Queries | BM25 R@1 | Hybrid R@1 | BM25 R@10 | Hybrid R@10 | BM25 MRR | Hybrid MRR |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| blind-peer-review | 36 | 0.36 | 0.36 | 0.89 | 0.92 | 0.50 | 0.52 |
| codecite | 44 | 0.25 | 0.27 | 0.57 | 0.61 | 0.33 | 0.39 |
| identity-model | 48 | 0.27 | 0.46 | 0.77 | 0.83 | 0.41 | 0.61 |
| identity-stack | 46 | 0.26 | 0.30 | 0.67 | 0.76 | 0.38 | 0.42 |
| terraform-provider-descope | 32 | 0.41 | 0.56 | 0.84 | 0.84 | 0.58 | 0.66 |

In the "all" class no repository loses at Recall@1, Recall@10 or MRR (some
single classes dip, for example blind-peer-review's history-title Recall@1,
0.34 to 0.31). The spike (#411) measured hybrid 0.78 against BM25 0.74 pooled on this
benchmark; per repository the gains here are 0.00 to 0.09 at Recall@10.

Cost per query in the same runs (median ms, 90th percentile in parentheses;
`codecite search` as an agent runs it, a fresh process per query):

| Repository | BM25 | With embeddings | `rg -l` |
| --- | ---: | ---: | ---: |
| blind-peer-review | 7.4 (10.9) | 266.0 (298.3) | 6.6 |
| codecite | 9.0 (17.8) | 273.9 (330.1) | 7.6 |
| identity-model | 12.8 (16.1) | 268.4 (293.0) | 10.1 |
| identity-stack | 7.9 (12.0) | 253.3 (283.3) | 8.9 |
| terraform-provider-descope | 6.1 (7.6) | 249.9 (260.0) | 7.6 |

Each embedded search process loads the model and embeds the query, which is
about 0.25 s. That is a slowdown of 20 to 40 times against BM25 on every
repository. Under `AGENTS.md` that is a speed drop, and it needs James's
acceptance; the ship-rule clauses name only quality, so they do not settle it.
The assist path's p90 of 260 to 330 ms is under the spec's 500 ms threshold.

### Retrieval benchmark, without and with embeddings

`identity-bench` (122 labelled queries), indexed from the manifest as CI does,
and again from a copy with `embeddings = true` added (now `retrieval =
"hybrid"`). Raw output:
[`retrieval-bm25.txt`](results/retrieval-bm25.txt),
[`retrieval-embeddings.txt`](results/retrieval-embeddings.txt).

| Class | Queries | BM25 R@10 | Hybrid R@10 | BM25 MRR | Hybrid MRR |
| --- | ---: | ---: | ---: | ---: | ---: |
| code-behaviour | 15 | 0.60 | 0.80 | 0.19 | 0.32 |
| code-symbol | 15 | 1.00 | 1.00 | 0.82 | 0.90 |
| code-usage | 15 | 0.87 | 1.00 | 0.46 | 0.70 |
| spec-keyword | 18 | 0.67 | 0.78 | 0.25 | 0.27 |
| spec-plain | 44 | 0.05 | 0.11 | 0.01 | 0.05 |
| spec-requirement | 15 | 0.53 | 0.60 | 0.23 | 0.41 |
| code | 45 | 0.82 | 0.93 | 0.49 | 0.64 |
| spec | 77 | 0.29 | 0.36 | 0.11 | 0.17 |
| **all** | 122 | 0.48 | 0.57 | 0.25 | 0.34 |

The index has 12491 chunks; BM25 indexed in 1.4 s, embeddings in 1433 s
(12076 chunks embedded) at load 11.

### Linux kernel subtree

The full kernel was not embedded: at the rate below it would take days. The
subtree is `fs/` and `include/linux/` of `~/repos/linux` at
`7d0a66e4bb9081d75c82ec4957c50034cb0ea449`, a sparse detached worktree
(5003 files), indexed as a work tree.

| | Chunks | BM25 time | BM25 size | With embeddings: time | Embedding time | Size |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| `fs/` + `include/linux/` | 111,908 | 20.4 s | 154.3 MiB | 15.0 s + embedding | 19,240.7 s (5.3 h) | 215.7 MiB (1.4x) |

111,151 chunks were embedded and 757 reused (identical text). That is 173
seconds per 1,000 chunks at load 19 to 25 on the shared machine; the
identity-model describe corpus ran at 139 s per 1,000 and the retrieval
corpus at 118 s per 1,000, at load 8 to 15.

Full tree, indexed with BM25 only (no embeddings): 91,064 files, 1,761,230
chunks, 361.1 s, 3.0 GiB (load 7). Extrapolating linearly, **not run**:

- Embedding time: 1,761,230 chunks at 118 to 173 s per 1,000, which is 58 to 85
  hours (2.4 to 3.5 days). The band is the subtree's rate and one mid-size corpus's, not a bound; the
  five describe corpora ran at 84 to 236 s per 1,000.
- Size: about 580 bytes of vectors per embedded chunk (the subtree's growth)
  gives about 3.9 GiB with embeddings, against 3.0 GiB without.

### Method and machine

- Binary: `cargo build --release --locked --features codecite/embeddings`. Model
  cache warm before every run, so no timing includes a download.
- Machine: 22 CPUs, shared with other work. Load average at the start of each
  run: describe 7.4, history without embeddings 8.8 (46 s), history with
  embeddings about 8 to 9 (2,515 s), retrieval with embeddings 9 to 11 (1,433
  s), kernel subtree about 14 and 19 to 25 while it ran. Timings are single
  runs, not minimums; the embedding times in particular are noisy.
- Describe: `codecite-bench --describe evals/describe`. Three arms per
  repository, each a corpus whose staged manifest sets `retrieval` to the
  arm's name, so the corpus records how search ranks it: `bm25` in its own
  empty data directory, `hybrid` in another, and `dense` that same corpus
  indexed again with `retrieval = "dense"`, which reuses every vector. These
  results were scored before `retrieval` replaced the `embeddings` field and
  a hidden dense-only switch; the code that ranks each arm is unchanged. The scores are
  single runs of deterministic code.
- History: `evals/history/run.sh`; the embedding arm sets `HISTORY_EMBEDDINGS=1`,
  which adds `retrieval = "hybrid"` (then `embeddings = true`) to the staged
  manifest (new in this change, so the frozen manifests stay untouched). Each arm's results were copied here and
  `evals/history/results/` left as it was.
- Retrieval: `codecite-bench` against `identity-bench`, with the manifest as it
  is and then a copy with `retrieval = "hybrid"` (then `embeddings = true`).
- A first describe run failed on `terraform-provider-descope` because a label
  `Makefile` was refused as an answer; `Answer::parse` now accepts a bare
  capitalised word as a root file, and that repository was rerun (same build).


## Regenerate the results

Each set of committed results has its own directory, so Duende stays out of
the pooled figures. Add `--embedded <dir>` to keep the vectors for a later run.

```sh
codecite-bench --describe evals/describe --repo blind-peer-review --repo codecite \
  --repo identity-model --repo identity-stack --repo terraform-provider-descope
codecite-bench --describe evals/describe --repo duende-foss \
  --results evals/describe/duende-foss/results
codecite-bench --describe evals/describe-terms
```

After a history manifest changes or is added, dispatch `describe-warm` on
`main`, or CI skips dense and hybrid.

## In CI

The `bench` job builds with `--features codecite/embeddings` and runs
`codecite-bench --describe evals/describe --embedded ~/.cache/codecite-describe
--cached-only`, then the same for
`evals/describe-terms`. Embedding the corpora takes hours, so the job never does:
it restores the pinned model and each repository's embedded corpus from an
Actions cache keyed by `scripts/describe-cache-key.sh` (the embedding crate,
the embed-text builder, the model libraries' locked versions and the history
manifests, so a change to how vectors are made misses rather than scoring
old vectors). On a miss it scores BM25 alone and the scorecard shows
dense and hybrid as skipped; on a hit it also runs the model's ignored tests
(`cargo test --release -p codecite-embed -- --ignored`). The `describe-warm`
workflow, dispatched by hand on `main`, builds the corpora with `--embedded`
and saves the cache. A re-index of a cached corpus reuses its vectors, so the
scorecard's embedding time there is not a full index's.

The scorecard's `## Comparators` table sets codecite's BM25 and hybrid arms
beside plain BM25 over whole files, scored with every run from the history
clones, and the zoekt and Semble reports committed in `comparators/`, run by
hand (`evals/benchmarks.md`, Comparators). None of them decides anything.

## The benchmark

Queries that describe a behaviour in plain words without naming it, so a
search has to match meaning, not identifiers. They are scored like the history
benchmark's.

- Format: the history benchmark's `queries.toml` (`[[query]]` with `id`,
  `class = "describe"`, `text`, `answers`), one directory per repo.
- Corpus and pinned commit: each repo's `evals/history/<repo>/manifest.toml`,
  reused as is, not copied (`duende-foss` has a manifest there and no history
  queries). The `corpus` line of a describe `queries.toml` is
  that manifest's `name`. Clones live in `~/.cache/codecite/history/<repo>`.
- Name check: `uv run python -m codecite_evals.describe check ~/.cache/codecite/history`
  reads every answer file at the pinned commit and exits non-zero, listing each
  query that names an identifier of its answers. Ignoring case, `_` and `-`, a
  query leaks when (i) one of its words (four letters or more) equals a whole
  definition name, a name after `def`, `fn`, `func`, `function`, `class`,
  `struct`, `enum`, `trait`, `interface`, `type`, `impl`, `const`, `let`, `var`,
  `resource`, `module`, `macro` or `package` (also inside Go `type (`, `const (`
  and `var (` groups) on a line that is not a comment, (ii) consecutive words
  join into a compound identifier (one with `_` or a case change, comments
  included) or a definition name, so "refresh token" leaks if `refresh_token` or
  `RefreshToken` is there, and "api key" or "SHA-256" leak the same way, whatever
  the length of the parts (the joined form must be four characters or more), or
  (iii) the query names a labelled file's stem, as one word of any length
  (`sso` for `sso.go`) or as joined words. A lone word that is only a part of a
  compound, a directory name, prose in a comment and the common function words
  (`what`, `does`, `into`, ...) are free. A missing answer file or clone also
  fails the check.
