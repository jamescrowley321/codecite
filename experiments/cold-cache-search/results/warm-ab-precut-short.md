# Warm A/B, alternating every call, 300 rounds

Each query runs on base and branch back to back; the side that goes first flips each round.

- linux load average (1/5/15 min): 16.97 10.92 9.26 → 15.32 16.70 12.76
- keycloak load average (1/5/15 min): 15.32 16.70 12.76 → 8.55 14.72 12.27
- kubernetes load average (1/5/15 min): 8.55 14.72 12.27 → 12.12 14.09 12.26
- fhir load average (1/5/15 min): 12.12 14.09 12.26 → 11.55 13.94 12.22

| Corpus | Class | Mode | Base p50 | Branch p50 | Change | Base p95 | Branch p95 | Change |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| fhir | miss | cli | 3.2 | 3.1 | -2.5% | 3.9 | 3.8 | -2.0% |
| fhir | miss | mcp | 1.1 | 0.9 | -14.0% | 1.5 | 1.4 | -8.8% |
| fhir | rare-term | cli | 3.9 | 4.1 | +5.5% | 4.7 | 4.9 | +3.2% |
| fhir | rare-term | mcp | 1.7 | 1.9 | +7.1% | 2.4 | 2.6 | +9.5% |
| keycloak | miss | cli | 19.1 | 18.9 | -1.0% | 24.7 | 23.2 | -6.0% |
| keycloak | miss | mcp | 13.8 | 13.4 | -2.8% | 18.5 | 17.9 | -3.2% |
| keycloak | rare-term | cli | 19.5 | 19.5 | -0.1% | 23.3 | 24.4 | +4.9% |
| keycloak | rare-term | mcp | 14.0 | 13.8 | -1.6% | 18.9 | 19.2 | +1.2% |
| kubernetes | miss | cli | 34.2 | 34.1 | -0.2% | 87.7 | 87.8 | +0.1% |
| kubernetes | miss | mcp | 26.5 | 26.7 | +0.7% | 67.4 | 68.0 | +0.9% |
| kubernetes | rare-term | cli | 33.8 | 34.6 | +2.4% | 86.3 | 82.1 | -4.8% |
| kubernetes | rare-term | mcp | 26.8 | 27.2 | +1.5% | 71.5 | 69.0 | -3.5% |
| linux | miss | cli | 136.1 | 135.2 | -0.6% | 210.8 | 203.5 | -3.5% |
| linux | miss | mcp | 124.0 | 124.2 | +0.2% | 193.5 | 191.6 | -1.0% |
| linux | rare-term | cli | 136.6 | 135.0 | -1.2% | 206.4 | 207.1 | +0.3% |
| linux | rare-term | mcp | 123.8 | 123.0 | -0.7% | 194.3 | 190.4 | -2.0% |

Ranked citations identical between base and branch on every call.
