# Describe benchmark

200 queries over 5 repositories, each ranked to its top 10 distinct files. BM25 searches the corpus indexed without embeddings; hybrid fuses the dense ranking with BM25's on the corpus indexed with them; dense is the dense ranking alone.

Build: `codecite 0.0.1 (embeddings: bge-small-en-v1.5@5c38ec7)`, binary sha256 727b8e4d795f.

| Repository | Queries | BM25 R@10 | Dense R@10 | Hybrid R@10 | BM25 MRR | Dense MRR | Hybrid MRR |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| blind-peer-review | 40 | 0.85 | 0.85 | 0.88 | 0.65 | 0.62 | 0.70 |
| codecite | 40 | 0.88 | 0.90 | 0.88 | 0.52 | 0.59 | 0.66 |
| identity-model | 40 | 0.85 | 0.80 | 0.90 | 0.41 | 0.41 | 0.59 |
| identity-stack | 40 | 0.70 | 0.80 | 0.80 | 0.49 | 0.52 | 0.60 |
| terraform-provider-descope | 40 | 0.55 | 0.65 | 0.55 | 0.31 | 0.35 | 0.35 |
| **pooled** | 200 | 0.77 | 0.80 | 0.80 | 0.48 | 0.50 | 0.58 |

Ship rule: PASS: pooled hybrid Recall@10 0.80 beats BM25's 0.77; largest drop 0 queries (at most 2 allowed). The history and retrieval benchmarks must show no loss too; they are checked on their own.

## Index

| Repository | Chunks | Time | Size | With embeddings: time | Size | Size growth |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| blind-peer-review | 1382 | 0.3s | 3.2 MiB | 325.4s | 3.9 MiB | 1.2x |
| codecite | 2233 | 0.5s | 4.7 MiB | 399.9s | 5.9 MiB | 1.3x |
| identity-model | 9910 | 1.3s | 14.3 MiB | 1373.4s | 19.8 MiB | 1.4x |
| identity-stack | 3723 | 0.6s | 5.6 MiB | 415.1s | 7.7 MiB | 1.4x |
| terraform-provider-descope | 3830 | 0.6s | 4.8 MiB | 321.6s | 6.9 MiB | 1.4x |
