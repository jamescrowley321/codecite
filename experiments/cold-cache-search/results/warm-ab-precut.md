# Warm A/B, alternating every call, 30 rounds

Each query runs on base and branch back to back; the side that goes first flips each round.

- linux load average (1/5/15 min): 5.39 4.29 4.51 → 14.00 12.39 8.29
- keycloak load average (1/5/15 min): 14.00 12.39 8.29 → 10.69 11.83 8.36
- kubernetes load average (1/5/15 min): 10.69 11.83 8.36 → 10.14 11.30 8.40
- fhir load average (1/5/15 min): 10.14 11.30 8.40 → 9.80 11.11 8.46

| Corpus | Class | Mode | Base p50 | Branch p50 | Change | Base p95 | Branch p95 | Change |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| fhir | behaviour | cli | 53.7 | 40.3 | -25.0% | 109.5 | 66.0 | -39.7% |
| fhir | behaviour | mcp | 48.7 | 37.7 | -22.5% | 161.3 | 102.2 | -36.6% |
| fhir | broad-term | cli | 79.1 | 63.8 | -19.3% | 217.2 | 172.5 | -20.6% |
| fhir | broad-term | mcp | 77.1 | 59.3 | -23.1% | 155.9 | 168.2 | +7.9% |
| fhir | exact-symbol | cli | 87.3 | 71.1 | -18.6% | 190.0 | 127.4 | -33.0% |
| fhir | exact-symbol | mcp | 83.5 | 66.1 | -20.8% | 178.3 | 154.3 | -13.5% |
| fhir | miss | cli | 3.5 | 4.2 | +18.9% | 6.3 | 6.4 | +1.5% |
| fhir | miss | mcp | 1.4 | 1.2 | -14.1% | 3.6 | 3.6 | -0.3% |
| fhir | path-filter | cli | 32.2 | 32.6 | +1.2% | 82.5 | 72.3 | -12.4% |
| fhir | path-filter | mcp | 29.4 | 28.0 | -4.7% | 96.4 | 82.8 | -14.0% |
| fhir | rare-term | cli | 4.7 | 5.0 | +6.2% | 9.3 | 9.1 | -2.4% |
| fhir | rare-term | mcp | 2.1 | 1.7 | -15.3% | 5.5 | 5.2 | -6.1% |
| keycloak | ambiguous-symbol | cli | 67.6 | 57.3 | -15.2% | 133.1 | 132.7 | -0.3% |
| keycloak | ambiguous-symbol | mcp | 61.5 | 52.9 | -14.0% | 172.5 | 112.2 | -35.0% |
| keycloak | behaviour | cli | 46.6 | 40.2 | -13.8% | 97.9 | 87.0 | -11.1% |
| keycloak | behaviour | mcp | 42.6 | 37.2 | -12.8% | 94.1 | 86.5 | -8.1% |
| keycloak | broad-term | cli | 23.9 | 22.6 | -5.3% | 48.2 | 45.9 | -4.8% |
| keycloak | broad-term | mcp | 17.6 | 17.1 | -2.6% | 54.6 | 51.0 | -6.6% |
| keycloak | exact-symbol | cli | 34.0 | 29.2 | -14.2% | 93.7 | 79.2 | -15.4% |
| keycloak | exact-symbol | mcp | 28.3 | 23.9 | -15.7% | 83.9 | 77.0 | -8.1% |
| keycloak | miss | cli | 21.2 | 22.1 | +4.3% | 41.8 | 41.4 | -0.9% |
| keycloak | miss | mcp | 15.5 | 16.0 | +2.8% | 39.3 | 48.5 | +23.3% |
| keycloak | path-filter | cli | 21.8 | 22.3 | +2.1% | 57.1 | 48.8 | -14.4% |
| keycloak | path-filter | mcp | 17.1 | 16.6 | -2.7% | 44.0 | 46.8 | +6.5% |
| keycloak | rare-term | cli | 22.2 | 23.0 | +3.6% | 59.4 | 45.3 | -23.6% |
| keycloak | rare-term | mcp | 16.1 | 16.7 | +3.7% | 35.9 | 32.9 | -8.3% |
| kubernetes | ambiguous-symbol | cli | 56.7 | 42.9 | -24.3% | 91.3 | 79.3 | -13.1% |
| kubernetes | ambiguous-symbol | mcp | 51.5 | 38.2 | -25.7% | 68.2 | 56.0 | -17.9% |
| kubernetes | behaviour | cli | 69.2 | 58.0 | -16.2% | 124.7 | 98.8 | -20.7% |
| kubernetes | behaviour | mcp | 63.6 | 52.6 | -17.3% | 155.5 | 124.4 | -20.0% |
| kubernetes | broad-term | cli | 46.1 | 39.7 | -13.9% | 74.9 | 70.4 | -6.0% |
| kubernetes | broad-term | mcp | 40.5 | 33.8 | -16.8% | 74.6 | 73.1 | -2.0% |
| kubernetes | exact-symbol | cli | 45.1 | 39.4 | -12.7% | 68.2 | 64.8 | -5.0% |
| kubernetes | exact-symbol | mcp | 40.1 | 32.3 | -19.6% | 68.8 | 65.0 | -5.6% |
| kubernetes | miss | cli | 35.2 | 35.5 | +0.6% | 78.9 | 75.2 | -4.6% |
| kubernetes | miss | mcp | 28.1 | 28.1 | +0.1% | 45.8 | 40.6 | -11.3% |
| kubernetes | path-filter | cli | 38.0 | 37.5 | -1.4% | 57.7 | 60.4 | +4.7% |
| kubernetes | path-filter | mcp | 30.0 | 29.8 | -0.5% | 70.1 | 72.8 | +3.8% |
| kubernetes | rare-term | cli | 35.1 | 34.4 | -2.1% | 57.9 | 73.0 | +26.1% |
| kubernetes | rare-term | mcp | 26.7 | 28.6 | +7.2% | 44.7 | 44.8 | +0.1% |
| linux | ambiguous-symbol | cli | 136.4 | 130.5 | -4.3% | 202.6 | 191.5 | -5.5% |
| linux | ambiguous-symbol | mcp | 123.8 | 128.1 | +3.5% | 210.9 | 199.9 | -5.2% |
| linux | behaviour | cli | 238.2 | 183.7 | -22.9% | 380.2 | 284.1 | -25.3% |
| linux | behaviour | mcp | 241.4 | 174.7 | -27.6% | 469.3 | 255.6 | -45.5% |
| linux | broad-term | cli | 136.1 | 130.6 | -4.1% | 179.0 | 191.7 | +7.1% |
| linux | broad-term | mcp | 123.6 | 129.7 | +4.9% | 205.1 | 215.5 | +5.1% |
| linux | exact-symbol | cli | 173.9 | 144.9 | -16.7% | 796.0 | 672.0 | -15.6% |
| linux | exact-symbol | mcp | 171.9 | 135.3 | -21.3% | 753.4 | 644.5 | -14.5% |
| linux | miss | cli | 130.3 | 131.7 | +1.1% | 160.7 | 174.7 | +8.8% |
| linux | miss | mcp | 117.9 | 119.9 | +1.7% | 175.3 | 218.7 | +24.8% |
| linux | path-filter | cli | 137.6 | 137.5 | -0.1% | 215.5 | 207.6 | -3.6% |
| linux | path-filter | mcp | 124.3 | 125.3 | +0.8% | 170.3 | 160.6 | -5.7% |
| linux | rare-term | cli | 131.5 | 129.6 | -1.5% | 206.7 | 235.1 | +13.7% |
| linux | rare-term | mcp | 123.5 | 126.9 | +2.7% | 200.7 | 207.9 | +3.6% |

Ranked citations identical between base and branch on every call.
