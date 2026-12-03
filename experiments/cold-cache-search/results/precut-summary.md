# Cold-cache search: base vs branch (#308)

Ranked citations identical for all 44 queries.


## Search latency (ms)

| Corpus | Class | Mode | Base p50 | Branch p50 | Change | Base p95 | Branch p95 | Change |
| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| fhir | behaviour | cli | 53.8 | 39.5 | -26.5% | 58.6 | 41.4 | -29.4% |
| fhir | behaviour | cli-cold | 645.1 | 164.0 | -74.6% | 657.1 | 169.4 | -74.2% |
| fhir | behaviour | mcp | 42.8 | 35.0 | -18.3% | 49.6 | 38.3 | -22.9% |
| fhir | broad-term | cli | 72.0 | 59.8 | -16.9% | 77.1 | 64.1 | -16.8% |
| fhir | broad-term | cli-cold | 788.5 | 182.8 | -76.8% | 795.2 | 185.3 | -76.7% |
| fhir | broad-term | mcp | 69.0 | 59.5 | -13.8% | 72.8 | 61.4 | -15.6% |
| fhir | exact-symbol | cli | 60.2 | 48.8 | -19.0% | 85.4 | 78.5 | -8.1% |
| fhir | exact-symbol | cli-cold | 693.0 | 160.9 | -76.8% | 833.6 | 194.7 | -76.6% |
| fhir | exact-symbol | mcp | 55.0 | 48.3 | -12.3% | 83.6 | 72.3 | -13.5% |
| fhir | miss | cli | 2.7 | 3.6 | +34.1% | 2.9 | 4.7 | +62.3% |
| fhir | miss | cli-cold | 21.8 | 16.2 | -26.0% | 24.5 | 19.7 | -19.6% |
| fhir | miss | mcp | 0.8 | 0.9 | +12.7% | 1.8 | 1.7 | -9.8% |
| fhir | path-filter | cli | 33.0 | 32.1 | -2.9% | 39.4 | 33.1 | -16.0% |
| fhir | path-filter | cli-cold | 683.4 | 672.0 | -1.7% | 688.3 | 676.5 | -1.7% |
| fhir | path-filter | mcp | 26.0 | 27.7 | +6.6% | 27.9 | 28.3 | +1.6% |
| fhir | rare-term | cli | 4.3 | 4.8 | +13.5% | 5.0 | 6.4 | +29.0% |
| fhir | rare-term | cli-cold | 25.2 | 21.4 | -15.0% | 28.5 | 22.4 | -21.3% |
| fhir | rare-term | mcp | 1.8 | 1.5 | -18.4% | 2.4 | 1.7 | -26.6% |
| keycloak | ambiguous-symbol | cli | 60.3 | 52.1 | -13.6% | 68.7 | 68.3 | -0.7% |
| keycloak | ambiguous-symbol | cli-cold | 650.0 | 235.9 | -63.7% | 659.5 | 246.9 | -62.6% |
| keycloak | ambiguous-symbol | mcp | 57.1 | 48.3 | -15.4% | 60.9 | 50.1 | -17.7% |
| keycloak | behaviour | cli | 36.5 | 29.5 | -19.1% | 56.3 | 47.8 | -15.1% |
| keycloak | behaviour | cli-cold | 411.3 | 139.2 | -66.2% | 493.2 | 144.6 | -70.7% |
| keycloak | behaviour | mcp | 29.2 | 26.1 | -10.7% | 46.0 | 40.1 | -13.0% |
| keycloak | broad-term | cli | 19.2 | 20.1 | +4.9% | 22.4 | 25.5 | +13.8% |
| keycloak | broad-term | cli-cold | 278.1 | 97.2 | -65.0% | 285.9 | 102.0 | -64.3% |
| keycloak | broad-term | mcp | 15.7 | 13.9 | -11.8% | 16.2 | 16.8 | +3.8% |
| keycloak | exact-symbol | cli | 28.2 | 24.8 | -12.2% | 80.4 | 68.1 | -15.4% |
| keycloak | exact-symbol | cli-cold | 336.9 | 105.6 | -68.6% | 597.9 | 160.9 | -73.1% |
| keycloak | exact-symbol | mcp | 23.6 | 19.3 | -18.4% | 75.4 | 64.4 | -14.7% |
| keycloak | miss | cli | 20.4 | 19.3 | -5.3% | 22.6 | 23.2 | +2.8% |
| keycloak | miss | cli-cold | 45.4 | 44.4 | -2.0% | 52.1 | 45.7 | -12.1% |
| keycloak | miss | mcp | 12.8 | 13.7 | +6.3% | 15.7 | 14.1 | -10.1% |
| keycloak | path-filter | cli | 18.9 | 20.0 | +6.1% | 22.7 | 24.6 | +8.6% |
| keycloak | path-filter | cli-cold | 265.1 | 264.8 | -0.1% | 270.8 | 269.3 | -0.6% |
| keycloak | path-filter | mcp | 14.4 | 15.9 | +11.0% | 17.2 | 16.7 | -2.7% |
| keycloak | rare-term | cli | 18.5 | 18.9 | +2.1% | 20.6 | 21.0 | +2.0% |
| keycloak | rare-term | cli-cold | 51.2 | 47.1 | -8.2% | 51.6 | 49.7 | -3.6% |
| keycloak | rare-term | mcp | 13.3 | 12.4 | -6.3% | 15.4 | 15.4 | -0.2% |
| kubernetes | ambiguous-symbol | cli | 50.3 | 37.1 | -26.4% | 54.7 | 41.1 | -24.9% |
| kubernetes | ambiguous-symbol | cli-cold | 865.9 | 236.8 | -72.7% | 870.6 | 240.7 | -72.4% |
| kubernetes | ambiguous-symbol | mcp | 45.6 | 36.3 | -20.3% | 50.0 | 40.2 | -19.6% |
| kubernetes | behaviour | cli | 57.5 | 52.8 | -8.2% | 61.4 | 67.6 | +10.1% |
| kubernetes | behaviour | cli-cold | 677.2 | 199.3 | -70.6% | 689.8 | 202.8 | -70.6% |
| kubernetes | behaviour | mcp | 56.2 | 50.3 | -10.4% | 57.9 | 56.8 | -1.9% |
| kubernetes | broad-term | cli | 40.3 | 35.7 | -11.4% | 41.8 | 36.6 | -12.5% |
| kubernetes | broad-term | cli-cold | 430.3 | 126.6 | -70.6% | 445.7 | 127.4 | -71.4% |
| kubernetes | broad-term | mcp | 35.6 | 32.6 | -8.5% | 44.4 | 35.5 | -20.0% |
| kubernetes | exact-symbol | cli | 40.6 | 36.8 | -9.3% | 55.8 | 47.7 | -14.4% |
| kubernetes | exact-symbol | cli-cold | 432.0 | 131.3 | -69.6% | 584.5 | 166.1 | -71.6% |
| kubernetes | exact-symbol | mcp | 36.4 | 28.7 | -21.1% | 50.3 | 42.6 | -15.3% |
| kubernetes | miss | cli | 33.7 | 32.7 | -3.2% | 36.3 | 40.4 | +11.3% |
| kubernetes | miss | cli-cold | 54.8 | 50.9 | -7.2% | 58.3 | 53.8 | -7.7% |
| kubernetes | miss | mcp | 23.6 | 22.4 | -5.1% | 33.1 | 24.2 | -26.9% |
| kubernetes | path-filter | cli | 32.3 | 31.4 | -2.9% | 34.5 | 37.9 | +10.0% |
| kubernetes | path-filter | cli-cold | 483.1 | 476.7 | -1.3% | 492.9 | 480.2 | -2.6% |
| kubernetes | path-filter | mcp | 28.0 | 27.1 | -3.4% | 30.0 | 32.8 | +9.3% |
| kubernetes | rare-term | cli | 32.1 | 33.9 | +5.8% | 41.2 | 39.7 | -3.6% |
| kubernetes | rare-term | cli-cold | 53.9 | 47.9 | -11.2% | 60.0 | 50.8 | -15.2% |
| kubernetes | rare-term | mcp | 28.1 | 23.9 | -14.9% | 29.3 | 30.4 | +3.9% |
| linux | ambiguous-symbol | cli | 114.1 | 106.6 | -6.6% | 128.9 | 134.8 | +4.6% |
| linux | ambiguous-symbol | cli-cold | 1595.0 | 482.4 | -69.8% | 1616.5 | 484.1 | -70.1% |
| linux | ambiguous-symbol | mcp | 115.4 | 97.0 | -15.9% | 124.2 | 100.9 | -18.8% |
| linux | behaviour | cli | 175.8 | 137.5 | -21.8% | 279.1 | 177.7 | -36.4% |
| linux | behaviour | cli-cold | 2701.8 | 597.9 | -77.9% | 3630.3 | 886.7 | -75.6% |
| linux | behaviour | mcp | 184.7 | 142.0 | -23.1% | 294.7 | 184.2 | -37.5% |
| linux | broad-term | cli | 116.2 | 115.1 | -0.9% | 116.9 | 123.8 | +5.9% |
| linux | broad-term | cli-cold | 1885.3 | 561.6 | -70.2% | 1906.5 | 575.5 | -69.8% |
| linux | broad-term | mcp | 121.6 | 96.5 | -20.6% | 125.0 | 100.7 | -19.5% |
| linux | exact-symbol | cli | 147.8 | 110.7 | -25.1% | 664.7 | 527.5 | -20.6% |
| linux | exact-symbol | cli-cold | 2812.4 | 690.8 | -75.4% | 4323.6 | 1153.7 | -73.3% |
| linux | exact-symbol | mcp | 158.8 | 112.3 | -29.2% | 675.3 | 631.9 | -6.4% |
| linux | miss | cli | 114.7 | 104.4 | -8.9% | 121.9 | 106.9 | -12.3% |
| linux | miss | cli-cold | 146.7 | 140.3 | -4.3% | 161.7 | 151.9 | -6.1% |
| linux | miss | mcp | 116.6 | 95.6 | -18.1% | 129.7 | 113.4 | -12.6% |
| linux | path-filter | cli | 117.5 | 109.2 | -7.1% | 121.0 | 115.5 | -4.6% |
| linux | path-filter | cli-cold | 2504.1 | 2531.8 | +1.1% | 2524.6 | 2811.6 | +11.4% |
| linux | path-filter | mcp | 117.4 | 99.8 | -15.0% | 123.0 | 106.1 | -13.8% |
| linux | rare-term | cli | 120.0 | 103.4 | -13.9% | 123.0 | 108.7 | -11.7% |
| linux | rare-term | cli-cold | 145.4 | 140.8 | -3.2% | 153.0 | 146.7 | -4.1% |
| linux | rare-term | mcp | 113.8 | 98.6 | -13.3% | 117.7 | 100.9 | -14.3% |

## Index

| Corpus | Base bytes | Branch bytes | Change | Base wall s | Branch wall s | Change |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| fhir | 451,624,960 | 451,624,960 | +0.0% | 100.4 | 97.1 | -3.2% |
| linux | 2,570,444,800 | 2,570,444,800 | +0.0% | 287.0 | 289.3 | +0.8% |
| kubernetes | 610,197,504 | 610,197,504 | +0.0% | 49.4 | 50.5 | +2.2% |
| keycloak | 250,376,192 | 250,376,192 | +0.0% | 27.4 | 26.4 | -3.6% |
