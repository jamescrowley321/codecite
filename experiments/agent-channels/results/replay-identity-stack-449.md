**Quick tier** (the gate run): a losing pair is rerun on the full tier, at more epochs, before it blocks. The gate is Claude Code's panel; pi's models are reported beside it.

**Task: `replay-identity-stack-449`**

Gate: any sure drop in pass rate, or time more than 25% up, is a loss; tokens are reported, never a loss (docs/design.md, Success criteria).

| model | arm | runs | used tool | pass | fails | timeouts | sandbox errors | median tokens | median time | verdict |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 5 | 0/5 | 0% | 5 | 0 | 0 | 517,611 | 130s |  |
| claude-code/claude-haiku-5-5 | codecite | 5 | 5/5 | 0% | 5 | 0 | 0 | 755,060 | 141s | vs baseline: no loss (pass +0%..+0%, tokens -19%..+136%, time -17%..+39%) |
| claude-code/claude-haiku-5-5 | agents-md | 5 | 5/5 | 0% | 5 | 0 | 0 | 906,227 | 111s | vs baseline: reported, not gated (pass +0%..+0%, tokens -3%..+89%, time -54%..+52%); vs codecite: reported, not gated (pass +0%..+0%, tokens -26%..+52%, time -58%..+40%) |
| claude-code/claude-haiku-5-5 | assist | 5 | 5/5 | 20% | 4 | 0 | 0 | 518,266 | 120s | vs baseline: no loss (pass +0%..+60%, tokens -45%..+59%, time -25%..+18%); vs codecite: reported, not gated (pass +0%..+60%, tokens -58%..+18%, time -31%..+12%); vs agents-md: reported, not gated (pass +0%..+60%, tokens -54%..-8%, time -39%..+101%) |
| claude-code/claude-haiku-5-5 | plugin | 5 | 2/5 | 0% | 5 | 0 | 0 | 722,178 | 153s | vs baseline: not measured (codecite used in 2 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 2 of 5 runs), reported, not gated; vs agents-md: not measured (codecite used in 2 of 5 runs), reported, not gated; vs assist: not measured (codecite used in 2 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | baseline | 5 | 0/5 | 80% | 1 | 0 | 0 | 318,747 | 202s |  |
| claude-code/claude-opus-5-5 | codecite | 5 | 0/5 | 40% | 3 | 0 | 0 | 403,662 | 158s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-opus-5-5 | agents-md | 5 | 0/5 | 100% | 0 | 0 | 0 | 359,123 | 172s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | assist | 5 | 5/5 | 80% | 1 | 0 | 0 | 323,164 | 182s | vs baseline: no loss (pass -40%..+40%, tokens -30%..+40%, time -36%..+87%); vs codecite: reported, not gated (pass -20%..+100%, tokens -34%..-7%, time -39%..+93%); vs agents-md: reported, not gated (pass -60%..+0%, tokens -41%..+4%, time -28%..+24%) |
| claude-code/claude-opus-5-5 | plugin | 5 | 0/5 | 20% | 4 | 0 | 0 | 435,174 | 175s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs agents-md: not measured (codecite used in 0 of 5 runs), reported, not gated; vs assist: not measured (codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | baseline | 5 | 0/5 | 100% | 0 | 0 | 0 | 205,679 | 81s |  |
| claude-code/claude-sonnet-5-5 | codecite | 5 | 0/5 | 100% | 0 | 0 | 0 | 102,520 | 25s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-sonnet-5-5 | agents-md | 5 | 0/5 | 60% | 2 | 0 | 0 | 337,798 | 74s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | assist | 5 | 5/5 | 80% | 1 | 0 | 0 | 182,971 | 108s | vs baseline: no loss (pass -60%..+0%, tokens -31%..+29%, time -54%..+57%); vs codecite: reported, not gated (pass -60%..+0%, tokens -43%..+137%, time +9%..+397%); vs agents-md: reported, not gated (pass -40%..+80%, tokens -51%..-18%, time -50%..+155%) |
| claude-code/claude-sonnet-5-5 | plugin | 5 | 0/5 | 60% | 2 | 0 | 0 | 302,022 | 49s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs agents-md: not measured (codecite used in 0 of 5 runs), reported, not gated; vs assist: not measured (codecite used in 0 of 5 runs), reported, not gated |

Medians from the transcripts, and the upstream providers that served the model calls:

| model | arm | turns | output tokens | model time | other time | decode rate | normalised time | providers |
|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 15 | 10,166 | 46s | 83s | 215 tok/s | 129s | - |
| claude-code/claude-haiku-5-5 | codecite | 17 | 14,647 | 61s | 80s | 218 tok/s | 147s | - |
| claude-code/claude-haiku-5-5 | agents-md | 16 | 11,883 | 55s | 52s | 215 tok/s | 112s | - |
| claude-code/claude-haiku-5-5 | assist | 14 | 11,269 | 54s | 61s | 219 tok/s | 118s | - |
| claude-code/claude-haiku-5-5 | plugin | 15 | 10,699 | 50s | 107s | 215 tok/s | 151s | - |
| claude-code/claude-opus-5-5 | baseline | 12 | 7,856 | 68s | 127s | 116 tok/s | 203s | - |
| claude-code/claude-opus-5-5 | codecite | 12 | 6,612 | 56s | 78s | 118 tok/s | 164s | - |
| claude-code/claude-opus-5-5 | agents-md | 10 | 7,809 | 72s | 111s | 117 tok/s | 174s | - |
| claude-code/claude-opus-5-5 | assist | 12 | 8,480 | 74s | 111s | 115 tok/s | 179s | - |
| claude-code/claude-opus-5-5 | plugin | 12 | 7,015 | 62s | 115s | 116 tok/s | 176s | - |
| claude-code/claude-sonnet-5-5 | baseline | 9 | 4,125 | 32s | 48s | 127 tok/s | 81s | - |
| claude-code/claude-sonnet-5-5 | codecite | 4 | 2,644 | 19s | 9.1s | 136 tok/s | 27s | - |
| claude-code/claude-sonnet-5-5 | agents-md | 12 | 4,076 | 34s | 44s | 113 tok/s | 73s | - |
| claude-code/claude-sonnet-5-5 | assist | 8 | 4,034 | 35s | 75s | 129 tok/s | 109s | - |
| claude-code/claude-sonnet-5-5 | plugin | 9 | 3,933 | 32s | 22s | 136 tok/s | 53s | - |

95% intervals, second arm against the first (* wholly past the gate's margin on either side of 0 for pass and time, outside 5% either side for the rest; tokens are never starred):

| model | arms | pass | tokens | time | turns | output tokens | model time | other time | decode rate | normalised time |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codecite vs baseline | +0..+0 pts | -19%..+136% | -17%..+39% | -15%..+36% * | +6%..+78% * | +5%..+79% * | -39%..+75% * | -4%..+12% * | -17%..+43% * |
| claude-code/claude-haiku-5-5 | agents-md vs baseline | +0..+0 pts | -3%..+89% | -54%..+52% | -20%..+36% * | -17%..+62% * | -14%..+48% * | -83%..+80% * | -5%..+9% * | -55%..+52% * |
| claude-code/claude-haiku-5-5 | assist vs baseline | +0..+60 pts | -45%..+59% | -25%..+18% | -30%..+33% * | -19%..+53% * | -16%..+51% * | -41%..+33% * | -4%..+6% * | -24%..+19% * |
| claude-code/claude-haiku-5-5 | plugin vs baseline | +0..+0 pts | -23%..+92% | -1%..+63% | -25%..+33% * | -16%..+30% * | -11%..+26% * | -6%..+135% * | -5%..+7% * | -1%..+63% * |
| claude-code/claude-haiku-5-5 | agents-md vs codecite | +0..+0 pts | -26%..+52% | -58%..+40% | -17%..+27% * | -35%..+19% * | -35%..+16% * | -82%..+87% * | -11%..+8% * | -60%..+33% * |
| claude-code/claude-haiku-5-5 | assist vs codecite | +0..+60 pts | -58%..+18% | -31%..+12% | -28%..+18% * | -44%..+6% * | -42%..+15% * | -38%..+27% * | -9%..+3% * | -34%..+11% * |
| claude-code/claude-haiku-5-5 | plugin vs codecite | +0..+0 pts | -41%..+32% | -12%..+52% | -29%..+18% * | -41%..-4% * | -40%..-2% * | -2%..+111% * | -11%..+6% * | -14%..+55% * |
| claude-code/claude-haiku-5-5 | assist vs agents-md | +0..+60 pts | -54%..-8% | -39%..+101% | -28%..+25% * | -34%..+31% * | -29%..+26% * | -59%..+325% * | -7%..+5% * | -40%..+103% * |
| claude-code/claude-haiku-5-5 | plugin vs agents-md | +0..+0 pts | -29%..+10% | -23%..+156% | -25%..+25% * | -34%..+26% * | -26%..+20% * | -28%..+650% * | -8%..+7% * | -23%..+158% * |
| claude-code/claude-haiku-5-5 | plugin vs assist | -60..+0 pts | -12%..+92% | +3%..+76% | -25%..+43% * | -31%..+31% * | -29%..+28% * | +4%..+152% * | -5%..+6% * | +2%..+78% * |
| claude-code/claude-opus-5-5 | codecite vs baseline | -80..+20 pts | -0%..+74% | -54%..+75% | -20%..+20% * | -29%..+26% * | -28%..+18% * | -65%..+130% * | -6%..+7% * | -54%..+76% * |
| claude-code/claude-opus-5-5 | agents-md vs baseline | +0..+60 pts | -11%..+65% | -28%..+77% | -33%..+27% * | -12%..+48% * | -13%..+45% * | -59%..+158% * | -6%..+4% * | -27%..+79% * |
| claude-code/claude-opus-5-5 | assist vs baseline | -40..+40 pts | -30%..+40% | -36%..+87% | -23%..+20% * | -29%..+35% * | -26%..+36% * | -44%..+158% * | -5%..+2% * | -38%..+85% * |
| claude-code/claude-opus-5-5 | plugin vs baseline | -100..+0 pts | -2%..+88% | -32%..+80% | -23%..+25% * | -23%..+12% * | -23%..+14% * | -39%..+169% * | -4%..+3% | -32%..+81% * |
| claude-code/claude-opus-5-5 | agents-md vs codecite | +20..+100 pts * | -17%..+28% | -42%..+84% | -17%..+18% * | -21%..+68% * | -10%..+67% * | -61%..+147% * | -8%..+7% * | -42%..+87% * |
| claude-code/claude-opus-5-5 | assist vs codecite | -20..+100 pts | -34%..-7% | -39%..+93% | -17%..+9% * | -19%..+52% * | -21%..+50% * | -54%..+147% * | -7%..+5% * | -40%..+93% * |
| claude-code/claude-opus-5-5 | plugin vs codecite | -80..+40 pts | -13%..+45% | -41%..+87% | -17%..+25% * | -29%..+26% * | -23%..+25% * | -52%..+157% * | -6%..+7% * | -41%..+89% * |
| claude-code/claude-opus-5-5 | assist vs agents-md | -60..+0 pts | -41%..+4% | -28%..+24% | -23%..+20% * | -39%..+21% * | -36%..+25% * | -36%..+110% * | -6%..+6% * | -28%..+21% * |
| claude-code/claude-opus-5-5 | plugin vs agents-md | -100..-40 pts * | -22%..+63% | -23%..+31% | -21%..+50% * | -37%..-1% * | -35%..+4% * | -30%..+119% * | -5%..+7% * | -22%..+29% * |
| claude-code/claude-opus-5-5 | plugin vs assist | -100..+0 pts | +6%..+81% | -25%..+49% | -17%..+25% * | -29%..+25% * | -29%..+23% * | -34%..+81% * | -3%..+5% | -25%..+51% * |
| claude-code/claude-sonnet-5-5 | codecite vs baseline | +0..+0 pts | -61%..+55% | -76%..+2% | -67%..+22% * | -47%..+1% * | -49%..-4% * | -91%..+8% * | +1%..+15% * | -75%..+2% * |
| claude-code/claude-sonnet-5-5 | agents-md vs baseline | -80..+0 pts | +11%..+85% | -47%..+49% | -17%..+44% * | -32%..+13% * | -11%..+21% * | -82%..+76% * | -21%..+5% * | -45%..+44% * |
| claude-code/claude-sonnet-5-5 | assist vs baseline | -60..+0 pts | -31%..+29% | -54%..+57% | -33%..+22% * | -22%..+19% * | -21%..+27% * | -81%..+110% * | -15%..+9% * | -51%..+61% * |
| claude-code/claude-sonnet-5-5 | plugin vs baseline | -80..+0 pts | +9%..+107% | -57%..+48% | -27%..+33% * | -10%..+15% * | -22%..+11% * | -79%..+76% * | -14%..+22% * | -57%..+54% * |
| claude-code/claude-sonnet-5-5 | agents-md vs codecite | -80..+0 pts | -6%..+268% | -9%..+374% | +0%..+225% * | -2%..+85% * | +12%..+111% * | -22%..+861% * | -26%..-2% * | -12%..+338% * |
| claude-code/claude-sonnet-5-5 | assist vs codecite | -60..+0 pts | -43%..+137% | +9%..+397% | -27%..+175% * | -5%..+93% * | -6%..+116% * | -5%..+1465% * | -21%..+2% * | +6%..+353% * |
| claude-code/claude-sonnet-5-5 | plugin vs codecite | -80..+0 pts | -5%..+315% | -41%..+363% | -18%..+200% * | -4%..+85% * | -11%..+101% * | -58%..+1183% * | -20%..+14% * | -36%..+341% * |
| claude-code/claude-sonnet-5-5 | assist vs agents-md | -40..+80 pts | -51%..-18% | -50%..+155% | -38%..+10% * | -21%..+43% * | -27%..+23% * | -79%..+788% * | -10%..+29% * | -45%..+146% * |
| claude-code/claude-sonnet-5-5 | plugin vs agents-md | -60..+60 pts | -27%..+27% | -59%..+63% | -33%..+11% * | -14%..+40% * | -29%..+15% * | -80%..+159% * | -6%..+39% * | -54%..+77% * |
| claude-code/claude-sonnet-5-5 | plugin vs assist | -80..+40 pts | +9%..+133% | -64%..+31% | -20%..+50% * | -18%..+22% * | -33%..+30% * | -86%..+137% * | -15%..+29% * | -64%..+34% * |

What the assist hook added, medians per run (tokens are bytes / 4, an estimate):

| model | arm | searches | blocks | bytes | tokens added (est.) |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | assist | 6 | 5 | 4,110 | 1,028 |
| claude-code/claude-opus-5-5 | assist | 5 | 4 | 3,126 | 782 |
| claude-code/claude-sonnet-5-5 | assist | 4 | 3 | 2,681 | 670 |

replay-identity-stack-449, arms channels: 3 models, 5 epochs per sample, at most 7 sandboxes: Inspect ran 24 min (exit 0).
