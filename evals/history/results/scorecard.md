# History benchmark scorecard

| Repository | Class | Engine | Queries | Recall@1 | Recall@10 | MRR |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| blind-peer-review | history-title | codecite | 32 | 0.34 | 0.88 | 0.48 |
| blind-peer-review | history-title | grep | 32 | 0.12 | 0.59 | 0.28 |
| blind-peer-review | history-title | popular | 32 | 0.16 | 0.44 | 0.21 |
| blind-peer-review | history-issue | codecite | 4 | 0.50 | 1.00 | 0.66 |
| blind-peer-review | history-issue | grep | 4 | 0.00 | 0.75 | 0.14 |
| blind-peer-review | history-issue | popular | 4 | 0.25 | 0.75 | 0.34 |
| blind-peer-review | all | codecite | 36 | 0.36 | 0.89 | 0.50 |
| blind-peer-review | all | grep | 36 | 0.11 | 0.61 | 0.26 |
| blind-peer-review | all | popular | 36 | 0.17 | 0.47 | 0.22 |
| codecite | history-title | codecite | 28 | 0.25 | 0.61 | 0.34 |
| codecite | history-title | grep | 28 | 0.07 | 0.36 | 0.14 |
| codecite | history-title | popular | 28 | 0.00 | 0.36 | 0.09 |
| codecite | history-issue | codecite | 16 | 0.25 | 0.50 | 0.31 |
| codecite | history-issue | grep | 16 | 0.06 | 0.25 | 0.09 |
| codecite | history-issue | popular | 16 | 0.00 | 0.50 | 0.13 |
| codecite | all | codecite | 44 | 0.25 | 0.57 | 0.33 |
| codecite | all | grep | 44 | 0.07 | 0.32 | 0.12 |
| codecite | all | popular | 44 | 0.00 | 0.41 | 0.11 |
| identity-model | history-title | codecite | 37 | 0.30 | 0.78 | 0.44 |
| identity-model | history-title | grep | 37 | 0.08 | 0.57 | 0.23 |
| identity-model | history-title | popular | 37 | 0.00 | 0.27 | 0.06 |
| identity-model | history-issue | codecite | 11 | 0.18 | 0.73 | 0.32 |
| identity-model | history-issue | grep | 11 | 0.18 | 0.45 | 0.21 |
| identity-model | history-issue | popular | 11 | 0.00 | 0.09 | 0.05 |
| identity-model | all | codecite | 48 | 0.27 | 0.77 | 0.41 |
| identity-model | all | grep | 48 | 0.10 | 0.54 | 0.22 |
| identity-model | all | popular | 48 | 0.00 | 0.23 | 0.06 |
| identity-stack | history-title | codecite | 34 | 0.24 | 0.71 | 0.37 |
| identity-stack | history-title | grep | 34 | 0.03 | 0.44 | 0.14 |
| identity-stack | history-title | popular | 34 | 0.00 | 0.24 | 0.05 |
| identity-stack | history-issue | codecite | 12 | 0.33 | 0.58 | 0.40 |
| identity-stack | history-issue | grep | 12 | 0.08 | 0.33 | 0.13 |
| identity-stack | history-issue | popular | 12 | 0.00 | 0.08 | 0.03 |
| identity-stack | all | codecite | 46 | 0.26 | 0.67 | 0.38 |
| identity-stack | all | grep | 46 | 0.04 | 0.41 | 0.14 |
| identity-stack | all | popular | 46 | 0.00 | 0.20 | 0.04 |
| terraform-provider-descope | history-title | codecite | 31 | 0.39 | 0.84 | 0.56 |
| terraform-provider-descope | history-title | grep | 31 | 0.19 | 0.61 | 0.34 |
| terraform-provider-descope | history-title | popular | 31 | 0.32 | 0.55 | 0.35 |
| terraform-provider-descope | history-issue | codecite | 1 | 1.00 | 1.00 | 1.00 |
| terraform-provider-descope | history-issue | grep | 1 | 0.00 | 1.00 | 0.12 |
| terraform-provider-descope | history-issue | popular | 1 | 0.00 | 0.00 | 0.00 |
| terraform-provider-descope | all | codecite | 32 | 0.41 | 0.84 | 0.58 |
| terraform-provider-descope | all | grep | 32 | 0.19 | 0.62 | 0.34 |
| terraform-provider-descope | all | popular | 32 | 0.31 | 0.53 | 0.34 |

- blind-peer-review: chunks: 1382 written · elapsed: 0.58s
- codecite: chunks: 2233 written · elapsed: 1.07s
- identity-model: chunks: 9910 written · elapsed: 2.30s
- identity-stack: chunks: 3723 written · elapsed: 1.54s
- terraform-provider-descope: chunks: 3830 written · elapsed: 1.02s

## Cost per query

| Repository | Queries | codecite bytes | codecite ms | rg -n bytes | rg -n ms | rg -l bytes | rg -l ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| blind-peer-review | 36 | 725 | 11.0 (17.6) | 224971 | 12.5 (34.7) | 4574 | 10.7 (15.5) |
| codecite | 44 | 700 | 14.3 (28.3) | 519336 | 21.1 (45.8) | 4843 | 11.5 (16.1) |
| identity-model | 48 | 722 | 20.7 (28.0) | 346853 | 22.3 (69.4) | 16160 | 17.3 (31.5) |
| identity-stack | 46 | 650 | 12.5 (21.9) | 107254 | 21.6 (31.5) | 5746 | 15.9 (22.9) |
| terraform-provider-descope | 32 | 682 | 9.9 (15.0) | 26093 | 11.7 (40.1) | 2019 | 11.3 (28.1) |
