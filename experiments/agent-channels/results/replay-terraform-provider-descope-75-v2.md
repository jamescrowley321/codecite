**Quick tier** (the gate run): a losing pair is rerun on the full tier, at more epochs, before it blocks. The gate is Claude Code's panel; pi's models are reported beside it.

**Task: `replay-terraform-provider-descope-75-v2`**

Gate: any sure drop in pass rate, or time more than 25% up, is a loss; tokens are reported, never a loss (docs/design.md, Success criteria).

| model | arm | runs | used tool | pass | fails | timeouts | sandbox errors | median tokens | median time | verdict |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 5 | 0/5 | 80% | 1 | 0 | 0 | 352,595 | 121s |  |
| claude-code/claude-haiku-5-5 | codecite | 5 | 5/5 | 100% | 0 | 0 | 0 | 529,091 | 122s | vs baseline: no loss (pass +0%..+60%, tokens -5%..+128%, time -13%..+22%) |
| claude-code/claude-haiku-5-5 | agents-md | 5 | 3/5 | 20% | 4 | 0 | 0 | 478,838 | 118s | vs baseline: reported, not gated (pass -100%..+0%, tokens +1%..+85%, time -34%..+7%); vs codecite: reported, not gated (pass -100%..-40%, tokens -40%..+27%, time -35%..+6%) |
| claude-code/claude-haiku-5-5 | assist | 5 | 5/5 | 80% | 1 | 0 | 0 | 373,301 | 106s | vs baseline: no loss (pass -40%..+40%, tokens -45%..+56%, time -31%..+6%); vs codecite: reported, not gated (pass -60%..+0%, tokens -63%..+8%, time -29%..+6%); vs agents-md: reported, not gated (pass +0%..+100%, tokens -59%..+2%, time -26%..+32%) |
| claude-code/claude-haiku-5-5 | plugin | 5 | 4/5 | 100% | 0 | 0 | 0 | 470,538 | 122s | vs baseline: reported, not gated (pass +0%..+60%, tokens +6%..+99%, time -14%..+9%); vs codecite: reported, not gated (pass +0%..+0%, tokens -42%..+37%, time -18%..+10%); vs agents-md: reported, not gated (pass +40%..+100%, tokens -13%..+30%, time -8%..+53%); vs assist: reported, not gated (pass +0%..+60%, tokens -3%..+141%, time -6%..+38%) |
| claude-code/claude-opus-5-5 | baseline | 5 | 0/5 | 100% | 0 | 0 | 0 | 187,781 | 121s |  |
| claude-code/claude-opus-5-5 | codecite | 5 | 0/5 | 100% | 0 | 0 | 0 | 244,762 | 116s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-opus-5-5 | agents-md | 5 | 0/5 | 100% | 0 | 0 | 0 | 232,540 | 106s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | assist | 5 | 5/5 | 100% | 0 | 0 | 0 | 201,057 | 111s | vs baseline: no loss (pass +0%..+0%, tokens -27%..+51%, time -39%..+9%); vs codecite: reported, not gated (pass +0%..+0%, tokens -44%..+16%, time -36%..+14%); vs agents-md: reported, not gated (pass +0%..+0%, tokens -41%..+22%, time -31%..+24%) |
| claude-code/claude-opus-5-5 | plugin | 5 | 0/5 | 100% | 0 | 0 | 0 | 280,468 | 116s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs agents-md: not measured (codecite used in 0 of 5 runs), reported, not gated; vs assist: not measured (codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | baseline | 5 | 0/5 | 100% | 0 | 0 | 0 | 128,130 | 78s |  |
| claude-code/claude-sonnet-5-5 | codecite | 5 | 0/5 | 100% | 0 | 0 | 0 | 204,219 | 69s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-sonnet-5-5 | agents-md | 5 | 0/5 | 80% | 1 | 0 | 0 | 165,108 | 68s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | assist | 5 | 5/5 | 80% | 1 | 0 | 0 | 140,416 | 78s | vs baseline: no loss (pass -60%..+0%, tokens -7%..+36%, time -62%..+20%); vs codecite: reported, not gated (pass -60%..+0%, tokens -40%..-9%, time -57%..+36%); vs agents-md: reported, not gated (pass -40%..+40%, tokens -37%..+13%, time -56%..+237%) |
| claude-code/claude-sonnet-5-5 | plugin | 5 | 0/5 | 100% | 0 | 0 | 0 | 205,849 | 84s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs agents-md: not measured (codecite used in 0 of 5 runs), reported, not gated; vs assist: not measured (codecite used in 0 of 5 runs), reported, not gated |

Medians from the transcripts, and the upstream providers that served the model calls:

| model | arm | turns | output tokens | model time | other time | decode rate | normalised time | providers |
|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 15 | 9,860 | 44s | 78s | 221 tok/s | 120s | - |
| claude-code/claude-haiku-5-5 | codecite | 17 | 10,378 | 48s | 74s | 223 tok/s | 121s | - |
| claude-code/claude-haiku-5-5 | agents-md | 15 | 10,519 | 47s | 71s | 226 tok/s | 118s | - |
| claude-code/claude-haiku-5-5 | assist | 14 | 10,080 | 46s | 65s | 225 tok/s | 105s | - |
| claude-code/claude-haiku-5-5 | plugin | 13 | 10,689 | 47s | 76s | 227 tok/s | 123s | - |
| claude-code/claude-opus-5-5 | baseline | 11 | 5,138 | 44s | 75s | 118 tok/s | 120s | - |
| claude-code/claude-opus-5-5 | codecite | 9 | 4,984 | 43s | 75s | 116 tok/s | 116s | - |
| claude-code/claude-opus-5-5 | agents-md | 9 | 4,589 | 41s | 64s | 114 tok/s | 106s | - |
| claude-code/claude-opus-5-5 | assist | 10 | 5,031 | 43s | 67s | 117 tok/s | 110s | - |
| claude-code/claude-opus-5-5 | plugin | 9 | 5,014 | 41s | 76s | 123 tok/s | 117s | - |
| claude-code/claude-sonnet-5-5 | baseline | 9 | 3,032 | 24s | 53s | 129 tok/s | 79s | - |
| claude-code/claude-sonnet-5-5 | codecite | 10 | 2,944 | 24s | 42s | 128 tok/s | 68s | - |
| claude-code/claude-sonnet-5-5 | agents-md | 8 | 3,011 | 23s | 45s | 125 tok/s | 67s | - |
| claude-code/claude-sonnet-5-5 | assist | 9 | 3,267 | 25s | 54s | 131 tok/s | 79s | - |
| claude-code/claude-sonnet-5-5 | plugin | 8 | 3,027 | 23s | 60s | 133 tok/s | 84s | - |

95% intervals, second arm against the first (* wholly past the gate's margin on either side of 0 for pass and time, outside 5% either side for the rest; tokens are never starred):

| model | arms | pass | tokens | time | turns | output tokens | model time | other time | decode rate | normalised time |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codecite vs baseline | +0..+60 pts | -5%..+128% | -13%..+22% | -24%..+53% * | -5%..+69% * | -7%..+71% * | -24%..+4% * | -7%..+7% * | -12%..+23% * |
| claude-code/claude-haiku-5-5 | agents-md vs baseline | -100..+0 pts | +1%..+85% | -34%..+7% | -18%..+25% * | -13%..+46% * | -13%..+40% * | -55%..+1% * | -1%..+8% * | -32%..+8% * |
| claude-code/claude-haiku-5-5 | assist vs baseline | -40..+40 pts | -45%..+56% | -31%..+6% | -33%..+17% * | -29%..+40% * | -29%..+29% * | -50%..+6% * | -1%..+8% * | -30%..+6% * |
| claude-code/claude-haiku-5-5 | plugin vs baseline | +0..+60 pts | +6%..+99% | -14%..+9% | -24%..+13% * | -11%..+32% * | -9%..+22% * | -22%..+11% * | -2%..+9% * | -13%..+11% * |
| claude-code/claude-haiku-5-5 | agents-md vs codecite | -100..-40 pts * | -40%..+27% | -35%..+6% | -35%..+23% * | -37%..+35% * | -38%..+33% * | -53%..+11% * | -3%..+10% * | -33%..+9% * |
| claude-code/claude-haiku-5-5 | assist vs codecite | -60..+0 pts | -63%..+8% | -29%..+6% | -41%..+15% * | -46%..+25% * | -46%..+22% * | -47%..+13% * | -3%..+10% * | -29%..+7% * |
| claude-code/claude-haiku-5-5 | plugin vs codecite | +0..+0 pts | -42%..+37% | -18%..+10% | -43%..+15% * | -36%..+17% * | -38%..+14% * | -3%..+19% * | -3%..+11% * | -17%..+10% * |
| claude-code/claude-haiku-5-5 | assist vs agents-md | +0..+100 pts | -59%..+2% | -26%..+32% | -33%..+7% * | -33%..+26% * | -33%..+27% * | -45%..+84% * | -4%..+3% | -25%..+29% * |
| claude-code/claude-haiku-5-5 | plugin vs agents-md | +40..+100 pts * | -13%..+30% | -8%..+53% | -24%..+13% * | -29%..+25% * | -28%..+21% * | -1%..+117% * | -4%..+4% | -7%..+51% * |
| claude-code/claude-haiku-5-5 | plugin vs assist | +0..+60 pts | -3%..+141% | -6%..+38% | -19%..+31% * | -24%..+53% * | -19%..+49% * | -8%..+95% * | -4%..+5% | -6%..+37% * |
| claude-code/claude-opus-5-5 | codecite vs baseline | +0..+0 pts | +3%..+45% | -17%..+8% | -25%..+0% * | -15%..+2% * | -13%..+3% * | -23%..+18% * | -4%..+2% | -17%..+7% * |
| claude-code/claude-opus-5-5 | agents-md vs baseline | +0..+0 pts | -2%..+39% | -24%..+5% | -25%..+0% * | -22%..-2% * | -19%..-1% * | -35%..+11% * | -6%..-0% * | -25%..+2% * |
| claude-code/claude-opus-5-5 | assist vs baseline | +0..+0 pts | -27%..+51% | -39%..+9% | -27%..+27% * | -30%..+7% * | -26%..+6% * | -44%..+18% * | -6%..+5% * | -40%..+12% * |
| claude-code/claude-opus-5-5 | plugin vs baseline | +0..+0 pts | +18%..+77% | -17%..+4% | -25%..+0% * | -14%..+4% * | -17%..-1% * | -22%..+11% * | +1%..+7% * | -16%..+5% * |
| claude-code/claude-opus-5-5 | agents-md vs codecite | +0..+0 pts | -14%..+4% | -21%..+6% | -10%..+11% * | -18%..+1% * | -16%..+2% * | -27%..+11% * | -5%..+1% | -22%..+6% * |
| claude-code/claude-opus-5-5 | assist vs codecite | +0..+0 pts | -44%..+16% | -36%..+14% | -11%..+56% * | -28%..+9% * | -25%..+8% * | -44%..+22% * | -5%..+6% * | -38%..+15% * |
| claude-code/claude-opus-5-5 | plugin vs codecite | +0..+0 pts | +4%..+32% | -10%..+11% | -10%..+11% * | -8%..+7% * | -12%..+1% * | -13%..+25% * | +3%..+8% * | -9%..+12% * |
| claude-code/claude-opus-5-5 | assist vs agents-md | +0..+0 pts | -41%..+22% | -31%..+24% | -11%..+56% * | -22%..+24% * | -21%..+18% * | -35%..+38% * | -3%..+9% * | -33%..+26% * |
| claude-code/claude-opus-5-5 | plugin vs agents-md | +0..+0 pts | +15%..+34% | -6%..+23% | -10%..+11% * | -2%..+23% * | -8%..+13% * | -8%..+30% * | +5%..+10% * | -4%..+26% * |
| claude-code/claude-opus-5-5 | plugin vs assist | +0..+0 pts | -1%..+105% | -12%..+58% | -36%..+12% * | -9%..+40% * | -12%..+26% * | -14%..+83% * | -0%..+11% * | -12%..+64% * |
| claude-code/claude-sonnet-5-5 | codecite vs baseline | +0..+0 pts | +24%..+77% | -26%..+1% | -11%..+11% * | -32%..+14% * | -28%..+15% * | -28%..+3% * | -24%..+10% * | -27%..+4% * |
| claude-code/claude-sonnet-5-5 | agents-md vs baseline | -60..+0 pts | -3%..+73% | -70%..+7% | -33%..+11% * | -31%..+13% * | -31%..+33% * | -95%..-2% * | -26%..+10% * | -67%..+1% * |
| claude-code/claude-sonnet-5-5 | assist vs baseline | -60..+0 pts | -7%..+36% | -62%..+20% | -11%..+11% * | -25%..+22% * | -25%..+28% * | -92%..+23% * | -20%..+8% * | -60%..+20% * |
| claude-code/claude-sonnet-5-5 | plugin vs baseline | +0..+0 pts | +40%..+104% | -20%..+14% | -20%..+11% * | -30%..+13% * | -32%..+7% * | -24%..+20% * | -3%..+9% * | -19%..+15% * |
| claude-code/claude-sonnet-5-5 | agents-md vs codecite | -60..+0 pts | -39%..+14% | -66%..+20% | -40%..+11% * | -12%..+16% * | -16%..+29% * | -94%..+23% * | -25%..+28% * | -62%..+17% * |
| claude-code/claude-sonnet-5-5 | assist vs codecite | -60..+0 pts | -40%..-9% | -57%..+36% | -20%..+12% * | -5%..+26% * | -6%..+25% * | -89%..+55% * | -19%..+34% * | -54%..+39% * |
| claude-code/claude-sonnet-5-5 | plugin vs codecite | +0..+0 pts | -5%..+30% | -12%..+28% | -20%..+11% * | -12%..+17% * | -15%..+7% * | -21%..+52% * | -5%..+37% * | -12%..+34% * |
| claude-code/claude-sonnet-5-5 | assist vs agents-md | -40..+40 pts | -37%..+13% | -56%..+237% | -10%..+50% * | -1%..+20% * | -20%..+33% * | -90%..+1913% * | -17%..+37% * | -53%..+204% * |
| claude-code/claude-sonnet-5-5 | plugin vs agents-md | +0..+60 pts | -7%..+66% | -19%..+261% | -20%..+43% * | -4%..+9% * | -27%..+12% * | -16%..+2155% * | -6%..+39% * | -10%..+227% * |
| claude-code/claude-sonnet-5-5 | plugin vs assist | +0..+60 pts | +24%..+86% | -24%..+182% | -20%..+11% * | -16%..+3% * | -23%..-0% * | -23%..+1256% * | -5%..+29% * | -19%..+169% * |

What the assist hook added, medians per run (tokens are bytes / 4, an estimate):

| model | arm | searches | blocks | bytes | tokens added (est.) |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | assist | 6 | 5 | 5,512 | 1,378 |
| claude-code/claude-opus-5-5 | assist | 6 | 6 | 5,766 | 1,442 |
| claude-code/claude-sonnet-5-5 | assist | 5 | 5 | 4,043 | 1,011 |

replay-terraform-provider-descope-75-v2, arms channels: 3 models, 5 epochs per sample, at most 7 sandboxes: Inspect ran 20 min (exit 0).
