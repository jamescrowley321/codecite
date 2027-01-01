# Describe benchmark

27 queries over 1 repository, each ranked to its top 10 distinct files. BM25 searches the corpus indexed without embeddings; hybrid fuses the dense ranking with BM25's on the corpus indexed with them; dense is the dense ranking alone.

Build: `codecite 0.1.0 (embeddings: bge-small-en-v1.5@5c38ec7)`, binary sha256 9c8a451ac979.

| Repository | Queries | BM25 R@10 | Dense R@10 | Hybrid R@10 | BM25 MRR | Dense MRR | Hybrid MRR |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| duende-foss | 27 | 0.85 | 0.74 | 0.93 | 0.51 | 0.50 | 0.66 |
| **pooled** | 27 | 0.85 | 0.74 | 0.93 | 0.51 | 0.50 | 0.66 |

Ship rule: PASS: pooled hybrid Recall@10 0.93 beats BM25's 0.85; largest drop 0 queries (at most 2 allowed). The history and retrieval benchmarks must show no loss too; they are checked on their own.

## Comparators

Reported beside codecite, never gated. Plain BM25 ranks whole files (path and text, k1 0.9, b 0.4) and ran with this build; the committed tools ran by hand (`evals/comparators`), at their defaults, and are not rerun here.

| Repository | Queries | codecite BM25 | codecite hybrid | plain BM25 (files) |
| --- | ---: | ---: | ---: | ---: |
| duende-foss | 27 | 0.85 | 0.93 | 0.26 |
| **pooled** | 27 | 0.85 | 0.93 | 0.26 |

## Index

| Repository | Chunks | Time | Size | With embeddings: time | Size | Size growth |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| duende-foss | 4653 | 0.6s | 28.4 MiB | 0.5s (re-index of a cached corpus) | 28.4 MiB | 1.0x |
