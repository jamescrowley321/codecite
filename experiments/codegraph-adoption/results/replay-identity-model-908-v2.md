**Quick tier** (the gate run): a losing pair is rerun on the full tier, at more epochs, before it blocks. The gate is Claude Code's panel; pi's models are reported beside it.

**Task: `replay-identity-model-908-v2`**

Gate: any sure drop in pass rate, or time more than 25% up, is a loss; tokens are reported, never a loss (docs/design.md, Success criteria).

| model | arm | runs | used tool | pass | fails | timeouts | sandbox errors | median tokens | median time | verdict |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 5 | 0/5 | 100% | 0 | 0 | 0 | 283,283 | 268s |  |
| claude-code/claude-haiku-5-5 | codecite | 5 | 5/5 | 100% | 0 | 0 | 0 | 224,561 | 268s | vs baseline: no loss (pass +0%..+0%, tokens -38%..+88%, time -41%..+170%) |
| claude-code/claude-haiku-5-5 | codegraph | 5 | 0/5 | 100% | 0 | 0 | 0 | 176,216 | 188s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs), reported, not gated |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 5 | 5/5 | 100% | 0 | 0 | 0 | 226,179 | 180s | vs baseline: reported, not gated (pass +0%..+0%, tokens -38%..+41%, time -36%..+100%); vs codecite: reported, not gated (pass +0%..+0%, tokens -58%..+70%, time -44%..+100%); vs codegraph: reported, not gated (pass +0%..+0%, tokens -11%..+148%, time -42%..+186%) |
| claude-code/claude-haiku-5-5 | codecite-directive | 5 | 5/5 | 100% | 0 | 0 | 0 | 255,954 | 212s | vs baseline: reported, not gated (pass +0%..+0%, tokens -32%..+49%, time -31%..+114%); vs codecite: reported, not gated (pass +0%..+0%, tokens -52%..+67%, time -34%..+81%); vs codegraph: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codegraph-nohook: reported, not gated (pass +0%..+0%, tokens -37%..+78%, time -60%..+74%) |
| claude-code/claude-opus-5-5 | baseline | 5 | 0/5 | 100% | 0 | 0 | 0 | 198,637 | 218s |  |
| claude-code/claude-opus-5-5 | codecite | 5 | 0/5 | 100% | 0 | 0 | 0 | 224,583 | 390s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-opus-5-5 | codegraph | 5 | 0/5 | 100% | 0 | 0 | 0 | 271,627 | 440s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs, codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | codegraph-nohook | 5 | 2/5 | 100% | 0 | 0 | 0 | 206,618 | 397s | vs baseline: not measured (codegraph used in 2 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 2 of 5 runs, codecite used in 0 of 5 runs), reported, not gated; vs codegraph: not measured (codegraph used in 2 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | codecite-directive | 5 | 0/5 | 100% | 0 | 0 | 0 | 197,014 | 270s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codegraph: not measured (codecite used in 0 of 5 runs, codegraph used in 0 of 5 runs), reported, not gated; vs codegraph-nohook: not measured (codecite used in 0 of 5 runs, codegraph used in 2 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | baseline | 5 | 0/5 | 100% | 0 | 0 | 0 | 67,509 | 46s |  |
| claude-code/claude-sonnet-5-5 | codecite | 5 | 0/5 | 100% | 0 | 0 | 0 | 99,398 | 70s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-sonnet-5-5 | codegraph | 5 | 0/5 | 100% | 0 | 0 | 0 | 67,012 | 84s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs, codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 5 | 4/5 | 100% | 0 | 0 | 0 | 76,648 | 48s | vs baseline: reported, not gated (pass +0%..+0%, tokens -12%..+52%, time -81%..+186%); vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codegraph: reported, not gated (pass +0%..+0%, tokens -15%..+60%, time -84%..+27%) |
| claude-code/claude-sonnet-5-5 | codecite-directive | 5 | 0/5 | 100% | 0 | 0 | 0 | 77,292 | 25s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codegraph: not measured (codecite used in 0 of 5 runs, codegraph used in 0 of 5 runs), reported, not gated; vs codegraph-nohook: not measured (codecite used in 0 of 5 runs), reported, not gated |

Medians from the transcripts, and the upstream providers that served the model calls:

| model | arm | turns | output tokens | model time | other time | decode rate | normalised time | providers |
|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 13 | 4,977 | 25s | 243s | 201 tok/s | 269s | - |
| claude-code/claude-haiku-5-5 | codecite | 8 | 2,960 | 15s | 253s | 196 tok/s | 268s | - |
| claude-code/claude-haiku-5-5 | codegraph | 7 | 2,348 | 12s | 176s | 192 tok/s | 188s | - |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 8 | 3,682 | 17s | 164s | 198 tok/s | 181s | - |
| claude-code/claude-haiku-5-5 | codecite-directive | 10 | 4,351 | 21s | 194s | 200 tok/s | 213s | - |
| claude-code/claude-opus-5-5 | baseline | 10 | 3,160 | 36s | 165s | 88 tok/s | 213s | - |
| claude-code/claude-opus-5-5 | codecite | 8 | 2,890 | 30s | 374s | 86 tok/s | 389s | - |
| claude-code/claude-opus-5-5 | codegraph | 10 | 3,601 | 43s | 397s | 84 tok/s | 439s | - |
| claude-code/claude-opus-5-5 | codegraph-nohook | 9 | 3,181 | 36s | 363s | 87 tok/s | 395s | - |
| claude-code/claude-opus-5-5 | codecite-directive | 9 | 3,231 | 39s | 230s | 87 tok/s | 270s | - |
| claude-code/claude-sonnet-5-5 | baseline | 4 | 1,210 | 9.4s | 38s | 135 tok/s | 48s | - |
| claude-code/claude-sonnet-5-5 | codecite | 4 | 1,101 | 9.2s | 60s | 134 tok/s | 70s | - |
| claude-code/claude-sonnet-5-5 | codegraph | 3 | 880 | 8.7s | 75s | 131 tok/s | 82s | - |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 4 | 996 | 8.7s | 41s | 135 tok/s | 49s | - |
| claude-code/claude-sonnet-5-5 | codecite-directive | 4 | 1,164 | 8.8s | 17s | 143 tok/s | 26s | - |

95% intervals, second arm against the first (* wholly past the gate's margin on either side of 0 for pass and time, outside 5% either side for the rest; tokens are never starred):

| model | arms | pass | tokens | time | turns | output tokens | model time | other time | decode rate | normalised time |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codecite vs baseline | +0..+0 pts | -38%..+88% | -41%..+170% | -54%..+0% * | -59%..+11% * | -57%..+8% * | -43%..+267% * | -4%..+8% * | -41%..+170% * |
| claude-code/claude-haiku-5-5 | codegraph vs baseline | +0..+0 pts | -57%..-10% | -40%..+89% | -62%..-30% * | -61%..-39% * | -61%..-31% * | -40%..+155% * | -12%..+2% * | -40%..+89% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs baseline | +0..+0 pts | -38%..+41% | -36%..+100% | -54%..-9% * | -53%..+5% * | -48%..+9% * | -37%..+137% * | -12%..+10% * | -36%..+99% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs baseline | +0..+0 pts | -32%..+49% | -31%..+114% | -46%..+20% * | -39%..+13% * | -38%..+11% * | -33%..+181% * | -10%..+5% * | -31%..+115% * |
| claude-code/claude-haiku-5-5 | codegraph vs codecite | +0..+0 pts | -67%..+13% | -42%..+77% | -50%..+17% * | -57%..+14% * | -56%..+12% * | -43%..+91% * | -13%..+4% * | -42%..+76% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs codecite | +0..+0 pts | -58%..+70% | -44%..+100% | -40%..+43% * | -46%..+79% * | -38%..+57% * | -45%..+103% * | -12%..+12% * | -44%..+99% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codecite | +0..+0 pts | -52%..+67% | -34%..+81% | -30%..+100% * | -31%..+112% * | -21%..+99% * | -38%..+86% * | -11%..+8% * | -34%..+80% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs codegraph | +0..+0 pts | -11%..+148% | -42%..+186% | -14%..+67% * | +0%..+91% * | -1%..+90% * | -45%..+192% * | -9%..+18% * | -42%..+185% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codegraph | +0..+0 pts | +1%..+147% | -34%..+78% | +0%..+133% * | +29%..+109% * | +23%..+121% * | -39%..+74% * | -6%..+17% * | -33%..+76% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codegraph-nohook | +0..+0 pts | -37%..+78% | -60%..+74% | -12%..+100% * | -18%..+84% * | -20%..+63% * | -62%..+82% * | -13%..+15% * | -60%..+72% * |
| claude-code/claude-opus-5-5 | codecite vs baseline | +0..+0 pts | -48%..+57% | -13%..+113% | -60%..+10% * | -58%..+14% * | -56%..+20% * | -13%..+149% * | -13%..+10% * | -14%..+113% * |
| claude-code/claude-opus-5-5 | codegraph vs baseline | +0..+0 pts | -21%..+143% | -21%..+129% | -33%..+70% * | -26%..+47% * | -28%..+72% * | -16%..+164% * | -14%..+12% * | -19%..+125% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs baseline | +0..+0 pts | -49%..+42% | -21%..+105% | -50%..+0% * | -52%..+17% * | -44%..+16% * | -20%..+143% * | -14%..+11% * | -19%..+106% * |
| claude-code/claude-opus-5-5 | codecite-directive vs baseline | +0..+0 pts | -41%..+42% | -59%..+72% | -40%..+22% * | -35%..+19% * | -42%..+32% * | -65%..+112% * | -11%..+15% * | -60%..+78% * |
| claude-code/claude-opus-5-5 | codegraph vs codecite | +0..+0 pts | -23%..+165% | -56%..+76% | -12%..+150% * | -2%..+172% * | -8%..+171% * | -63%..+86% * | -12%..+14% * | -56%..+76% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs codecite | +0..+0 pts | -55%..+102% | -56%..+59% | -38%..+125% * | -47%..+141% * | -34%..+127% * | -63%..+70% * | -12%..+13% * | -55%..+58% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codecite | +0..+0 pts | -42%..+92% | -62%..+8% | -22%..+125% * | -20%..+144% * | -25%..+150% * | -72%..+7% * | -9%..+17% * | -63%..+8% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs codegraph | +0..+0 pts | -62%..+19% | -61%..+131% | -53%..+29% * | -58%..+10% * | -53%..+9% * | -65%..+161% * | -14%..+17% * | -60%..+128% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codegraph | +0..+0 pts | -59%..+14% | -66%..+57% | -47%..+29% * | -31%..+12% * | -44%..+21% * | -74%..+65% * | -10%..+20% * | -67%..+56% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codegraph-nohook | +0..+0 pts | -38%..+93% | -63%..+56% | -22%..+80% * | -20%..+112% * | -29%..+97% * | -71%..+68% * | -10%..+20% * | -63%..+56% * |
| claude-code/claude-sonnet-5-5 | codecite vs baseline | +0..+0 pts | -20%..+48% | -72%..+325% | -20%..+75% * | -82%..+8% * | -28%..+46% * | -75%..+475% * | -88%..+21% * | -72%..+282% * |
| claude-code/claude-sonnet-5-5 | codegraph vs baseline | +0..+0 pts | -29%..+33% | -66%..+543% | -40%..+25% * | -83%..-5% * | -38%..+17% * | -69%..+650% * | -85%..+18% * | -67%..+498% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs baseline | +0..+0 pts | -12%..+52% | -81%..+186% | -25%..+0% * | -32%..+2% * | -39%..+12% * | -83%..+295% * | -19%..+22% * | -81%..+173% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs baseline | +0..+0 pts | -11%..+15% | -90%..+46% | -20%..+0% * | -15%..+16% * | -26%..+13% * | -93%..+72% * | -7%..+29% * | -90%..+42% * |
| claude-code/claude-sonnet-5-5 | codegraph vs codecite | +0..+0 pts | -52%..+25% | -57%..+321% | -57%..+25% * | -81%..+295% * | -38%..+28% * | -58%..+415% * | -85%..+706% * | -55%..+308% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs codecite | +0..+0 pts | -25%..+43% | -75%..+110% | -43%..+0% * | -26%..+347% * | -36%..+21% * | -77%..+178% * | -15%..+726% * | -73%..+103% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codecite | +0..+0 pts | -23%..+44% | -87%..+15% | -43%..+0% * | -11%..+422% * | -36%..+21% * | -91%..+15% * | -1%..+776% * | -86%..+15% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs codegraph | +0..+0 pts | -15%..+60% | -84%..+27% | -25%..+33% * | -14%..+383% * | -33%..+47% * | -85%..+26% * | -16%..+573% * | -83%..+23% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codegraph | +0..+0 pts | -14%..+62% | -92%..-21% | -20%..+33% * | +2%..+465% * | -15%..+47% * | -94%..-23% * | -4%..+614% * | -91%..-18% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codegraph-nohook | +0..+0 pts | -25%..+4% | -67%..+38% | +0%..+33% * | -5%..+53% * | -11%..+42% * | -76%..+39% * | -1%..+26% * | -65%..+38% * |

What CodeGraph's prompt hook injected, medians per run (tokens are bytes / 4, an estimate); tier is how many runs reached each tier at most:

| model | arm | hook runs | tier | bytes | tokens added (est.) |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codegraph | 1 | high 5 | 9,315 | 2,329 |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 1 | none 5 | 0 | 0 |
| claude-code/claude-opus-5-5 | codegraph | 2 | high 5 | 9,315 | 2,329 |
| claude-code/claude-opus-5-5 | codegraph-nohook | 2 | none 5 | 0 | 0 |
| claude-code/claude-sonnet-5-5 | codegraph | 1 | high 5 | 9,315 | 2,329 |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 1 | none 5 | 0 | 0 |

Calls that read or search files, median per run (does the tool displace them?):

| model | arm | Read | Grep | Glob | Bash |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 0 | 0 | 0 | 9 |
| claude-code/claude-haiku-5-5 | codecite | 1 | 2 | 0 | 3 |
| claude-code/claude-haiku-5-5 | codegraph | 0 | 2 | 0 | 3 |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 0 | 0 | 0 | 5 |
| claude-code/claude-haiku-5-5 | codecite-directive | 0 | 0 | 0 | 7 |
| claude-code/claude-opus-5-5 | baseline | 0 | 0 | 0 | 9 |
| claude-code/claude-opus-5-5 | codecite | 0 | 0 | 0 | 8 |
| claude-code/claude-opus-5-5 | codegraph | 0 | 0 | 0 | 9 |
| claude-code/claude-opus-5-5 | codegraph-nohook | 0 | 0 | 0 | 7 |
| claude-code/claude-opus-5-5 | codecite-directive | 0 | 0 | 0 | 8 |
| claude-code/claude-sonnet-5-5 | baseline | 0 | 3 | 0 | 0 |
| claude-code/claude-sonnet-5-5 | codecite | 0 | 3 | 0 | 1 |
| claude-code/claude-sonnet-5-5 | codegraph | 0 | 1 | 0 | 1 |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 0 | 0 | 0 | 1 |
| claude-code/claude-sonnet-5-5 | codecite-directive | 0 | 3 | 0 | 0 |

replay-identity-model-908-v2, arms adoption: 3 models, 5 epochs per sample, at most 5 sandboxes: Inspect ran 61 min (exit 0).
