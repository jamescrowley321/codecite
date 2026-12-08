**Quick tier** (the gate run): a losing pair is rerun on the full tier, at more epochs, before it blocks. The gate is Claude Code's panel; pi's models are reported beside it.

**Task: `replay-terraform-provider-descope-75-v2`**

Gate: any sure drop in pass rate, or time more than 25% up, is a loss; tokens are reported, never a loss (docs/design.md, Success criteria).

| model | arm | runs | used tool | pass | fails | timeouts | sandbox errors | median tokens | median time | verdict |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 5 | 0/5 | 20% | 4 | 0 | 0 | 317,230 | 102s |  |
| claude-code/claude-haiku-5-5 | codecite | 5 | 5/5 | 20% | 4 | 0 | 0 | 509,251 | 264s | vs baseline: no loss (pass -40%..+40%, tokens +10%..+120%, time -69%..+217%) |
| claude-code/claude-haiku-5-5 | codegraph | 5 | 3/5 | 100% | 0 | 0 | 0 | 409,958 | 113s | vs baseline: reported, not gated (pass +40%..+100%, tokens -11%..+69%, time -66%..+28%); vs codecite: reported, not gated (pass +40%..+100%, tokens -41%..+6%, time -67%..+28%) |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 5 | 5/5 | 100% | 0 | 0 | 0 | 529,107 | 137s | vs baseline: reported, not gated (pass +40%..+100%, tokens +2%..+129%, time -61%..+244%); vs codecite: reported, not gated (pass +40%..+100%, tokens -28%..+45%, time -59%..+253%); vs codegraph: reported, not gated (pass +0%..+0%, tokens -13%..+76%, time +4%..+219%) |
| claude-code/claude-haiku-5-5 | codecite-directive | 5 | 5/5 | 40% | 3 | 0 | 0 | 575,238 | 106s | vs baseline: reported, not gated (pass -40%..+80%, tokens -11%..+207%, time -68%..+248%); vs codecite: reported, not gated (pass -40%..+80%, tokens -38%..+91%, time -67%..+43%); vs codegraph: reported, not gated (pass -100%..-20%, tokens -21%..+138%, time -21%..+215%); vs codegraph-nohook: reported, not gated (pass -100%..-20%, tokens -39%..+84%, time -70%..+161%) |
| claude-code/claude-opus-5-5 | baseline | 5 | 0/5 | 100% | 0 | 0 | 0 | 192,122 | 483s |  |
| claude-code/claude-opus-5-5 | codecite | 5 | 0/5 | 100% | 0 | 0 | 0 | 242,430 | 293s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-opus-5-5 | codegraph | 5 | 0/5 | 100% | 0 | 0 | 0 | 212,689 | 175s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs, codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | codegraph-nohook | 5 | 0/5 | 100% | 0 | 0 | 0 | 198,819 | 143s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs, codecite used in 0 of 5 runs), reported, not gated; vs codegraph: not measured (codegraph used in 0 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | codecite-directive | 5 | 0/5 | 100% | 0 | 0 | 0 | 179,973 | 147s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codegraph: not measured (codecite used in 0 of 5 runs, codegraph used in 0 of 5 runs), reported, not gated; vs codegraph-nohook: not measured (codecite used in 0 of 5 runs, codegraph used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | baseline | 5 | 0/5 | 80% | 1 | 0 | 0 | 114,298 | 84s |  |
| claude-code/claude-sonnet-5-5 | codecite | 5 | 0/5 | 80% | 1 | 0 | 0 | 167,282 | 68s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-sonnet-5-5 | codegraph | 5 | 0/5 | 100% | 0 | 0 | 0 | 187,783 | 81s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs, codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 5 | 0/5 | 80% | 1 | 0 | 0 | 142,905 | 69s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs, codecite used in 0 of 5 runs), reported, not gated; vs codegraph: not measured (codegraph used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | codecite-directive | 5 | 0/5 | 80% | 1 | 0 | 0 | 130,281 | 72s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codegraph: not measured (codecite used in 0 of 5 runs, codegraph used in 0 of 5 runs), reported, not gated; vs codegraph-nohook: not measured (codecite used in 0 of 5 runs, codegraph used in 0 of 5 runs), reported, not gated |

Medians from the transcripts, and the upstream providers that served the model calls:

| model | arm | turns | output tokens | model time | other time | decode rate | normalised time | providers |
|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 14 | 10,680 | 57s | 61s | 228 tok/s | 172s | - |
| claude-code/claude-haiku-5-5 | codecite | 17 | 10,583 | 228s | 51s | 52 tok/s | 154s | - |
| claude-code/claude-haiku-5-5 | codegraph | 12 | 8,464 | 39s | 78s | 230 tok/s | 158s | - |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 13 | 11,444 | 67s | 90s | 229 tok/s | 200s | - |
| claude-code/claude-haiku-5-5 | codecite-directive | 16 | 12,227 | 56s | 62s | 218 tok/s | 164s | - |
| claude-code/claude-opus-5-5 | baseline | 10 | 5,053 | 412s | 72s | 12 tok/s | 254s | - |
| claude-code/claude-opus-5-5 | codecite | 9 | 4,537 | 234s | 85s | 24 tok/s | 247s | - |
| claude-code/claude-opus-5-5 | codegraph | 9 | 4,723 | 52s | 123s | 96 tok/s | 285s | - |
| claude-code/claude-opus-5-5 | codegraph-nohook | 10 | 5,094 | 55s | 89s | 95 tok/s | 267s | - |
| claude-code/claude-opus-5-5 | codecite-directive | 9 | 4,921 | 52s | 88s | 96 tok/s | 259s | - |
| claude-code/claude-sonnet-5-5 | baseline | 8 | 3,003 | 23s | 59s | 133 tok/s | 84s | - |
| claude-code/claude-sonnet-5-5 | codecite | 8 | 2,981 | 20s | 48s | 146 tok/s | 70s | - |
| claude-code/claude-sonnet-5-5 | codegraph | 9 | 3,025 | 24s | 60s | 128 tok/s | 82s | - |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 9 | 3,004 | 24s | 45s | 129 tok/s | 67s | - |
| claude-code/claude-sonnet-5-5 | codecite-directive | 9 | 2,611 | 21s | 53s | 129 tok/s | 72s | - |

95% intervals, second arm against the first (* wholly past the gate's margin on either side of 0 for pass and time, outside 5% either side for the rest; tokens are never starred):

| model | arms | pass | tokens | time | turns | output tokens | model time | other time | decode rate | normalised time |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codecite vs baseline | -40..+40 pts | +10%..+120% | -69%..+217% | -12%..+50% * | -21%..+26% * | -80%..+520% * | -52%..+41% * | -81%..+333% * | -26%..+24% * |
| claude-code/claude-haiku-5-5 | codegraph vs baseline | +40..+100 pts * | -11%..+69% | -66%..+28% | -29%..+0% * | -36%..+1% * | -85%..+5% * | -28%..+83% * | -5%..+429% * | -23%..+11% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs baseline | +40..+100 pts * | +2%..+129% | -61%..+244% | -24%..+42% * | -24%..+51% * | -80%..+414% * | -19%..+111% * | -79%..+426% * | -4%..+42% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs baseline | -40..+80 pts | -11%..+207% | -68%..+248% | -14%..+71% * | -22%..+70% * | -81%..+367% * | -43%..+63% * | -70%..+402% * | -21%..+56% * |
| claude-code/claude-haiku-5-5 | codegraph vs codecite | +40..+100 pts * | -41%..+6% | -67%..+28% | -43%..-8% * | -32%..-12% * | -85%..-16% * | -19%..+120% * | -2%..+427% * | -21%..+18% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs codecite | +40..+100 pts * | -28%..+45% | -59%..+253% | -38%..+27% * | -23%..+44% * | -85%..+387% * | -1%..+155% * | -77%..+425% * | +0%..+51% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codecite | -40..+80 pts | -38%..+91% | -67%..+43% | -29%..+46% * | -20%..+70% * | -83%..+28% * | -23%..+102% * | -8%..+426% * | -18%..+73% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs codegraph | +0..+0 pts | -13%..+76% | +4%..+219% | +0%..+58% * | -4%..+80% * | -10%..+557% * | -35%..+63% * | -79%..+5% * | +7%..+45% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codegraph | -100..-20 pts * | -21%..+138% | -21%..+215% | +0%..+100% * | +0%..+112% * | +2%..+581% * | -43%..+18% * | -70%..+6% * | -9%..+69% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codegraph-nohook | -100..-20 pts * | -39%..+84% | -70%..+161% | -21%..+85% * | -32%..+65% * | -81%..+296% * | -50%..+22% * | -70%..+350% * | -29%..+34% * |
| claude-code/claude-opus-5-5 | codecite vs baseline | +0..+0 pts | -11%..+98% | -73%..+175% | -30%..+12% * | -15%..+19% * | -89%..+387% * | -35%..+52% * | -81%..+739% * | -13%..+16% * |
| claude-code/claude-opus-5-5 | codegraph vs baseline | +0..+0 pts | -3%..+59% | -73%..+144% | -20%..+12% * | -12%..+6% * | -89%..+329% * | -3%..+76% * | -80%..+786% * | -7%..+27% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs baseline | +0..+0 pts | -17%..+64% | -72%..+16% | -20%..+33% * | -10%..+14% * | -89%..+12% * | -8%..+75% * | -9%..+771% * | -4%..+21% * |
| claude-code/claude-opus-5-5 | codecite-directive vs baseline | +0..+0 pts | -17%..+37% | -80%..+183% | -18%..+20% * | -10%..+9% * | -88%..+360% * | -48%..+69% * | -79%..+786% * | -21%..+16% * |
| claude-code/claude-opus-5-5 | codegraph vs codecite | +0..+0 pts | -30%..+24% | -64%..+149% | -11%..+29% * | -19%..+10% * | -87%..+300% * | -7%..+164% * | -78%..+798% * | -6%..+25% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs codecite | +0..+0 pts | -34%..+16% | -71%..+23% | -11%..+43% * | -13%..+20% * | -87%..+24% * | -19%..+90% * | -9%..+789% * | -3%..+21% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codecite | +0..+0 pts | -37%..+5% | -71%..+170% | -10%..+33% * | -16%..+12% * | -87%..+408% * | -47%..+89% * | -78%..+795% * | -20%..+19% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs codegraph | +0..+0 pts | -25%..+17% | -61%..+105% | -11%..+33% * | -3%..+15% * | -77%..+350% * | -30%..+12% * | -78%..+376% * | -14%..+13% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codegraph | +0..+0 pts | -26%..+12% | -61%..+175% | -10%..+33% * | -3%..+7% * | -79%..+714% * | -63%..+24% * | -89%..+384% * | -28%..+8% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codegraph-nohook | +0..+0 pts | -25%..+20% | -59%..+228% | -25%..+20% * | -10%..+8% * | -78%..+668% * | -49%..+36% * | -88%..+344% * | -24%..+10% * |
| claude-code/claude-sonnet-5-5 | codecite vs baseline | -40..+40 pts | +23%..+114% | -72%..+177% | -12%..+38% * | -10%..+10% * | -20%..+9% * | -94%..+1497% * | -0%..+19% * | -69%..+177% * |
| claude-code/claude-sonnet-5-5 | codegraph vs baseline | +0..+60 pts | +0%..+90% | -41%..+232% | -33%..+25% * | -9%..+10% * | -16%..+18% * | -46%..+1921% * | -8%..+9% * | -39%..+226% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs baseline | -40..+40 pts | +9%..+44% | -64%..+183% | +0%..+25% * | -9%..+23% * | -5%..+20% * | -93%..+1418% * | -8%..+8% * | -62%..+166% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs baseline | -40..+40 pts | -16%..+41% | -76%..+196% | -22%..+25% * | -21%..+2% * | -28%..+5% * | -94%..+1662% * | -7%..+12% * | -74%..+184% * |
| claude-code/claude-sonnet-5-5 | codegraph vs codecite | +0..+60 pts | -37%..+34% | -44%..+247% | -33%..+29% * | -8%..+10% * | -9%..+32% * | -50%..+1656% * | -17%..+1% * | -43%..+221% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs codecite | -40..+40 pts | -41%..+2% | -55%..+196% | -18%..+29% * | -9%..+24% * | -4%..+30% * | -91%..+1218% * | -16%..-1% * | -55%..+162% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codecite | -40..+40 pts | -48%..-2% | -70%..+209% | -22%..+29% * | -21%..+2% * | -25%..+18% * | -93%..+1430% * | -15%..+6% * | -69%..+180% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs codegraph | -60..+0 pts | -34%..+24% | -63%..+12% | -11%..+50% * | -9%..+22% * | -11%..+24% * | -93%..+17% * | -9%..+11% * | -61%..+15% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codegraph | -60..+0 pts | -48%..+24% | -75%..+16% | -22%..+67% * | -21%..+1% * | -32%..+5% * | -94%..+24% * | -9%..+14% * | -73%..+13% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codegraph-nohook | -40..+40 pts | -32%..+15% | -71%..+139% | -22%..+12% * | -29%..+1% * | -31%..+0% * | -93%..+1182% * | -9%..+15% * | -67%..+126% * |

What CodeGraph's prompt hook injected, medians per run (tokens are bytes / 4, an estimate); tier is how many runs reached each tier at most:

| model | arm | hook runs | tier | bytes | tokens added (est.) |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codegraph | 1 | high 5 | 9,245 | 2,311 |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 1 | none 5 | 0 | 0 |
| claude-code/claude-opus-5-5 | codegraph | 1 | high 5 | 9,245 | 2,311 |
| claude-code/claude-opus-5-5 | codegraph-nohook | 1 | none 5 | 0 | 0 |
| claude-code/claude-sonnet-5-5 | codegraph | 1 | high 5 | 9,245 | 2,311 |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 1 | none 5 | 0 | 0 |

Calls that read or search files, median per run (does the tool displace them?):

| model | arm | Read | Grep | Glob | Bash |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 0 | 0 | 0 | 12 |
| claude-code/claude-haiku-5-5 | codecite | 3 | 0 | 0 | 13 |
| claude-code/claude-haiku-5-5 | codegraph | 0 | 0 | 0 | 10 |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 1 | 0 | 0 | 12 |
| claude-code/claude-haiku-5-5 | codecite-directive | 3 | 0 | 0 | 10 |
| claude-code/claude-opus-5-5 | baseline | 0 | 0 | 0 | 10 |
| claude-code/claude-opus-5-5 | codecite | 0 | 0 | 0 | 8 |
| claude-code/claude-opus-5-5 | codegraph | 0 | 0 | 0 | 8 |
| claude-code/claude-opus-5-5 | codegraph-nohook | 0 | 0 | 0 | 10 |
| claude-code/claude-opus-5-5 | codecite-directive | 0 | 0 | 0 | 9 |
| claude-code/claude-sonnet-5-5 | baseline | 0 | 0 | 0 | 8 |
| claude-code/claude-sonnet-5-5 | codecite | 0 | 0 | 0 | 7 |
| claude-code/claude-sonnet-5-5 | codegraph | 0 | 0 | 0 | 8 |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 0 | 0 | 0 | 8 |
| claude-code/claude-sonnet-5-5 | codecite-directive | 0 | 0 | 0 | 8 |

replay-terraform-provider-descope-75-v2, arms adoption: 3 models, 5 epochs per sample, at most 5 sandboxes: Inspect ran 46 min (exit 0).
