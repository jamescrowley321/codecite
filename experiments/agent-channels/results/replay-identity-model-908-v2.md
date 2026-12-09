**Quick tier** (the gate run): a losing pair is rerun on the full tier, at more epochs, before it blocks. The gate is Claude Code's panel; pi's models are reported beside it.

**Task: `replay-identity-model-908-v2`**

Gate: any sure drop in pass rate, or time more than 25% up, is a loss; tokens are reported, never a loss (docs/design.md, Success criteria).

| model | arm | runs | used tool | pass | fails | timeouts | sandbox errors | median tokens | median time | verdict |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 5 | 0/5 | 100% | 0 | 0 | 0 | 430,734 | 163s |  |
| claude-code/claude-haiku-5-5 | codecite | 5 | 2/5 | 100% | 0 | 0 | 0 | 165,826 | 113s | vs baseline: not measured (codecite used in 2 of 5 runs) |
| claude-code/claude-haiku-5-5 | agents-md | 5 | 3/5 | 100% | 0 | 0 | 0 | 455,373 | 150s | vs baseline: reported, not gated (pass +0%..+0%, tokens -18%..+133%, time -51%..+54%); vs codecite: reported, not gated (pass +0%..+0%, tokens +21%..+245%, time -38%..+123%) |
| claude-code/claude-haiku-5-5 | assist | 5 | 5/5 | 100% | 0 | 0 | 0 | 419,907 | 129s | vs baseline: no loss (pass +0%..+0%, tokens -40%..+108%, time -58%..+32%); vs codecite: reported, not gated (pass +0%..+0%, tokens +11%..+212%, time -46%..+98%); vs agents-md: reported, not gated (pass +0%..+0%, tokens -44%..+19%, time -50%..+28%) |
| claude-code/claude-haiku-5-5 | plugin | 5 | 4/5 | 100% | 0 | 0 | 0 | 628,355 | 186s | vs baseline: reported, not gated (pass +0%..+0%, tokens -14%..+206%, time -39%..+92%); vs codecite: reported, not gated (pass +0%..+0%, tokens +64%..+470%, time -23%..+172%); vs agents-md: reported, not gated (pass +0%..+0%, tokens -21%..+108%, time -37%..+104%); vs assist: reported, not gated (pass +0%..+0%, tokens -12%..+145%, time -29%..+148%) |
| claude-code/claude-opus-5-5 | baseline | 5 | 0/5 | 100% | 0 | 0 | 0 | 223,171 | 142s |  |
| claude-code/claude-opus-5-5 | codecite | 5 | 0/5 | 100% | 0 | 0 | 0 | 270,407 | 145s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-opus-5-5 | agents-md | 5 | 0/5 | 100% | 0 | 0 | 0 | 231,613 | 142s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | assist | 5 | 5/5 | 100% | 0 | 0 | 0 | 216,203 | 156s | vs baseline: no loss (pass +0%..+0%, tokens -42%..+76%, time -61%..+82%); vs codecite: reported, not gated (pass +0%..+0%, tokens -37%..+16%, time -28%..+69%); vs agents-md: reported, not gated (pass +0%..+0%, tokens -49%..+35%, time -26%..+81%) |
| claude-code/claude-opus-5-5 | plugin | 5 | 0/5 | 100% | 0 | 0 | 0 | 477,446 | 154s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs agents-md: not measured (codecite used in 0 of 5 runs), reported, not gated; vs assist: not measured (codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | baseline | 5 | 0/5 | 100% | 0 | 0 | 0 | 67,405 | 20s |  |
| claude-code/claude-sonnet-5-5 | codecite | 5 | 0/5 | 100% | 0 | 0 | 0 | 124,235 | 24s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-sonnet-5-5 | agents-md | 5 | 0/5 | 100% | 0 | 0 | 0 | 100,457 | 17s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | assist | 5 | 5/5 | 100% | 0 | 0 | 0 | 89,768 | 31s | vs baseline: no loss (pass +0%..+0%, tokens +2%..+36%, time -63%..+556%); vs codecite: reported, not gated (pass +0%..+0%, tokens -45%..-10%, time -42%..+462%); vs agents-md: reported, not gated (pass +0%..+0%, tokens -42%..-8%, time -78%..+699%) |
| claude-code/claude-sonnet-5-5 | plugin | 5 | 0/5 | 100% | 0 | 0 | 0 | 114,309 | 29s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs agents-md: not measured (codecite used in 0 of 5 runs), reported, not gated; vs assist: not measured (codecite used in 0 of 5 runs), reported, not gated |

Medians from the transcripts, and the upstream providers that served the model calls:

| model | arm | turns | output tokens | model time | other time | decode rate | normalised time | providers |
|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 15 | 6,334 | 33s | 130s | 201 tok/s | 163s | - |
| claude-code/claude-haiku-5-5 | codecite | 6 | 2,922 | 14s | 87s | 197 tok/s | 112s | - |
| claude-code/claude-haiku-5-5 | agents-md | 13 | 5,468 | 27s | 122s | 199 tok/s | 149s | - |
| claude-code/claude-haiku-5-5 | assist | 15 | 6,102 | 31s | 108s | 194 tok/s | 127s | - |
| claude-code/claude-haiku-5-5 | plugin | 14 | 6,373 | 32s | 161s | 200 tok/s | 187s | - |
| claude-code/claude-opus-5-5 | baseline | 11 | 3,338 | 29s | 118s | 115 tok/s | 143s | - |
| claude-code/claude-opus-5-5 | codecite | 10 | 3,452 | 30s | 116s | 116 tok/s | 146s | - |
| claude-code/claude-opus-5-5 | agents-md | 8 | 3,034 | 26s | 107s | 117 tok/s | 140s | - |
| claude-code/claude-opus-5-5 | assist | 10 | 3,530 | 31s | 125s | 115 tok/s | 156s | - |
| claude-code/claude-opus-5-5 | plugin | 14 | 4,647 | 41s | 112s | 114 tok/s | 153s | - |
| claude-code/claude-sonnet-5-5 | baseline | 4 | 1,235 | 8.5s | 12s | 146 tok/s | 21s | - |
| claude-code/claude-sonnet-5-5 | codecite | 5 | 1,179 | 9.1s | 15s | 130 tok/s | 24s | - |
| claude-code/claude-sonnet-5-5 | agents-md | 4 | 1,376 | 10.0s | 7.0s | 137 tok/s | 18s | - |
| claude-code/claude-sonnet-5-5 | assist | 5 | 1,267 | 9.4s | 22s | 134 tok/s | 32s | - |
| claude-code/claude-sonnet-5-5 | plugin | 4 | 1,116 | 9.5s | 20s | 125 tok/s | 28s | - |

95% intervals, second arm against the first (* wholly past the gate's margin on either side of 0 for pass and time, outside 5% either side for the rest; tokens are never starred):

| model | arms | pass | tokens | time | turns | output tokens | model time | other time | decode rate | normalised time |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codecite vs baseline | +0..+0 pts | -69%..+8% | -63%..+47% | -67%..-13% * | -71%..-21% * | -71%..-23% * | -67%..+77% * | -8%..+7% * | -63%..+46% * |
| claude-code/claude-haiku-5-5 | agents-md vs baseline | +0..+0 pts | -18%..+133% | -51%..+54% | -25%..+40% * | -27%..+43% * | -26%..+57% * | -54%..+76% * | -7%..+7% * | -51%..+56% * |
| claude-code/claude-haiku-5-5 | assist vs baseline | +0..+0 pts | -40%..+108% | -58%..+32% | -20%..+50% * | -39%..+48% * | -35%..+50% * | -66%..+40% * | -10%..+2% * | -58%..+30% * |
| claude-code/claude-haiku-5-5 | plugin vs baseline | +0..+0 pts | -14%..+206% | -39%..+92% | -31%..+67% * | -34%..+55% * | -37%..+57% * | -50%..+114% * | -8%..+6% * | -39%..+95% * |
| claude-code/claude-haiku-5-5 | agents-md vs codecite | +0..+0 pts | +21%..+245% | -38%..+123% | +0%..+200% * | +9%..+206% * | +8%..+209% * | -47%..+154% * | -5%..+7% * | -38%..+122% * |
| claude-code/claude-haiku-5-5 | assist vs codecite | +0..+0 pts | +11%..+212% | -46%..+98% | +15%..+200% * | +22%..+234% * | +24%..+221% * | -54%..+96% * | -8%..+4% * | -47%..+96% * |
| claude-code/claude-haiku-5-5 | plugin vs codecite | +0..+0 pts | +64%..+470% | -23%..+172% | +8%..+317% * | +27%..+249% * | +26%..+236% * | -30%..+214% * | -6%..+7% * | -22%..+174% * |
| claude-code/claude-haiku-5-5 | assist vs agents-md | +0..+0 pts | -44%..+19% | -50%..+28% | -17%..+31% * | -29%..+25% * | -22%..+28% * | -59%..+42% * | -9%..+1% * | -50%..+29% * |
| claude-code/claude-haiku-5-5 | plugin vs agents-md | +0..+0 pts | -21%..+108% | -37%..+104% | -22%..+92% * | -37%..+44% * | -37%..+55% * | -47%..+124% * | -7%..+6% * | -37%..+106% * |
| claude-code/claude-haiku-5-5 | plugin vs assist | +0..+0 pts | -12%..+145% | -29%..+148% | -27%..+67% * | -28%..+64% * | -33%..+49% * | -37%..+219% * | -4%..+11% * | -29%..+147% * |
| claude-code/claude-opus-5-5 | codecite vs baseline | +0..+0 pts | -28%..+79% | -64%..+38% | -42%..+25% * | -34%..+24% * | -36%..+27% * | -69%..+71% * | -2%..+5% | -63%..+40% * |
| claude-code/claude-opus-5-5 | agents-md vs baseline | +0..+0 pts | -38%..+91% | -64%..+36% | -53%..+27% * | -42%..+14% * | -44%..+19% * | -71%..+88% * | -4%..+5% | -65%..+37% * |
| claude-code/claude-opus-5-5 | assist vs baseline | +0..+0 pts | -42%..+76% | -61%..+82% | -41%..+44% * | -32%..+26% * | -34%..+35% * | -66%..+140% * | -5%..+4% | -61%..+84% * |
| claude-code/claude-opus-5-5 | plugin vs baseline | +0..+0 pts | +28%..+343% | -61%..+58% | -18%..+111% * | -11%..+104% * | -12%..+101% * | -70%..+96% * | -4%..+3% | -62%..+60% * |
| claude-code/claude-opus-5-5 | agents-md vs codecite | +0..+0 pts | -35%..+58% | -27%..+27% | -33%..+40% * | -27%..+11% * | -28%..+16% * | -32%..+35% * | -5%..+2% * | -27%..+25% * |
| claude-code/claude-opus-5-5 | assist vs codecite | +0..+0 pts | -37%..+16% | -28%..+69% | -17%..+44% * | -15%..+20% * | -14%..+22% * | -32%..+78% * | -6%..+1% * | -28%..+69% * |
| claude-code/claude-opus-5-5 | plugin vs codecite | +0..+0 pts | +19%..+192% | -18%..+38% | +0%..+111% * | +3%..+98% * | +6%..+96% * | -47%..+41% * | -4%..+0% | -17%..+37% * |
| claude-code/claude-opus-5-5 | assist vs agents-md | +0..+0 pts | -49%..+35% | -26%..+81% | -29%..+62% * | -7%..+41% * | -12%..+47% * | -26%..+105% * | -6%..+4% * | -25%..+80% * |
| claude-code/claude-opus-5-5 | plugin vs agents-md | +0..+0 pts | +12%..+239% | -15%..+58% | +0%..+138% * | +18%..+125% * | +18%..+126% * | -43%..+68% * | -5%..+3% | -15%..+57% * |
| claude-code/claude-opus-5-5 | plugin vs assist | +0..+0 pts | +22%..+298% | -37%..+46% | -15%..+111% * | +4%..+93% * | +1%..+91% * | -51%..+41% * | -4%..+4% | -37%..+45% * |
| claude-code/claude-sonnet-5-5 | codecite vs baseline | +0..+0 pts | +48%..+88% | -72%..+118% | +0%..+25% * | -18%..+10% * | -7%..+54% * | -80%..+159% * | -30%..+2% * | -72%..+97% * |
| claude-code/claude-sonnet-5-5 | agents-md vs baseline | +0..+0 pts | +48%..+128% | -80%..+594% | +0%..+50% * | -4%..+39% * | -1%..+43% * | -91%..+974% * | -20%..+8% * | -79%..+575% * |
| claude-code/claude-sonnet-5-5 | assist vs baseline | +0..+0 pts | +2%..+36% | -63%..+556% | +0%..+25% * | -14%..+15% * | -7%..+25% * | -70%..+941% * | -16%..+5% * | -62%..+533% * |
| claude-code/claude-sonnet-5-5 | plugin vs baseline | +0..+0 pts | +67%..+72% | -65%..+147% | +0%..+0% | -22%..+0% * | -12%..+19% * | -74%..+245% * | -23%..+1% * | -67%..+137% * |
| claude-code/claude-sonnet-5-5 | agents-md vs codecite | +0..+0 pts | -20%..+24% | -62%..+495% | -20%..+20% * | -1%..+45% * | -24%..+30% * | -78%..+759% * | -10%..+35% * | -57%..+490% * |
| claude-code/claude-sonnet-5-5 | assist vs codecite | +0..+0 pts | -45%..-10% | -42%..+462% | -20%..+25% * | -9%..+18% * | -28%..+17% * | -66%..+733% * | -5%..+32% * | -41%..+454% * |
| claude-code/claude-sonnet-5-5 | plugin vs codecite | +0..+0 pts | -9%..+14% | -34%..+111% | -20%..+0% * | -16%..+4% * | -28%..+10% * | -40%..+229% * | -13%..+23% * | -32%..+107% * |
| claude-code/claude-sonnet-5-5 | assist vs agents-md | +0..+0 pts | -42%..-8% | -78%..+699% | -17%..+25% * | -26%..+6% * | -23%..+10% * | -83%..+1685% * | -11%..+14% * | -78%..+653% * |
| claude-code/claude-sonnet-5-5 | plugin vs agents-md | +0..+0 pts | -26%..+14% | -79%..+200% | -33%..+0% * | -35%..-7% * | -27%..+6% * | -85%..+492% * | -22%..+7% * | -80%..+182% * |
| claude-code/claude-sonnet-5-5 | plugin vs assist | +0..+0 pts | +24%..+66% | -78%..+83% | -20%..+0% * | -18%..+4% * | -16%..+19% * | -84%..+210% * | -17%..+5% * | -79%..+70% * |

What the assist hook added, medians per run (tokens are bytes / 4, an estimate):

| model | arm | searches | blocks | bytes | tokens added (est.) |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | assist | 4 | 3 | 2,045 | 511 |
| claude-code/claude-opus-5-5 | assist | 4 | 4 | 3,030 | 758 |
| claude-code/claude-sonnet-5-5 | assist | 2 | 2 | 1,896 | 474 |

replay-identity-model-908-v2, arms channels: 3 models, 5 epochs per sample, at most 7 sandboxes: Inspect ran 23 min (exit 0).
