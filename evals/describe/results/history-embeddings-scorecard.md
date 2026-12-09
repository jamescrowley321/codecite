# History benchmark scorecard

| Repository | Class | Engine | Queries | Recall@1 | Recall@10 | MRR |
| --- | --- | --- | ---: | ---: | ---: | ---: |
| blind-peer-review | history-title | codecite | 32 | 0.31 | 0.91 | 0.49 |
| blind-peer-review | history-title | grep | 32 | 0.12 | 0.59 | 0.28 |
| blind-peer-review | history-title | popular | 32 | 0.16 | 0.44 | 0.21 |
| blind-peer-review | history-issue | codecite | 4 | 0.75 | 1.00 | 0.81 |
| blind-peer-review | history-issue | grep | 4 | 0.00 | 0.75 | 0.14 |
| blind-peer-review | history-issue | popular | 4 | 0.25 | 0.75 | 0.34 |
| blind-peer-review | all | codecite | 36 | 0.36 | 0.92 | 0.52 |
| blind-peer-review | all | grep | 36 | 0.11 | 0.61 | 0.26 |
| blind-peer-review | all | popular | 36 | 0.17 | 0.47 | 0.22 |
| codecite | history-title | codecite | 28 | 0.29 | 0.61 | 0.42 |
| codecite | history-title | grep | 28 | 0.07 | 0.36 | 0.14 |
| codecite | history-title | popular | 28 | 0.00 | 0.36 | 0.09 |
| codecite | history-issue | codecite | 16 | 0.25 | 0.62 | 0.33 |
| codecite | history-issue | grep | 16 | 0.06 | 0.25 | 0.09 |
| codecite | history-issue | popular | 16 | 0.00 | 0.50 | 0.13 |
| codecite | all | codecite | 44 | 0.27 | 0.61 | 0.39 |
| codecite | all | grep | 44 | 0.07 | 0.32 | 0.12 |
| codecite | all | popular | 44 | 0.00 | 0.41 | 0.11 |
| identity-model | history-title | codecite | 37 | 0.46 | 0.81 | 0.61 |
| identity-model | history-title | grep | 37 | 0.08 | 0.57 | 0.23 |
| identity-model | history-title | popular | 37 | 0.00 | 0.27 | 0.06 |
| identity-model | history-issue | codecite | 11 | 0.45 | 0.91 | 0.58 |
| identity-model | history-issue | grep | 11 | 0.18 | 0.45 | 0.21 |
| identity-model | history-issue | popular | 11 | 0.00 | 0.09 | 0.05 |
| identity-model | all | codecite | 48 | 0.46 | 0.83 | 0.61 |
| identity-model | all | grep | 48 | 0.10 | 0.54 | 0.22 |
| identity-model | all | popular | 48 | 0.00 | 0.23 | 0.06 |
| identity-stack | history-title | codecite | 34 | 0.24 | 0.79 | 0.38 |
| identity-stack | history-title | grep | 34 | 0.03 | 0.44 | 0.14 |
| identity-stack | history-title | popular | 34 | 0.00 | 0.24 | 0.05 |
| identity-stack | history-issue | codecite | 12 | 0.50 | 0.67 | 0.54 |
| identity-stack | history-issue | grep | 12 | 0.08 | 0.33 | 0.13 |
| identity-stack | history-issue | popular | 12 | 0.00 | 0.08 | 0.03 |
| identity-stack | all | codecite | 46 | 0.30 | 0.76 | 0.42 |
| identity-stack | all | grep | 46 | 0.04 | 0.41 | 0.14 |
| identity-stack | all | popular | 46 | 0.00 | 0.20 | 0.04 |
| terraform-provider-descope | history-title | codecite | 31 | 0.55 | 0.84 | 0.65 |
| terraform-provider-descope | history-title | grep | 31 | 0.19 | 0.61 | 0.34 |
| terraform-provider-descope | history-title | popular | 31 | 0.32 | 0.55 | 0.35 |
| terraform-provider-descope | history-issue | codecite | 1 | 1.00 | 1.00 | 1.00 |
| terraform-provider-descope | history-issue | grep | 1 | 0.00 | 1.00 | 0.12 |
| terraform-provider-descope | history-issue | popular | 1 | 0.00 | 0.00 | 0.00 |
| terraform-provider-descope | all | codecite | 32 | 0.56 | 0.84 | 0.66 |
| terraform-provider-descope | all | grep | 32 | 0.19 | 0.62 | 0.34 |
| terraform-provider-descope | all | popular | 32 | 0.31 | 0.53 | 0.34 |

- blind-peer-review: chunks: 1382 written · elapsed: 0.32s
- codecite: chunks: 2233 written · elapsed: 0.46s
- identity-model: chunks: 9910 written · elapsed: 1.17s
- identity-stack: chunks: 3723 written · elapsed: 0.58s
- terraform-provider-descope: chunks: 3830 written · elapsed: 0.48s

## Cost per query

| Repository | Queries | codecite bytes | codecite ms | rg -n bytes | rg -n ms | rg -l bytes | rg -l ms |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| blind-peer-review | 36 | 761 | 266.0 (298.3) | 224971 | 7.2 (12.3) | 4574 | 6.2 (7.5) |
| codecite | 44 | 686 | 273.9 (330.1) | 519336 | 11.1 (16.8) | 4843 | 7.6 (9.8) |
| identity-model | 48 | 656 | 268.4 (293.0) | 346853 | 10.0 (25.7) | 16160 | 9.7 (13.3) |
| identity-stack | 46 | 685 | 253.3 (283.3) | 107254 | 10.1 (12.7) | 5746 | 8.0 (10.3) |
| terraform-provider-descope | 32 | 664 | 249.9 (260.0) | 26093 | 7.3 (14.9) | 2019 | 7.3 (10.6) |
