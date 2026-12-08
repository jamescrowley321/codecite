Model: potion-retrieval-32M. Recall@10, file level; w is the dense weight in RRF (k = 60).

| Repository | n | bm25 | rrf-w0.1 | rrf-w0.25 | rrf-w0.5 | rrf-w1 | rrf-w2 | dense |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| blind-peer-review | 36 | 0.89 | 0.89 | 0.92 | 0.86 | 0.78 | 0.75 | 0.78 |
| codecite | 44 | 0.57 | 0.61 | 0.59 | 0.59 | 0.55 | 0.50 | 0.52 |
| identity-model | 48 | 0.77 | 0.81 | 0.81 | 0.83 | 0.81 | 0.69 | 0.54 |
| identity-stack | 46 | 0.67 | 0.67 | 0.67 | 0.70 | 0.72 | 0.78 | 0.67 |
| terraform-provider-descope | 32 | 0.84 | 0.84 | 0.84 | 0.84 | 0.84 | 0.78 | 0.72 |
| **pooled** | 206 | 0.74 | 0.76 | 0.76 | 0.76 | 0.73 | 0.69 | 0.64 |

Per-query latency, ms (median / p90): query embed 0.16 / 0.24, vector scan 13.75 / 22.34
