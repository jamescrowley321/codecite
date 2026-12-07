**Quick tier** (the gate run): a losing pair is rerun on the full tier, at more epochs, before it blocks. The gate is Claude Code's panel; pi's models are reported beside it.

**Task: `replay-codecite-189-v2`**

Gate: any sure drop in pass rate, or time more than 25% up, is a loss; tokens are reported, never a loss (docs/design.md, Success criteria).

| model | arm | runs | used tool | pass | fails | timeouts | sandbox errors | median tokens | median time | verdict |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 5 | 3/5 | 40% | 3 | 0 | 0 | 1,607,743 | 206s |  |
| claude-code/claude-haiku-5-5 | codecite | 5 | 4/5 | 80% | 1 | 0 | 0 | 1,889,496 | 229s | vs baseline: no loss (pass -20%..+100%, tokens -56%..+91%, time -53%..+78%) |
| claude-code/claude-haiku-5-5 | agents-md | 5 | 0/5 | 80% | 1 | 0 | 0 | 1,337,531 | 201s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-haiku-5-5 | assist | 5 | 5/5 | 60% | 2 | 0 | 0 | 2,225,059 | 210s | vs baseline: no loss (pass -40%..+80%, tokens -33%..+125%, time -10%..+64%); vs codecite: reported, not gated (pass -80%..+40%, tokens -41%..+217%, time -20%..+115%); vs agents-md: reported, not gated (pass -80%..+40%, tokens -39%..+103%, time -10%..+80%) |
| claude-code/claude-haiku-5-5 | plugin | 5 | 3/5 | 80% | 1 | 0 | 0 | 1,996,325 | 220s | vs baseline: reported, not gated (pass -20%..+100%, tokens -14%..+102%, time -5%..+71%); vs codecite: reported, not gated (pass -40%..+40%, tokens -23%..+184%, time -12%..+125%); vs agents-md: reported, not gated (pass -40%..+40%, tokens -33%..+72%, time -4%..+88%); vs assist: reported, not gated (pass -40%..+80%, tokens -26%..+68%, time -25%..+31%) |
| claude-code/claude-opus-5-5 | baseline | 5 | 4/5 | 80% | 1 | 1 | 0 | 864,221 | 555s |  |
| claude-code/claude-opus-5-5 | codecite | 5 | 4/5 | 100% | 0 | 0 | 0 | 897,381 | 185s | vs baseline: no loss (pass +0%..+60%, tokens -18%..+46%, time -72%..-1%) |
| claude-code/claude-opus-5-5 | agents-md | 5 | 4/5 | 100% | 0 | 0 | 0 | 913,684 | 187s | vs baseline: reported, not gated (pass +0%..+60%, tokens -16%..+48%, time -69%..+0%); vs codecite: reported, not gated (pass +0%..+0%, tokens -20%..+34%, time -9%..+20%) |
| claude-code/claude-opus-5-5 | assist | 5 | 5/5 | 100% | 0 | 0 | 0 | 883,942 | 193s | vs baseline: no loss (pass +0%..+60%, tokens -19%..+43%, time -71%..+5%); vs codecite: reported, not gated (pass +0%..+0%, tokens -15%..+18%, time -13%..+26%); vs agents-md: reported, not gated (pass +0%..+0%, tokens -26%..+22%, time -15%..+23%) |
| claude-code/claude-opus-5-5 | plugin | 5 | 3/5 | 100% | 0 | 0 | 0 | 839,657 | 194s | vs baseline: reported, not gated (pass +0%..+60%, tokens -28%..+88%, time -73%..+4%); vs codecite: reported, not gated (pass +0%..+0%, tokens -22%..+81%, time -18%..+24%); vs agents-md: reported, not gated (pass +0%..+0%, tokens -34%..+78%, time -19%..+17%); vs assist: reported, not gated (pass +0%..+0%, tokens -24%..+84%, time -22%..+23%) |
| claude-code/claude-sonnet-5-5 | baseline | 5 | 5/5 | 100% | 0 | 0 | 0 | 684,608 | 136s |  |
| claude-code/claude-sonnet-5-5 | codecite | 5 | 5/5 | 100% | 0 | 0 | 0 | 812,794 | 130s | vs baseline: no loss (pass +0%..+0%, tokens -69%..+44%, time -75%..+57%) |
| claude-code/claude-sonnet-5-5 | agents-md | 5 | 5/5 | 80% | 1 | 0 | 0 | 634,033 | 116s | vs baseline: reported, not gated (pass -60%..+0%, tokens -77%..+35%, time -69%..+168%); vs codecite: reported, not gated (pass -60%..+0%, tokens -81%..+199%, time -67%..+243%) |
| claude-code/claude-sonnet-5-5 | assist | 5 | 5/5 | 100% | 0 | 0 | 0 | 616,407 | 113s | vs baseline: no loss (pass +0%..+0%, tokens -68%..+15%, time -58%..+36%); vs codecite: reported, not gated (pass +0%..+0%, tokens -71%..+191%, time -56%..+232%); vs agents-md: reported, not gated (pass +0%..+60%, tokens -64%..+299%, time -69%..+173%) |
| claude-code/claude-sonnet-5-5 | plugin | 5 | 5/5 | 100% | 0 | 0 | 0 | 1,170,005 | 148s | vs baseline: reported, not gated (pass +0%..+0%, tokens +29%..+104%, time -14%..+307%); vs codecite: reported, not gated (pass +0%..+0%, tokens +20%..+452%, time -10%..+359%); vs agents-md: reported, not gated (pass +0%..+60%, tokens +26%..+657%, time -59%..+376%); vs assist: reported, not gated (pass +0%..+0%, tokens +52%..+392%, time +4%..+391%) |

Medians from the transcripts, and the upstream providers that served the model calls:

| model | arm | turns | output tokens | model time | other time | decode rate | normalised time | providers |
|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 29 | 29,964 | 130s | 72s | 242 tok/s | 201s | - |
| claude-code/claude-haiku-5-5 | codecite | 29 | 28,750 | 119s | 107s | 237 tok/s | 226s | - |
| claude-code/claude-haiku-5-5 | agents-md | 26 | 28,093 | 112s | 81s | 236 tok/s | 197s | - |
| claude-code/claude-haiku-5-5 | assist | 31 | 39,152 | 164s | 64s | 242 tok/s | 210s | - |
| claude-code/claude-haiku-5-5 | plugin | 29 | 32,775 | 136s | 95s | 240 tok/s | 218s | - |
| claude-code/claude-opus-5-5 | baseline | 23 | 12,617 | 110s | 270s | 123 tok/s | 384s | - |
| claude-code/claude-opus-5-5 | codecite | 21 | 11,966 | 96s | 91s | 126 tok/s | 187s | - |
| claude-code/claude-opus-5-5 | agents-md | 22 | 12,405 | 100s | 85s | 124 tok/s | 186s | - |
| claude-code/claude-opus-5-5 | assist | 22 | 13,084 | 105s | 92s | 125 tok/s | 193s | - |
| claude-code/claude-opus-5-5 | plugin | 19 | 11,923 | 93s | 102s | 126 tok/s | 197s | - |
| claude-code/claude-sonnet-5-5 | baseline | 16 | 9,160 | 59s | 75s | 156 tok/s | 140s | - |
| claude-code/claude-sonnet-5-5 | codecite | 22 | 9,281 | 61s | 67s | 152 tok/s | 129s | - |
| claude-code/claude-sonnet-5-5 | agents-md | 18 | 8,242 | 53s | 64s | 156 tok/s | 119s | - |
| claude-code/claude-sonnet-5-5 | assist | 15 | 8,997 | 59s | 54s | 158 tok/s | 114s | - |
| claude-code/claude-sonnet-5-5 | plugin | 25 | 9,910 | 66s | 82s | 148 tok/s | 151s | - |

95% intervals, second arm against the first (* wholly past the gate's margin on either side of 0 for pass and time, outside 5% either side for the rest; tokens are never starred):

| model | arms | pass | tokens | time | turns | output tokens | model time | other time | decode rate | normalised time |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codecite vs baseline | -20..+100 pts | -56%..+91% | -53%..+78% | -52%..+60% * | -30%..+8% * | -35%..+9% * | -80%..+472% * | -5%..+4% * | -49%..+75% * |
| claude-code/claude-haiku-5-5 | agents-md vs baseline | -20..+100 pts | -41%..+98% | -43%..+56% | -37%..+68% * | -23%..+11% * | -25%..+10% * | -75%..+331% * | -4%..+5% | -43%..+53% * |
| claude-code/claude-haiku-5-5 | assist vs baseline | -40..+80 pts | -33%..+125% | -10%..+64% | -34%..+63% * | +8%..+57% * | +4%..+56% * | -78%..+244% * | -2%..+6% * | -11%..+62% * |
| claude-code/claude-haiku-5-5 | plugin vs baseline | -20..+100 pts | -14%..+102% | -5%..+71% | -29%..+53% * | -2%..+23% * | -6%..+24% * | -7%..+411% * | -2%..+5% * | -7%..+69% * |
| claude-code/claude-haiku-5-5 | agents-md vs codecite | -40..+40 pts | -48%..+90% | -49%..+105% | -35%..+86% * | -19%..+34% * | -20%..+34% * | -83%..+464% * | -6%..+7% * | -49%..+94% * |
| claude-code/claude-haiku-5-5 | assist vs codecite | -80..+40 pts | -41%..+217% | -20%..+115% | -34%..+121% * | +15%..+86% * | +13%..+97% * | -85%..+350% * | -4%..+8% * | -17%..+106% * |
| claude-code/claude-haiku-5-5 | plugin vs codecite | -40..+40 pts | -23%..+184% | -12%..+125% | -28%..+107% * | +2%..+56% * | +2%..+63% * | -36%..+569% * | -4%..+6% * | -10%..+114% * |
| claude-code/claude-haiku-5-5 | assist vs agents-md | -80..+40 pts | -39%..+103% | -10%..+80% | -36%..+50% * | +17%..+84% * | +13%..+75% * | -80%..+256% * | -4%..+8% * | -10%..+82% * |
| claude-code/claude-haiku-5-5 | plugin vs agents-md | -40..+40 pts | -33%..+72% | -4%..+88% | -31%..+33% * | -2%..+40% * | -4%..+38% * | -22%..+429% * | -5%..+5% * | -7%..+89% * |
| claude-code/claude-haiku-5-5 | plugin vs assist | -40..+80 pts | -26%..+68% | -25%..+31% | -26%..+53% * | -29%..-1% * | -30%..+1% * | -16%..+490% * | -6%..+2% * | -26%..+32% * |
| claude-code/claude-opus-5-5 | codecite vs baseline | +0..+60 pts | -18%..+46% | -72%..-1% | -19%..+17% * | -23%..+2976% * | -24%..+1% * | -81%..+4% * | -1%..+7% * | -67%..-1% * |
| claude-code/claude-opus-5-5 | agents-md vs baseline | +0..+60 pts | -16%..+48% | -69%..+0% | -17%..+22% * | -21%..+3089% * | -22%..+5% * | -81%..+0% * | -2%..+6% * | -67%..-1% * |
| claude-code/claude-opus-5-5 | assist vs baseline | +0..+60 pts | -19%..+43% | -71%..+5% | -19%..+22% * | -16%..+3263% * | -16%..+11% * | -85%..+14% * | -1%..+5% | -69%..+8% * |
| claude-code/claude-opus-5-5 | plugin vs baseline | +0..+60 pts | -28%..+88% | -73%..+4% | -36%..+22% * | -24%..+2965% * | -26%..+4% * | -80%..+10% * | -1%..+7% * | -67%..+5% * |
| claude-code/claude-opus-5-5 | agents-md vs codecite | +0..+0 pts | -20%..+34% | -9%..+20% | -10%..+19% * | -4%..+7% * | -5%..+8% * | -22%..+42% * | -5%..+2% | -10%..+16% * |
| claude-code/claude-opus-5-5 | assist vs codecite | +0..+0 pts | -15%..+18% | -13%..+26% | -5%..+19% * | +5%..+17% * | +5%..+19% * | -38%..+55% * | -3%..+1% | -13%..+25% * |
| claude-code/claude-opus-5-5 | plugin vs codecite | +0..+0 pts | -22%..+81% | -18%..+24% | -24%..+33% * | -6%..+13% * | -7%..+15% * | -41%..+70% * | -3%..+3% | -19%..+24% * |
| claude-code/claude-opus-5-5 | assist vs agents-md | +0..+0 pts | -26%..+22% | -15%..+23% | -16%..+16% * | +1%..+17% * | +1%..+16% * | -39%..+41% * | -3%..+3% | -16%..+24% * |
| claude-code/claude-opus-5-5 | plugin vs agents-md | +0..+0 pts | -34%..+78% | -19%..+17% | -33%..+27% * | -10%..+9% * | -11%..+11% * | -37%..+51% * | -3%..+5% | -19%..+17% * |
| claude-code/claude-opus-5-5 | plugin vs assist | +0..+0 pts | -24%..+84% | -22%..+23% | -30%..+27% * | -17%..+3% * | -19%..+5% * | -42%..+80% * | -2%..+4% | -22%..+25% * |
| claude-code/claude-sonnet-5-5 | codecite vs baseline | +0..+0 pts | -69%..+44% | -75%..+57% | -50%..+64% * | -59%..+10% * | -59%..+17% * | -87%..+127% * | -6%..-1% * | -75%..+50% * |
| claude-code/claude-sonnet-5-5 | agents-md vs baseline | -60..+0 pts | -77%..+35% | -69%..+168% | -65%..+56% * | -62%..+3% * | -62%..+13% * | -80%..+297% * | -10%..+8% * | -69%..+158% * |
| claude-code/claude-sonnet-5-5 | assist vs baseline | +0..+0 pts | -68%..+15% | -58%..+36% | -60%..+25% * | -33%..+8% * | -35%..+14% * | -87%..+82% * | -40%..+6% * | -64%..+32% * |
| claude-code/claude-sonnet-5-5 | plugin vs baseline | +0..+0 pts | +29%..+104% | -14%..+307% | +20%..+79% * | -3%..+19% * | +3%..+27% * | -38%..+551% * | -9%..+0% * | -19%..+296% * |
| claude-code/claude-sonnet-5-5 | agents-md vs codecite | -60..+0 pts | -81%..+199% | -67%..+243% | -73%..+125% * | -63%..+119% * | -64%..+115% * | -79%..+574% * | -7%..+11% * | -66%..+244% * |
| claude-code/claude-sonnet-5-5 | assist vs codecite | +0..+0 pts | -71%..+191% | -56%..+232% | -68%..+88% * | -34%..+139% * | -37%..+140% * | -86%..+471% * | -38%..+10% * | -62%..+230% * |
| claude-code/claude-sonnet-5-5 | plugin vs codecite | +0..+0 pts | +20%..+452% | -10%..+359% | -5%..+212% * | -5%..+163% * | -0%..+169% * | -31%..+769% * | -6%..+3% * | -12%..+346% * |
| claude-code/claude-sonnet-5-5 | assist vs agents-md | +0..+60 pts | -64%..+299% | -69%..+173% | -63%..+183% * | -26%..+159% * | -27%..+163% * | -86%..+292% * | -40%..+13% * | -68%..+162% * |
| claude-code/claude-sonnet-5-5 | plugin vs agents-md | +0..+60 pts | +26%..+657% | -59%..+376% | +0%..+317% * | +5%..+186% * | -1%..+195% * | -72%..+664% * | -12%..+7% * | -58%..+367% * |
| claude-code/claude-sonnet-5-5 | plugin vs assist | +0..+0 pts | +52%..+392% | +4%..+391% | +24%..+257% * | -2%..+64% * | -1%..+70% * | -14%..+894% * | -11%..+57% * | -0%..+387% * |

What the assist hook added, medians per run (tokens are bytes / 4, an estimate):

| model | arm | searches | blocks | bytes | tokens added (est.) |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | assist | 11 | 10 | 8,637 | 2,159 |
| claude-code/claude-opus-5-5 | assist | 13 | 12 | 9,284 | 2,321 |
| claude-code/claude-sonnet-5-5 | assist | 9 | 7 | 5,445 | 1,361 |

replay-codecite-189-v2, arms channels: 3 models, 5 epochs per sample, at most 7 sandboxes: Inspect ran 38 min (exit 0).
