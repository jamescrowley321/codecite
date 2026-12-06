# Hybrid BM25 + embedding retrieval on the history benchmark

Does a local embedding ranking, fused with codecite's BM25 ranking by
reciprocal rank fusion (RRF), raise Recall@10 on the history benchmark's 206
queries (`evals/history/`, five repositories)? Refs #95.

## Results

Recall@10, file level, scored as `codecite-bench` scores codecite. `bm25` is
`codecite search` as it ships; `dense` is the embeddings alone; `w` is the
dense weight in RRF with k = 60. One k and one w apply to every repository.

**bge-small-en-v1.5** (33M parameters, ONNX on the CPU):

| Repository | n | bm25 | w 0.1 | w 0.25 | w 0.5 | w 1 | w 2 | dense |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| blind-peer-review | 36 | 0.89 | 0.89 | 0.92 | 0.89 | 0.89 | 0.78 | 0.58 |
| codecite | 44 | 0.57 | 0.57 | 0.57 | 0.61 | 0.61 | 0.59 | 0.57 |
| identity-model | 48 | 0.77 | 0.81 | 0.83 | 0.83 | 0.83 | 0.85 | 0.85 |
| identity-stack | 46 | 0.67 | 0.65 | 0.70 | 0.74 | 0.74 | 0.74 | 0.63 |
| terraform-provider-descope | 32 | 0.84 | 0.84 | 0.84 | 0.84 | 0.84 | 0.91 | 0.81 |
| **pooled** | 206 | 0.74 | 0.74 | 0.76 | **0.78** | **0.78** | 0.77 | 0.69 |

**potion-retrieval-32M** (model2vec, static):

| Repository | n | bm25 | w 0.1 | w 0.25 | w 0.5 | w 1 | w 2 | dense |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| blind-peer-review | 36 | 0.89 | 0.89 | 0.92 | 0.86 | 0.78 | 0.75 | 0.78 |
| codecite | 44 | 0.57 | 0.61 | 0.59 | 0.59 | 0.55 | 0.50 | 0.52 |
| identity-model | 48 | 0.77 | 0.81 | 0.81 | 0.83 | 0.81 | 0.69 | 0.54 |
| identity-stack | 46 | 0.67 | 0.67 | 0.67 | 0.70 | 0.72 | 0.78 | 0.67 |
| terraform-provider-descope | 32 | 0.84 | 0.84 | 0.84 | 0.84 | 0.84 | 0.78 | 0.72 |
| **pooled** | 206 | 0.74 | 0.76 | 0.76 | 0.76 | 0.73 | 0.69 | 0.64 |

**potion-base-8M** (model2vec, static): pooled 0.74 / 0.76 / 0.76 / 0.73 /
0.73 / 0.68 / 0.60 across the same columns; full table in
`results/table-potion-base-8M.md`.

Queries that BM25 missed and the hybrid found, against the reverse:

| Model | w 0.1 | w 0.25 | w 0.5 | w 1 | dense |
| --- | --- | --- | --- | --- | --- |
| bge-small-en-v1.5 | — | +6 / −1 | **+10 / −2** | +13 / −5 | +24 / −34 |
| potion-retrieval-32M | +5 / −1 | +8 / −4 | +10 / −6 | — | — |
| potion-base-8M | +4 / −0 | +6 / −2 | +6 / −8 | — | — |

- The `bm25` column reproduces CI's scorecard query for query (all 206 ranks
  match `evals/history/results/<repo>-codecite.json`).
- bge-small at w = 0.5 is the best hybrid: pooled +0.04, and no repository
  loses (blind-peer-review and terraform-provider-descope hold, the others
  gain 0.04 to 0.07). Its +10 / −2 is a two-sided sign-test p of about 0.04 on
  12 changed queries: a real but small signal on 206 queries.
- The static models add +0.02 pooled at most. At w = 0.1 neither loses on
  any repository (+4 / −0 and +5 / −1), but that weight only reorders BM25's
  own 50 chunks, since a dense-only chunk can't outscore BM25's 50th there;
  at the weights where dense results enter, some repository loses.
- Dense alone loses to BM25 for every model (0.60 to 0.69), though bge alone
  beats BM25 on identity-model (0.85 vs 0.77).
- jina-embeddings-v2-base-code was not scored: at about 730 s per 1k chunks
  on this machine (below), embedding the 21k chunks would take over four
  hours, and its cost alone rules it out for an index codecite builds in
  seconds.

## Cost and latency

On an Intel Core Ultra 9 185H (22 logical CPUs) that was shared with other
work throughout: load average 28 to 46. Transformer timings are inflated by
that contention; read them as an upper bound.

| Model | Dim | Embed, s per 1k chunks | All 21,078 chunks | Vectors f32 / int8 | Query embed, median (p90) | Vector scan, median (p90) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| potion-base-8M | 256 | 0.01 | 0.2 s | 21.6 / 5.4 MB | 0.17 (0.25) ms | 9 (17) ms |
| potion-retrieval-32M | 512 | 0.03 | 0.5 s | 43.2 / 10.8 MB | 0.16 (0.24) ms | 14 (22) ms |
| bge-small-en-v1.5 | 384 | 100–240 | 44 min | 32.4 / 8.1 MB | 93 (178) ms | 33 (53) ms |
| jina-v2-base-code | 768 | ~730 | not run | — | — | — |

- For scale: codecite indexes the same five corpora in about 5 s (0.24 s
  per 1k chunks), and the five corpus files total 34.2 MB. bge-small makes
  the index about 500 times slower; int8 vectors add about a quarter to the
  corpus file, f32 about the whole file again.
- Query latency adds to `codecite search`'s 6 to 18 ms median
  (`evals/history/results/scorecard.md`). bge's query embedding dominates.
  The vector scan here is numpy's brute force plus Python sorting on a
  loaded machine; a Rust scan over 10k int8 vectors is a few milliseconds.
- The bge figures are batch 64 over inputs cut to 2,000 characters (path,
  title and chunk text); `costprobe.py` on 300 of codecite's chunks
  gave 242 s per 1k at load 46; the full run gave 100 to 155 s per 1k per
  repository.

## Verdict

Hybrid retrieval helps, a little, and only with a transformer model.
bge-small-en-v1.5 fused at w = 0.5 lifts pooled Recall@10 from 0.74 to 0.78
with no repository losing, which meets the bar; the static models that cost
next to nothing gain 0.02 without a loss at w = 0.1, which is 4 or 5
queries and within noise. But the gain is 10
queries against 2 on 206, and it costs an index about 500 times slower (tens
of minutes for a 10k-chunk repository on a busy laptop) plus about 100 ms per
query. That is worth carrying forward as an opt-in, off by default, behind
content-hash caching (#257) so only changed chunks are ever re-embedded, and
it should be measured again on the retrieval benchmark and a larger history
set before it is built. It is not a case for turning vectors on by default.

## How it would land in Rust

Not built; a sketch for the issue that would follow.

- **Crate.** `ort` (ONNX Runtime) with `tokenizers`, which is what the
  `fastembed` crate wraps; or `candle` with its BERT model for a pure-Rust
  build with no native runtime to ship. Start with `ort` for speed, and
  compare `candle` if packaging the ONNX Runtime library is a problem.
  `fastembed` itself downloads models from Hugging Face by name, which #109
  rules out, so use the lower crates directly.
- **Model pinning (#109).** The model is a constant in codecite: its
  `model.onnx` and `tokenizer.json` URLs with their sha256. They are fetched
  once into `~/.cache/codecite/models/<sha256>/`, checked against the hash
  before every load, and never resolved by name or revision. Threads and
  batch size are capped, so peak memory is the model (about 130 MB f32,
  about 35 MB int8-quantized) plus one batch.
- **Storage (#257).** `embedding(chunk_sha256 BLOB, model TEXT, vector BLOB,
  PRIMARY KEY (chunk_sha256, model))`, keyed by the hash of the exact text
  embedded, so a rewritten document re-embeds only chunks whose text changed
  and a reindex embeds nothing new. int8 vectors. At this scale a brute-force
  scan over the corpus's vectors is enough; sqlite-vec waits until a corpus
  is too large to scan.
- **Ranking.** The ranking stays one ranking for every repository: BM25's
  final order (role weights and symbol boosts applied) for its top 50 chunks,
  the dense top 200, RRF with k = 60 and w = 0.5, then the existing
  first-per-file and limit. No weight per repository or language.
- **Switch.** A manifest field, off by default; `codecite index` reports the
  embedding time and chunks embedded so the cost stays visible.

## Re-running

    cargo build --release --locked -p codecite -p codecite-bench
    cd experiments/hybrid-embeddings
    uv run python hybrid.py index <scratch> <repo-root> <repo-root>/target/release
    uv run python hybrid.py embed <scratch> <model>
    uv run python hybrid.py score <scratch> <repo-root> <repo-root>/target/release <model>
    uv run python costprobe.py <scratch> <model> <repo> <n>

Models are `potion-base-8M`, `potion-retrieval-32M`, `bge-small-en-v1.5` and
`jina-v2-base-code` (`MODELS` in `hybrid.py`). Model files go to
`~/.cache/codecite/models/`, vectors and the BM25 result cache to
`<scratch>`; nothing large lands in the repository. Per-query ranks for
every arm are in `results/<model>-<repo>.json`, embedding costs in
`results/embed-<model>.json`, and each model's table in
`results/table-<model>.md`.
