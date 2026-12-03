# Cold-cache search: base vs branch (#308)

Ranked citations identical for all 44 queries.


## Search latency (ms)

| Corpus | Class | Mode | Base p50 | Branch p50 | Change | Base p95 | Branch p95 | Change |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| fhir | behaviour | cli | 44.9 | 36.5 | -18.6% | 52.5 | 40.6 | -22.6% |
| fhir | behaviour | cli-cold | 655.0 | 165.6 | -74.7% | 669.7 | 177.3 | -73.5% |
| fhir | behaviour | mcp | 42.5 | 35.3 | -16.9% | 45.4 | 38.4 | -15.5% |
| fhir | broad-term | cli | 75.4 | 59.2 | -21.5% | 79.4 | 61.0 | -23.2% |
| fhir | broad-term | cli-cold | 781.6 | 186.4 | -76.2% | 798.7 | 191.8 | -76.0% |
| fhir | broad-term | mcp | 69.0 | 56.9 | -17.4% | 70.5 | 61.0 | -13.4% |
| fhir | exact-symbol | cli | 60.6 | 50.5 | -16.7% | 88.4 | 74.1 | -16.1% |
| fhir | exact-symbol | cli-cold | 691.6 | 162.9 | -76.5% | 816.3 | 206.6 | -74.7% |
| fhir | exact-symbol | mcp | 55.5 | 46.6 | -16.1% | 83.4 | 76.3 | -8.5% |
| fhir | miss | cli | 3.2 | 3.4 | +5.8% | 4.3 | 4.8 | +11.7% |
| fhir | miss | cli-cold | 22.9 | 17.5 | -23.8% | 25.4 | 18.3 | -27.7% |
| fhir | miss | mcp | 0.8 | 1.0 | +21.1% | 0.9 | 1.1 | +24.8% |
| fhir | path-filter | cli | 31.9 | 72.7 | +127.9% | 34.9 | 76.5 | +119.1% |
| fhir | path-filter | cli-cold | 687.3 | 191.2 | -72.2% | 691.6 | 214.2 | -69.0% |
| fhir | path-filter | mcp | 25.2 | 68.6 | +171.6% | 26.8 | 70.8 | +164.1% |
| fhir | rare-term | cli | 4.0 | 4.1 | +2.6% | 5.1 | 6.0 | +18.7% |
| fhir | rare-term | cli-cold | 25.5 | 22.7 | -10.9% | 26.7 | 24.7 | -7.8% |
| fhir | rare-term | mcp | 1.3 | 1.4 | +5.4% | 2.1 | 1.6 | -22.3% |
| keycloak | ambiguous-symbol | cli | 60.1 | 50.5 | -16.0% | 61.9 | 55.7 | -10.0% |
| keycloak | ambiguous-symbol | cli-cold | 667.2 | 239.6 | -64.1% | 667.5 | 248.8 | -62.7% |
| keycloak | ambiguous-symbol | mcp | 56.0 | 47.7 | -14.8% | 58.1 | 49.3 | -15.2% |
| keycloak | behaviour | cli | 37.3 | 31.2 | -16.3% | 44.4 | 41.1 | -7.3% |
| keycloak | behaviour | cli-cold | 420.1 | 128.4 | -69.4% | 501.7 | 145.4 | -71.0% |
| keycloak | behaviour | mcp | 31.8 | 25.7 | -19.2% | 44.0 | 39.0 | -11.4% |
| keycloak | broad-term | cli | 19.9 | 21.3 | +7.1% | 25.9 | 22.1 | -14.8% |
| keycloak | broad-term | cli-cold | 280.3 | 100.9 | -64.0% | 284.0 | 101.3 | -64.3% |
| keycloak | broad-term | mcp | 15.5 | 15.3 | -1.4% | 18.4 | 19.4 | +5.2% |
| keycloak | exact-symbol | cli | 27.9 | 23.3 | -16.4% | 84.1 | 66.3 | -21.1% |
| keycloak | exact-symbol | cli-cold | 341.7 | 107.0 | -68.7% | 598.2 | 164.7 | -72.5% |
| keycloak | exact-symbol | mcp | 22.7 | 19.6 | -13.8% | 74.0 | 62.8 | -15.1% |
| keycloak | miss | cli | 19.9 | 17.4 | -12.3% | 21.3 | 22.7 | +6.6% |
| keycloak | miss | cli-cold | 46.6 | 43.3 | -7.2% | 53.0 | 45.2 | -14.7% |
| keycloak | miss | mcp | 13.6 | 14.8 | +8.5% | 17.6 | 17.4 | -1.0% |
| keycloak | path-filter | cli | 19.6 | 19.6 | -0.1% | 22.8 | 24.5 | +7.5% |
| keycloak | path-filter | cli-cold | 264.3 | 100.2 | -62.1% | 270.7 | 104.1 | -61.6% |
| keycloak | path-filter | mcp | 14.2 | 16.3 | +15.3% | 16.8 | 17.9 | +6.7% |
| keycloak | rare-term | cli | 21.3 | 19.3 | -9.4% | 21.8 | 20.0 | -8.5% |
| keycloak | rare-term | cli-cold | 50.7 | 46.6 | -8.0% | 52.1 | 50.5 | -3.0% |
| keycloak | rare-term | mcp | 14.5 | 14.1 | -2.5% | 17.7 | 17.0 | -3.9% |
| kubernetes | ambiguous-symbol | cli | 50.2 | 40.4 | -19.5% | 53.9 | 44.5 | -17.4% |
| kubernetes | ambiguous-symbol | cli-cold | 877.7 | 238.9 | -72.8% | 890.2 | 243.8 | -72.6% |
| kubernetes | ambiguous-symbol | mcp | 44.1 | 35.6 | -19.1% | 48.2 | 38.7 | -19.7% |
| kubernetes | behaviour | cli | 60.2 | 52.5 | -12.8% | 65.1 | 58.6 | -9.9% |
| kubernetes | behaviour | cli-cold | 669.2 | 195.4 | -70.8% | 676.1 | 203.9 | -69.8% |
| kubernetes | behaviour | mcp | 55.6 | 51.1 | -8.1% | 57.5 | 54.1 | -6.0% |
| kubernetes | broad-term | cli | 44.5 | 34.0 | -23.6% | 45.4 | 37.2 | -18.1% |
| kubernetes | broad-term | cli-cold | 422.5 | 128.0 | -69.7% | 434.3 | 131.9 | -69.6% |
| kubernetes | broad-term | mcp | 34.1 | 30.1 | -11.9% | 35.4 | 43.5 | +22.7% |
| kubernetes | exact-symbol | cli | 40.4 | 33.5 | -17.0% | 57.6 | 51.7 | -10.2% |
| kubernetes | exact-symbol | cli-cold | 432.0 | 129.8 | -69.9% | 583.5 | 162.2 | -72.2% |
| kubernetes | exact-symbol | mcp | 34.8 | 29.8 | -14.4% | 50.3 | 45.1 | -10.2% |
| kubernetes | miss | cli | 28.2 | 30.6 | +8.6% | 29.5 | 33.3 | +12.7% |
| kubernetes | miss | cli-cold | 54.6 | 51.4 | -6.0% | 55.4 | 51.7 | -6.7% |
| kubernetes | miss | mcp | 23.3 | 23.2 | -0.1% | 24.4 | 24.7 | +1.3% |
| kubernetes | path-filter | cli | 32.0 | 61.2 | +91.3% | 39.4 | 66.5 | +69.1% |
| kubernetes | path-filter | cli-cold | 480.1 | 586.1 | +22.1% | 499.4 | 604.8 | +21.1% |
| kubernetes | path-filter | mcp | 24.3 | 61.8 | +153.9% | 26.8 | 65.7 | +145.2% |
| kubernetes | rare-term | cli | 29.1 | 33.5 | +14.9% | 31.1 | 35.4 | +13.8% |
| kubernetes | rare-term | cli-cold | 54.8 | 50.1 | -8.5% | 56.2 | 53.7 | -4.5% |
| kubernetes | rare-term | mcp | 23.8 | 23.5 | -1.4% | 25.3 | 31.0 | +22.4% |
| linux | ambiguous-symbol | cli | 110.7 | 107.3 | -3.1% | 118.4 | 119.6 | +1.0% |
| linux | ambiguous-symbol | cli-cold | 1605.5 | 476.4 | -70.3% | 1626.3 | 480.0 | -70.5% |
| linux | ambiguous-symbol | mcp | 99.2 | 95.8 | -3.4% | 109.9 | 105.6 | -3.8% |
| linux | behaviour | cli | 171.8 | 139.2 | -19.0% | 264.8 | 176.7 | -33.3% |
| linux | behaviour | cli-cold | 2672.9 | 604.7 | -77.4% | 3639.7 | 837.4 | -77.0% |
| linux | behaviour | mcp | 167.9 | 136.5 | -18.7% | 246.6 | 186.4 | -24.4% |
| linux | broad-term | cli | 104.2 | 96.6 | -7.4% | 108.9 | 100.8 | -7.5% |
| linux | broad-term | cli-cold | 1908.6 | 552.8 | -71.0% | 1935.4 | 568.1 | -70.6% |
| linux | broad-term | mcp | 101.5 | 101.9 | +0.3% | 109.9 | 103.0 | -6.3% |
| linux | exact-symbol | cli | 139.0 | 109.5 | -21.2% | 634.1 | 497.2 | -21.6% |
| linux | exact-symbol | cli-cold | 2810.6 | 688.9 | -75.5% | 4318.8 | 1146.8 | -73.4% |
| linux | exact-symbol | mcp | 131.2 | 100.1 | -23.7% | 610.5 | 538.0 | -11.9% |
| linux | miss | cli | 98.0 | 105.2 | +7.4% | 99.3 | 115.9 | +16.7% |
| linux | miss | cli-cold | 145.6 | 143.4 | -1.6% | 154.4 | 152.7 | -1.1% |
| linux | miss | mcp | 96.5 | 90.4 | -6.2% | 106.2 | 95.5 | -10.0% |
| linux | path-filter | cli | 104.8 | 118.5 | +13.1% | 111.7 | 124.3 | +11.3% |
| linux | path-filter | cli-cold | 2500.9 | 707.5 | -71.7% | 2515.4 | 724.4 | -71.2% |
| linux | path-filter | mcp | 99.2 | 117.4 | +18.4% | 113.5 | 124.9 | +10.0% |
| linux | rare-term | cli | 109.5 | 105.0 | -4.1% | 113.1 | 114.9 | +1.6% |
| linux | rare-term | cli-cold | 147.3 | 135.7 | -7.9% | 152.3 | 141.7 | -7.0% |
| linux | rare-term | mcp | 97.2 | 99.1 | +2.0% | 98.8 | 104.1 | +5.4% |

## Index

| Corpus | Base bytes | Branch bytes | Change | Base wall s | Branch wall s | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| fhir | 451,624,960 | 451,624,960 | +0.0% | 100.4 | 97.1 | -3.2% |
| linux | 2,570,444,800 | 2,570,444,800 | +0.0% | 287.0 | 289.3 | +0.8% |
| kubernetes | 610,197,504 | 610,197,504 | +0.0% | 49.4 | 50.5 | +2.2% |
| keycloak | 250,376,192 | 250,376,192 | +0.0% | 27.4 | 26.4 | -3.6% |
