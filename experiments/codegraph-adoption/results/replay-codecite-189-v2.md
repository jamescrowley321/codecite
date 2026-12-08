**Quick tier** (the gate run): a losing pair is rerun on the full tier, at more epochs, before it blocks. The gate is Claude Code's panel; pi's models are reported beside it.

**Task: `replay-codecite-189-v2`**

Gate: any sure drop in pass rate, or time more than 25% up, is a loss; tokens are reported, never a loss (docs/design.md, Success criteria).

| model | arm | runs | used tool | pass | fails | timeouts | sandbox errors | median tokens | median time | verdict |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 5 | 4/5 | 60% | 2 | 0 | 0 | 2,275,818 | 249s |  |
| claude-code/claude-haiku-5-5 | codecite | 5 | 1/5 | 60% | 2 | 0 | 0 | 708,042 | 175s | vs baseline: not measured (codecite used in 1 of 5 runs) |
| claude-code/claude-haiku-5-5 | codegraph | 5 | 1/5 | 80% | 1 | 0 | 0 | 2,179,273 | 197s | vs baseline: not measured (codegraph used in 1 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 1 of 5 runs, codecite used in 1 of 5 runs), reported, not gated |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 5 | 5/5 | 40% | 3 | 1 | 0 | 2,034,025 | 385s | vs baseline: reported, not gated (pass -80%..+40%, tokens -48%..+4%, time -36%..+158%); vs codecite: not measured (codecite used in 1 of 5 runs), reported, not gated; vs codegraph: reported, not gated (pass -80%..+20%, tokens -46%..+84%, time -33%..+260%) |
| claude-code/claude-haiku-5-5 | codecite-directive | 5 | 5/5 | 100% | 0 | 0 | 0 | 1,208,433 | 200s | vs baseline: reported, not gated (pass +0%..+80%, tokens -62%..-10%, time -66%..+103%); vs codecite: reported, not gated (pass +0%..+80%, tokens -39%..+181%, time -27%..+270%); vs codegraph: reported, not gated (pass +0%..+60%, tokens -54%..+49%, time -62%..+142%); vs codegraph-nohook: reported, not gated (pass +20%..+100%, tokens -51%..+5%, time -74%..+34%) |
| claude-code/claude-opus-5-5 | baseline | 5 | 5/5 | 80% | 1 | 1 | 0 | 717,254 | 155s |  |
| claude-code/claude-opus-5-5 | codecite | 5 | 5/5 | 100% | 0 | 0 | 0 | 841,340 | 156s | vs baseline: no loss (pass +0%..+60%, tokens -15%..+30%, time -74%..+14%) |
| claude-code/claude-opus-5-5 | codegraph | 5 | 0/5 | 100% | 0 | 0 | 0 | 956,909 | 158s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | codegraph-nohook | 5 | 0/5 | 100% | 0 | 0 | 0 | 911,379 | 166s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codegraph: not measured (codegraph used in 0 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | codecite-directive | 5 | 5/5 | 60% | 2 | 2 | 0 | 1,004,736 | 429s | vs baseline: reported, not gated (pass -80%..+40%, tokens -40%..+86%, time -29%..+297%); vs codecite: reported, not gated (pass -80%..+0%, tokens -49%..+59%, time +4%..+306%); vs codegraph: reported, not gated (pass -80%..+0%, tokens -55%..+40%, time -5%..+284%); vs codegraph-nohook: reported, not gated (pass -80%..+0%, tokens -53%..+46%, time -1%..+280%) |
| claude-code/claude-sonnet-5-5 | baseline | 5 | 5/5 | 100% | 0 | 0 | 0 | 533,840 | 101s |  |
| claude-code/claude-sonnet-5-5 | codecite | 5 | 5/5 | 60% | 2 | 1 | 0 | 645,778 | 115s | vs baseline: no loss (pass -80%..+0%, tokens -28%..+91%, time -79%..+500%) |
| claude-code/claude-sonnet-5-5 | codegraph | 5 | 0/5 | 60% | 2 | 1 | 0 | 712,405 | 125s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 5 | 0/5 | 60% | 2 | 0 | 0 | 603,047 | 100s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codegraph: not measured (codegraph used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | codecite-directive | 5 | 5/5 | 100% | 0 | 0 | 0 | 718,650 | 113s | vs baseline: reported, not gated (pass +0%..+0%, tokens -38%..+93%, time -81%..+40%); vs codecite: reported, not gated (pass +0%..+80%, tokens -49%..+59%, time -81%..+24%); vs codegraph: reported, not gated (pass +0%..+80%, tokens -54%..+81%, time -81%..+98%); vs codegraph-nohook: reported, not gated (pass +0%..+80%, tokens -45%..+189%, time -48%..+126%) |

Medians from the transcripts, and the upstream providers that served the model calls:

| model | arm | turns | output tokens | model time | other time | decode rate | normalised time | providers |
|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 37 | 38,292 | 165s | 84s | 238 tok/s | 352s | - |
| claude-code/claude-haiku-5-5 | codecite | 15 | 23,585 | 117s | 10s | 253 tok/s | 179s | - |
| claude-code/claude-haiku-5-5 | codegraph | 31 | 31,806 | 135s | 39s | 237 tok/s | 265s | - |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 35 | 28,668 | 301s | 65s | 95 tok/s | 284s | - |
| claude-code/claude-haiku-5-5 | codecite-directive | 24 | 27,966 | 124s | 53s | 237 tok/s | 237s | - |
| claude-code/claude-opus-5-5 | baseline | 19 | 12,113 | 96s | 55s | 129 tok/s | 155s | - |
| claude-code/claude-opus-5-5 | codecite | 19 | 12,017 | 94s | 58s | 128 tok/s | 157s | - |
| claude-code/claude-opus-5-5 | codegraph | 21 | 12,707 | 101s | 60s | 125 tok/s | 159s | - |
| claude-code/claude-opus-5-5 | codegraph-nohook | 23 | 13,322 | 105s | 60s | 126 tok/s | 166s | - |
| claude-code/claude-opus-5-5 | codecite-directive | 25 | 13,176 | 109s | 54s | 125 tok/s | 178s | - |
| claude-code/claude-sonnet-5-5 | baseline | 18 | 9,147 | 60s | 41s | 154 tok/s | 127s | - |
| claude-code/claude-sonnet-5-5 | codecite | 19 | 8,139 | 62s | 47s | 139 tok/s | 125s | - |
| claude-code/claude-sonnet-5-5 | codegraph | 23 | 8,709 | 64s | 51s | 156 tok/s | 143s | - |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 20 | 8,418 | 55s | 45s | 156 tok/s | 124s | - |
| claude-code/claude-sonnet-5-5 | codecite-directive | 21 | 9,611 | 65s | 52s | 156 tok/s | 139s | - |

95% intervals, second arm against the first (* wholly past the gate's margin on either side of 0 for pass and time, outside 5% either side for the rest; tokens are never starred):

| model | arms | pass | tokens | time | turns | output tokens | model time | other time | decode rate | normalised time |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codecite vs baseline | -60..+60 pts | -76%..-15% | -71%..+14% | -66%..-9% * | -48%..-15% * | -78%..+62% * | -90%..+1% * | -67%..+234% * | -56%..-22% * |
| claude-code/claude-haiku-5-5 | codegraph vs baseline | -40..+80 pts | -55%..+11% | -67%..+127% | -50%..+16% * | -30%..+11% * | -75%..+196% * | -79%..+8% * | -76%..+213% * | -35%..+10% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs baseline | -80..+40 pts | -48%..+4% | -36%..+158% | -34%..+23% * | -99%..-0% * | -44%..+150% * | -36%..+274% * | -63%..+27% * | -30%..+24% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs baseline | +0..+80 pts | -62%..-10% | -66%..+103% | -47%..+10% * | -43%..-2% * | -77%..+180% * | -82%..+47% * | -78%..+213% * | -46%..-2% * |
| claude-code/claude-haiku-5-5 | codegraph vs codecite | -40..+80 pts | -29%..+225% | -28%..+272% | -28%..+164% * | +2%..+54% * | -49%..+316% * | -59%..+528% * | -77%..+199% * | -9%..+69% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs codecite | -80..+40 pts | +0%..+222% | +10%..+453% | -7%..+185% * | -98%..+39% * | +12%..+242% * | +1%..+2202% * | -64%..+19% * | +1%..+141% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codecite | +0..+80 pts | -39%..+181% | -27%..+270% | -24%..+154% * | -20%..+39% * | -53%..+293% * | -73%..+672% * | -79%..+198% * | -14%..+60% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs codegraph | -80..+20 pts | -46%..+84% | -33%..+260% | -27%..+95% * | -98%..+3% * | -55%..+145% * | +4%..+732% * | -63%..+136% * | -3%..+63% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codegraph | +0..+60 pts | -54%..+49% | -62%..+142% | -41%..+74% * | -28%..+1% * | -74%..+241% * | -66%..+202% * | -78%..+310% * | -29%..+8% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codegraph-nohook | +20..+100 pts * | -51%..+5% | -74%..+34% | -46%..+32% * | -21%..+4867% * | -70%..+110% * | -90%..+19% * | -61%..+170% * | -45%..+1% * |
| claude-code/claude-opus-5-5 | codecite vs baseline | +0..+60 pts | -15%..+30% | -74%..+14% | -24%..+16% * | -10%..+2430% * | -11%..+8% * | -7%..+45% * | -2%..+2% | -5%..+14% * |
| claude-code/claude-opus-5-5 | codegraph vs baseline | +0..+60 pts | -8%..+73% | -74%..+24% | -16%..+42% * | -10%..+2575% * | -8%..+21% * | -4%..+56% * | -4%..+0% | -1%..+23% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs baseline | +0..+60 pts | -8%..+72% | -73%..+16% | -8%..+53% * | -1%..+2705% * | -0%..+21% * | -15%..+22% * | -4%..+1% | -7%..+15% * |
| claude-code/claude-opus-5-5 | codecite-directive vs baseline | -80..+40 pts | -40%..+86% | -29%..+297% | -26%..+63% * | -98%..+2674% * | +5%..+45% * | -24%..+538% * | -6%..+0% * | +5%..+183% * |
| claude-code/claude-opus-5-5 | codegraph vs codecite | +0..+0 pts | -6%..+47% | -10%..+24% | -5%..+42% * | -9%..+19% * | -6%..+23% * | -26%..+48% * | -5%..-0% | -10%..+21% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs codecite | +0..+0 pts | -5%..+46% | -7%..+16% | +5%..+53% * | -2%..+22% * | +2%..+25% * | -26%..+10% * | -4%..-0% | -9%..+16% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codecite | -80..+0 pts | -49%..+59% | +4%..+306% | -26%..+63% * | -98%..+39% * | +6%..+49% * | -33%..+478% * | -5%..+0% * | +1%..+183% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs codegraph | +0..+0 pts | -26%..+29% | -16%..+13% | -15%..+38% * | -7%..+21% * | -9%..+20% * | -33%..+6% * | -1%..+2% | -15%..+11% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codegraph | -80..+0 pts | -55%..+40% | -5%..+284% | -33%..+48% * | -98%..+32% * | -5%..+42% * | -41%..+463% * | -4%..+2% | -6%..+171% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codegraph-nohook | -80..+0 pts | -53%..+46% | -1%..+280% | -39%..+35% * | -98%..+25% * | -7%..+38% * | -25%..+457% * | -4%..+2% | -4%..+166% * |
| claude-code/claude-sonnet-5-5 | codecite vs baseline | -80..+0 pts | -28%..+91% | -79%..+500% | -5%..+46% * | -97%..-0% * | -76%..+286% * | -86%..+38% * | -79%..+287% * | -69%..+13% * |
| claude-code/claude-sonnet-5-5 | codegraph vs baseline | -80..+0 pts | -37%..+89% | -81%..+500% | -22%..+77% * | -96%..+26% * | -78%..+31% * | -84%..+51% * | -11%..+319% * | -65%..+34% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs baseline | -80..+0 pts | -53%..+40% | -83%..+39% | -44%..+54% * | -30%..-0% * | -78%..+25% * | -86%..+76% * | -25%..+315% * | -69%..+22% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs baseline | +0..+0 pts | -38%..+93% | -81%..+40% | -28%..+62% * | -22%..+13% * | -76%..+25% * | -87%..+78% * | -14%..+313% * | -66%..+27% * |
| claude-code/claude-sonnet-5-5 | codegraph vs codecite | -60..+60 pts | -44%..+56% | -79%..+425% | -35%..+42% * | -95%..+2822% * | -72%..+20% * | -79%..+48% * | -2%..+389% * | -36%..+44% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs codecite | -60..+60 pts | -61%..+12% | -83%..+17% | -47%..+28% * | -21%..+2725% * | -76%..+22% * | -78%..+52% * | -17%..+390% * | -44%..+23% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codecite | +0..+80 pts | -49%..+59% | -81%..+24% | -41%..+22% * | -12%..+3125% * | -72%..+22% * | -85%..+54% * | -5%..+389% * | -41%..+31% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs codegraph | -60..+60 pts | -65%..+44% | -83%..+77% | -57%..+43% * | -27%..+2139% * | -39%..+19% * | -79%..+365% * | -26%..+9% * | -51%..+55% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codegraph | +0..+80 pts | -54%..+81% | -81%..+98% | -46%..+50% * | -18%..+2456% * | -30%..+37% * | -86%..+433% * | -15%..+9% * | -48%..+75% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codegraph-nohook | +0..+80 pts | -45%..+189% | -48%..+126% | -42%..+110% * | -15%..+50% * | -20%..+64% * | -85%..+396% * | -15%..+34% * | -41%..+99% * |

What CodeGraph's prompt hook injected, medians per run (tokens are bytes / 4, an estimate); tier is how many runs reached each tier at most:

| model | arm | hook runs | tier | bytes | tokens added (est.) |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codegraph | 1 | high 5 | 9,263 | 2,316 |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 1 | none 5 | 0 | 0 |
| claude-code/claude-opus-5-5 | codegraph | 1 | high 5 | 9,263 | 2,316 |
| claude-code/claude-opus-5-5 | codegraph-nohook | 1 | none 5 | 0 | 0 |
| claude-code/claude-sonnet-5-5 | codegraph | 1 | high 5 | 9,263 | 2,316 |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 1 | none 5 | 0 | 0 |

Calls that read or search files, median per run (does the tool displace them?):

| model | arm | Read | Grep | Glob | Bash |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 3 | 0 | 0 | 22 |
| claude-code/claude-haiku-5-5 | codecite | 5 | 0 | 0 | 9 |
| claude-code/claude-haiku-5-5 | codegraph | 7 | 1 | 0 | 13 |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 6 | 2 | 0 | 16 |
| claude-code/claude-haiku-5-5 | codecite-directive | 6 | 0 | 0 | 12 |
| claude-code/claude-opus-5-5 | baseline | 0 | 0 | 0 | 19 |
| claude-code/claude-opus-5-5 | codecite | 0 | 0 | 0 | 19 |
| claude-code/claude-opus-5-5 | codegraph | 0 | 0 | 0 | 20 |
| claude-code/claude-opus-5-5 | codegraph-nohook | 0 | 0 | 0 | 23 |
| claude-code/claude-opus-5-5 | codecite-directive | 0 | 0 | 0 | 25 |
| claude-code/claude-sonnet-5-5 | baseline | 1 | 1 | 0 | 14 |
| claude-code/claude-sonnet-5-5 | codecite | 2 | 1 | 0 | 16 |
| claude-code/claude-sonnet-5-5 | codegraph | 3 | 1 | 0 | 18 |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 0 | 0 | 0 | 20 |
| claude-code/claude-sonnet-5-5 | codecite-directive | 2 | 1 | 0 | 18 |

replay-codecite-189-v2, arms adoption: 3 models, 5 epochs per sample, at most 5 sandboxes: Inspect ran 66 min (exit 0).
