Model: bge-small-en-v1.5. Recall@10, file level; w is the dense weight in RRF (k = 60).

| Repository | n | bm25 | rrf-w0.1 | rrf-w0.25 | rrf-w0.5 | rrf-w1 | rrf-w2 | dense |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| blind-peer-review | 36 | 0.89 | 0.89 | 0.92 | 0.89 | 0.89 | 0.78 | 0.58 |
| codecite | 44 | 0.57 | 0.57 | 0.57 | 0.61 | 0.61 | 0.59 | 0.57 |
| identity-model | 48 | 0.77 | 0.81 | 0.83 | 0.83 | 0.83 | 0.85 | 0.85 |
| identity-stack | 46 | 0.67 | 0.65 | 0.70 | 0.74 | 0.74 | 0.74 | 0.63 |
| terraform-provider-descope | 32 | 0.84 | 0.84 | 0.84 | 0.84 | 0.84 | 0.91 | 0.81 |
| **pooled** | 206 | 0.74 | 0.74 | 0.76 | 0.78 | 0.78 | 0.77 | 0.69 |

Per-query latency, ms (median / p90): query embed 93.11 / 178.28, vector scan 32.72 / 53.38
