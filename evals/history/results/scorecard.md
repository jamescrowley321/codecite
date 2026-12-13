# History benchmark scorecard

| Repository | Class | Engine | Queries | Recall@1 | Recall@10 | MRR |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| blind-peer-review | history-title | codecite | 32 | 0.34 | 0.88 | 0.48 |
| blind-peer-review | history-title | grep | 32 | 0.12 | 0.59 | 0.28 |
| blind-peer-review | history-title | popular | 32 | 0.16 | 0.44 | 0.21 |
| blind-peer-review | history-title | plain BM25 (files) | 32 | 0.16 | 0.72 | 0.33 |
| blind-peer-review | history-title | zoekt (committed) | 32 | 0.16 | 0.72 | 0.31 |
| blind-peer-review | history-title | semble (committed) | 32 | 0.50 | 0.81 | 0.59 |
| blind-peer-review | history-issue | codecite | 4 | 0.50 | 1.00 | 0.66 |
| blind-peer-review | history-issue | grep | 4 | 0.00 | 0.75 | 0.14 |
| blind-peer-review | history-issue | popular | 4 | 0.25 | 0.75 | 0.34 |
| blind-peer-review | history-issue | plain BM25 (files) | 4 | 0.00 | 0.75 | 0.21 |
| blind-peer-review | history-issue | zoekt (committed) | 4 | 0.50 | 0.75 | 0.56 |
| blind-peer-review | history-issue | semble (committed) | 4 | 0.50 | 1.00 | 0.66 |
| blind-peer-review | all | codecite | 36 | 0.36 | 0.89 | 0.50 |
| blind-peer-review | all | grep | 36 | 0.11 | 0.61 | 0.26 |
| blind-peer-review | all | popular | 36 | 0.17 | 0.47 | 0.22 |
| blind-peer-review | all | plain BM25 (files) | 36 | 0.14 | 0.72 | 0.32 |
| blind-peer-review | all | zoekt (committed) | 36 | 0.19 | 0.72 | 0.34 |
| blind-peer-review | all | semble (committed) | 36 | 0.50 | 0.83 | 0.60 |
| codecite | history-title | codecite | 28 | 0.25 | 0.61 | 0.34 |
| codecite | history-title | grep | 28 | 0.07 | 0.36 | 0.14 |
| codecite | history-title | popular | 28 | 0.00 | 0.36 | 0.09 |
| codecite | history-title | plain BM25 (files) | 28 | 0.11 | 0.43 | 0.18 |
| codecite | history-title | zoekt (committed) | 28 | 0.07 | 0.43 | 0.19 |
| codecite | history-title | semble (committed) | 28 | 0.11 | 0.54 | 0.20 |
| codecite | history-issue | codecite | 16 | 0.25 | 0.50 | 0.31 |
| codecite | history-issue | grep | 16 | 0.06 | 0.25 | 0.09 |
| codecite | history-issue | popular | 16 | 0.00 | 0.50 | 0.13 |
| codecite | history-issue | plain BM25 (files) | 16 | 0.06 | 0.31 | 0.10 |
| codecite | history-issue | zoekt (committed) | 16 | 0.19 | 0.69 | 0.34 |
| codecite | history-issue | semble (committed) | 16 | 0.06 | 0.38 | 0.13 |
| codecite | all | codecite | 44 | 0.25 | 0.57 | 0.33 |
| codecite | all | grep | 44 | 0.07 | 0.32 | 0.12 |
| codecite | all | popular | 44 | 0.00 | 0.41 | 0.11 |
| codecite | all | plain BM25 (files) | 44 | 0.09 | 0.39 | 0.15 |
| codecite | all | zoekt (committed) | 44 | 0.11 | 0.52 | 0.24 |
| codecite | all | semble (committed) | 44 | 0.09 | 0.48 | 0.17 |
| identity-model | history-title | codecite | 37 | 0.30 | 0.78 | 0.44 |
| identity-model | history-title | grep | 37 | 0.08 | 0.57 | 0.23 |
| identity-model | history-title | popular | 37 | 0.00 | 0.27 | 0.06 |
| identity-model | history-title | plain BM25 (files) | 37 | 0.19 | 0.54 | 0.32 |
| identity-model | history-title | zoekt (committed) | 37 | 0.03 | 0.59 | 0.17 |
| identity-model | history-title | semble (committed) | 37 | 0.41 | 0.78 | 0.50 |
| identity-model | history-issue | codecite | 11 | 0.18 | 0.73 | 0.32 |
| identity-model | history-issue | grep | 11 | 0.18 | 0.45 | 0.21 |
| identity-model | history-issue | popular | 11 | 0.00 | 0.09 | 0.05 |
| identity-model | history-issue | plain BM25 (files) | 11 | 0.27 | 0.27 | 0.27 |
| identity-model | history-issue | zoekt (committed) | 11 | 0.09 | 0.27 | 0.13 |
| identity-model | history-issue | semble (committed) | 11 | 0.09 | 0.45 | 0.21 |
| identity-model | all | codecite | 48 | 0.27 | 0.77 | 0.41 |
| identity-model | all | grep | 48 | 0.10 | 0.54 | 0.22 |
| identity-model | all | popular | 48 | 0.00 | 0.23 | 0.06 |
| identity-model | all | plain BM25 (files) | 48 | 0.21 | 0.48 | 0.31 |
| identity-model | all | zoekt (committed) | 48 | 0.04 | 0.52 | 0.16 |
| identity-model | all | semble (committed) | 48 | 0.33 | 0.71 | 0.44 |
| identity-stack | history-title | codecite | 34 | 0.24 | 0.71 | 0.37 |
| identity-stack | history-title | grep | 34 | 0.03 | 0.44 | 0.14 |
| identity-stack | history-title | popular | 34 | 0.00 | 0.24 | 0.05 |
| identity-stack | history-title | plain BM25 (files) | 34 | 0.12 | 0.59 | 0.21 |
| identity-stack | history-title | zoekt (committed) | 34 | 0.21 | 0.35 | 0.24 |
| identity-stack | history-title | semble (committed) | 34 | 0.24 | 0.68 | 0.34 |
| identity-stack | history-issue | codecite | 12 | 0.33 | 0.58 | 0.40 |
| identity-stack | history-issue | grep | 12 | 0.08 | 0.33 | 0.13 |
| identity-stack | history-issue | popular | 12 | 0.00 | 0.08 | 0.03 |
| identity-stack | history-issue | plain BM25 (files) | 12 | 0.17 | 0.58 | 0.24 |
| identity-stack | history-issue | zoekt (committed) | 12 | 0.33 | 0.50 | 0.39 |
| identity-stack | history-issue | semble (committed) | 12 | 0.17 | 0.67 | 0.26 |
| identity-stack | all | codecite | 46 | 0.26 | 0.67 | 0.38 |
| identity-stack | all | grep | 46 | 0.04 | 0.41 | 0.14 |
| identity-stack | all | popular | 46 | 0.00 | 0.20 | 0.04 |
| identity-stack | all | plain BM25 (files) | 46 | 0.13 | 0.59 | 0.22 |
| identity-stack | all | zoekt (committed) | 46 | 0.24 | 0.39 | 0.28 |
| identity-stack | all | semble (committed) | 46 | 0.22 | 0.67 | 0.32 |
| terraform-provider-descope | history-title | codecite | 31 | 0.39 | 0.84 | 0.56 |
| terraform-provider-descope | history-title | grep | 31 | 0.19 | 0.61 | 0.34 |
| terraform-provider-descope | history-title | popular | 31 | 0.32 | 0.55 | 0.35 |
| terraform-provider-descope | history-title | plain BM25 (files) | 31 | 0.32 | 0.84 | 0.49 |
| terraform-provider-descope | history-title | zoekt (committed) | 31 | 0.23 | 0.68 | 0.41 |
| terraform-provider-descope | history-title | semble (committed) | 31 | 0.39 | 0.81 | 0.55 |
| terraform-provider-descope | history-issue | codecite | 1 | 1.00 | 1.00 | 1.00 |
| terraform-provider-descope | history-issue | grep | 1 | 0.00 | 1.00 | 0.12 |
| terraform-provider-descope | history-issue | popular | 1 | 0.00 | 0.00 | 0.00 |
| terraform-provider-descope | history-issue | plain BM25 (files) | 1 | 0.00 | 0.00 | 0.00 |
| terraform-provider-descope | history-issue | zoekt (committed) | 1 | 0.00 | 0.00 | 0.00 |
| terraform-provider-descope | history-issue | semble (committed) | 1 | 0.00 | 1.00 | 0.20 |
| terraform-provider-descope | all | codecite | 32 | 0.41 | 0.84 | 0.58 |
| terraform-provider-descope | all | grep | 32 | 0.19 | 0.62 | 0.34 |
| terraform-provider-descope | all | popular | 32 | 0.31 | 0.53 | 0.34 |
| terraform-provider-descope | all | plain BM25 (files) | 32 | 0.31 | 0.81 | 0.47 |
| terraform-provider-descope | all | zoekt (committed) | 32 | 0.22 | 0.66 | 0.40 |
| terraform-provider-descope | all | semble (committed) | 32 | 0.38 | 0.81 | 0.54 |

- blind-peer-review: chunks: 1382 written · elapsed: 0.58s
- codecite: chunks: 2233 written · elapsed: 1.07s
- identity-model: chunks: 9910 written · elapsed: 2.30s
- identity-stack: chunks: 3723 written · elapsed: 1.54s
- terraform-provider-descope: chunks: 3830 written · elapsed: 1.02s

## Pooled over 5 repositories

| Engine | Queries | Recall@1 | Recall@10 | MRR |
| --- | ---: | ---: | ---: | ---: |
| codecite | 206 | 0.30 | 0.74 | 0.43 |
| grep | 206 | 0.10 | 0.49 | 0.21 |
| popular | 206 | 0.08 | 0.35 | 0.14 |
| plain BM25 (files) | 206 | 0.17 | 0.58 | 0.28 |
| zoekt (committed) | 206 | 0.16 | 0.55 | 0.27 |
| semble (committed) | 206 | 0.29 | 0.69 | 0.40 |

Comparators are reported, never gated. Plain BM25 (files) ranks whole files (path and text, k1 0.9, b 0.4) and runs with every run; committed ones ran by hand (`evals/comparators`) at their defaults and are not rerun here.
- zoekt: zoekt v0.0.0-20261211025200-273b279f1963 on 2026-12-12.
- semble: 0.9.0 on 2026-12-12.

## Cost per query

| Repository | Queries | codecite bytes | codecite ms | rg -n bytes | rg -n ms | rg -l bytes | rg -l ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| blind-peer-review | 36 | 725 | 11.0 (17.6) | 224971 | 12.5 (34.7) | 4574 | 10.7 (15.5) |
| codecite | 44 | 700 | 14.3 (28.3) | 519336 | 21.1 (45.8) | 4843 | 11.5 (16.1) |
| identity-model | 48 | 722 | 20.7 (28.0) | 346853 | 22.3 (69.4) | 16160 | 17.3 (31.5) |
| identity-stack | 46 | 650 | 12.5 (21.9) | 107254 | 21.6 (31.5) | 5746 | 15.9 (22.9) |
| terraform-provider-descope | 32 | 682 | 9.9 (15.0) | 26093 | 11.7 (40.1) | 2019 | 11.3 (28.1) |
