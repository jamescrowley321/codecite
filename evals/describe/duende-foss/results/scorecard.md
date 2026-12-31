# Describe benchmark

27 queries over 1 repository, each ranked to its top 10 distinct files. BM25 searches the corpus indexed without embeddings; hybrid fuses the dense ranking with BM25's on the corpus indexed with them; dense is the dense ranking alone.

Build: `codecite 0.1.0 (embeddings: bge-small-en-v1.5@5c38ec7)`, binary sha256 9c8a451ac979.

| Repository | Queries | BM25 R@10 | Dense R@10 | Hybrid R@10 | BM25 MRR | Dense MRR | Hybrid MRR |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| duende-foss | 27 | 0.48 | 0.30 | 0.48 | 0.14 | 0.11 | 0.21 |
| **pooled** | 27 | 0.48 | 0.30 | 0.48 | 0.14 | 0.11 | 0.21 |

Ship rule: FAIL: pooled hybrid Recall@10 0.48 does not beat BM25's 0.48; largest drop 0 queries (at most 2 allowed). The history and retrieval benchmarks must show no loss too; they are checked on their own.

## Comparators

Reported beside codecite, never gated. Plain BM25 ranks whole files (path and text, k1 0.9, b 0.4) and ran with this build; the committed tools ran by hand (`evals/comparators`), at their defaults, and are not rerun here.

| Repository | Queries | codecite BM25 | codecite hybrid | plain BM25 (files) | semble (committed) | zoekt (committed) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| duende-foss | 27 | 0.48 | 0.48 | 0.04 | - | - |
| **pooled** | 27 | 0.48 | 0.48 | 0.04 | - | - |

- semble: committed, 0.9.0 on 2026-12-12.
- zoekt: committed, zoekt v0.0.0-20261211025200-273b279f1963 on 2026-12-12.

## Index

| Repository | Chunks | Time | Size | With embeddings: time | Size | Size growth |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| duende-foss | 4653 | 0.6s | 28.4 MiB | 0.7s (re-index of a cached corpus) | 28.4 MiB | 1.0x |
