**Quick tier** (the gate run): a losing pair is rerun on the full tier, at more epochs, before it blocks. The gate is Claude Code's panel; pi's models are reported beside it.

**Task: `replay-identity-stack-449`**

Gate: any sure drop in pass rate, or time more than 25% up, is a loss; tokens are reported, never a loss (docs/design.md, Success criteria).

| model | arm | runs | used tool | pass | fails | timeouts | sandbox errors | median tokens | median time | verdict |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 5 | 0/5 | 20% | 4 | 0 | 0 | 624,047 | 158s |  |
| claude-code/claude-haiku-5-5 | codecite | 5 | 5/5 | 20% | 4 | 0 | 0 | 658,190 | 147s | vs baseline: no loss (pass -40%..+40%, tokens -24%..+86%, time -32%..+62%) |
| claude-code/claude-haiku-5-5 | codegraph | 5 | 5/5 | 40% | 3 | 0 | 0 | 657,460 | 193s | vs baseline: reported, not gated (pass -40%..+80%, tokens -21%..+80%, time -6%..+113%); vs codecite: reported, not gated (pass -40%..+80%, tokens -27%..+40%, time -14%..+55%) |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 5 | 5/5 | 0% | 5 | 0 | 0 | 692,802 | 150s | vs baseline: reported, not gated (pass -60%..+0%, tokens -25%..+73%, time -28%..+65%); vs codecite: reported, not gated (pass -60%..+0%, tokens -28%..+46%, time -32%..+49%); vs codegraph: reported, not gated (pass -80%..+0%, tokens -30%..+33%, time -31%..+13%) |
| claude-code/claude-haiku-5-5 | codecite-directive | 5 | 5/5 | 0% | 5 | 0 | 0 | 805,907 | 132s | vs baseline: reported, not gated (pass -60%..+0%, tokens -1%..+114%, time -56%..+45%); vs codecite: reported, not gated (pass -60%..+0%, tokens -7%..+74%, time -59%..+7%); vs codegraph: reported, not gated (pass -80%..+0%, tokens -9%..+58%, time -64%..-12%); vs codegraph-nohook: reported, not gated (pass +0%..+0%, tokens -6%..+61%, time -58%..+2%) |
| claude-code/claude-opus-5-5 | baseline | 5 | 0/5 | 60% | 2 | 0 | 0 | 315,025 | 252s |  |
| claude-code/claude-opus-5-5 | codecite | 5 | 0/5 | 100% | 0 | 0 | 0 | 399,180 | 231s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-opus-5-5 | codegraph | 5 | 0/5 | 100% | 0 | 0 | 0 | 353,200 | 243s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs, codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | codegraph-nohook | 5 | 1/5 | 40% | 3 | 0 | 0 | 309,876 | 211s | vs baseline: not measured (codegraph used in 1 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 1 of 5 runs, codecite used in 0 of 5 runs), reported, not gated; vs codegraph: not measured (codegraph used in 1 of 5 runs), reported, not gated |
| claude-code/claude-opus-5-5 | codecite-directive | 5 | 0/5 | 60% | 2 | 0 | 0 | 304,566 | 235s | vs baseline: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codegraph: not measured (codecite used in 0 of 5 runs, codegraph used in 0 of 5 runs), reported, not gated; vs codegraph-nohook: not measured (codecite used in 0 of 5 runs, codegraph used in 1 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | baseline | 5 | 0/5 | 80% | 1 | 0 | 0 | 187,795 | 114s |  |
| claude-code/claude-sonnet-5-5 | codecite | 5 | 0/5 | 100% | 0 | 0 | 0 | 237,359 | 66s | vs baseline: not measured (codecite used in 0 of 5 runs) |
| claude-code/claude-sonnet-5-5 | codegraph | 5 | 0/5 | 80% | 1 | 0 | 0 | 209,646 | 196s | vs baseline: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codecite: not measured (codegraph used in 0 of 5 runs, codecite used in 0 of 5 runs), reported, not gated |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 5 | 5/5 | 80% | 1 | 0 | 0 | 178,483 | 279s | vs baseline: reported, not gated (pass -40%..+40%, tokens -55%..+45%, time -50%..+488%); vs codecite: not measured (codecite used in 0 of 5 runs), reported, not gated; vs codegraph: reported, not gated (pass -40%..+40%, tokens -60%..+46%, time -43%..+189%) |
| claude-code/claude-sonnet-5-5 | codecite-directive | 5 | 5/5 | 80% | 1 | 0 | 0 | 233,744 | 68s | vs baseline: reported, not gated (pass -40%..+40%, tokens -36%..+84%, time -79%..+206%); vs codecite: reported, not gated (pass -60%..+0%, tokens -49%..+71%, time -55%..+426%); vs codegraph: not measured (codegraph used in 0 of 5 runs), reported, not gated; vs codegraph-nohook: reported, not gated (pass -40%..+40%, tokens -32%..+179%, time -86%..+68%) |

Medians from the transcripts, and the upstream providers that served the model calls:

| model | arm | turns | output tokens | model time | other time | decode rate | normalised time | providers |
|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 16 | 11,130 | 51s | 95s | 224 tok/s | 160s | - |
| claude-code/claude-haiku-5-5 | codecite | 16 | 11,001 | 46s | 100s | 231 tok/s | 150s | - |
| claude-code/claude-haiku-5-5 | codegraph | 15 | 10,452 | 47s | 146s | 225 tok/s | 193s | - |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 17 | 10,773 | 49s | 100s | 231 tok/s | 148s | - |
| claude-code/claude-haiku-5-5 | codecite-directive | 18 | 9,753 | 49s | 83s | 210 tok/s | 127s | - |
| claude-code/claude-opus-5-5 | baseline | 12 | 7,915 | 83s | 172s | 96 tok/s | 252s | - |
| claude-code/claude-opus-5-5 | codecite | 11 | 8,221 | 87s | 140s | 95 tok/s | 228s | - |
| claude-code/claude-opus-5-5 | codegraph | 11 | 7,244 | 76s | 170s | 95 tok/s | 242s | - |
| claude-code/claude-opus-5-5 | codegraph-nohook | 11 | 6,197 | 73s | 130s | 92 tok/s | 208s | - |
| claude-code/claude-opus-5-5 | codecite-directive | 10 | 7,463 | 79s | 162s | 94 tok/s | 234s | - |
| claude-code/claude-sonnet-5-5 | baseline | 9 | 4,059 | 31s | 82s | 135 tok/s | 119s | - |
| claude-code/claude-sonnet-5-5 | codecite | 8 | 3,303 | 23s | 43s | 148 tok/s | 70s | - |
| claude-code/claude-sonnet-5-5 | codegraph | 10 | 3,737 | 26s | 168s | 141 tok/s | 200s | - |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 11 | 3,391 | 29s | 251s | 122 tok/s | 278s | - |
| claude-code/claude-sonnet-5-5 | codecite-directive | 10 | 4,062 | 28s | 40s | 142 tok/s | 72s | - |

95% intervals, second arm against the first (* wholly past the gate's margin on either side of 0 for pass and time, outside 5% either side for the rest; tokens are never starred):

| model | arms | pass | tokens | time | turns | output tokens | model time | other time | decode rate | normalised time |
|---|---|---|---|---|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codecite vs baseline | -40..+40 pts | -24%..+86% | -32%..+62% | -25%..+23% * | -31%..+25% * | -32%..+23% * | -40%..+131% * | -4%..+9% * | -31%..+64% * |
| claude-code/claude-haiku-5-5 | codegraph vs baseline | -40..+80 pts | -21%..+80% | -6%..+113% | -19%..+36% * | -32%..+8% * | -26%..+7% * | -6%..+237% * | -12%..+4% * | -9%..+112% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs baseline | -60..+0 pts | -25%..+73% | -28%..+65% | -12%..+36% * | -27%..+22% * | -28%..+19% * | -36%..+131% * | -6%..+7% * | -26%..+62% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs baseline | -60..+0 pts | -1%..+114% | -56%..+45% | -12%..+50% * | -34%..+3% * | -29%..+10% * | -72%..+92% * | -13%..+0% * | -57%..+39% * |
| claude-code/claude-haiku-5-5 | codegraph vs codecite | -40..+80 pts | -27%..+40% | -14%..+55% | -21%..+27% * | -25%..+11% * | -24%..+13% * | -12%..+93% * | -15%..+5% * | -14%..+52% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs codecite | -60..+0 pts | -28%..+46% | -32%..+49% | -11%..+42% * | -22%..+26% * | -21%..+29% * | -36%..+63% * | -10%..+7% * | -33%..+48% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codecite | -60..+0 pts | -7%..+74% | -59%..+7% | -12%..+58% * | -30%..+9% * | -22%..+15% * | -73%..+14% * | -16%..+1% * | -60%..+5% * |
| claude-code/claude-haiku-5-5 | codegraph-nohook vs codegraph | -80..+0 pts | -30%..+33% | -31%..+13% | -21%..+31% * | -4%..+23% * | -8%..+18% * | -38%..+11% * | -7%..+18% * | -30%..+14% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codegraph | -80..+0 pts | -9%..+58% | -64%..-12% | -11%..+60% * | -15%..+6% * | -10%..+12% * | -81%..-17% * | -14%..+7% * | -64%..-12% * |
| claude-code/claude-haiku-5-5 | codecite-directive vs codegraph-nohook | +0..+0 pts | -6%..+61% | -58%..+2% | -18%..+41% * | -25%..+2% * | -19%..+12% * | -74%..+4% * | -16%..+3% * | -56%..+2% * |
| claude-code/claude-opus-5-5 | codecite vs baseline | +0..+80 pts | -23%..+59% | -57%..+12% | -35%..+22% * | -33%..+20% * | -30%..+20% * | -84%..+36% * | -8%..+4% * | -57%..+11% * |
| claude-code/claude-opus-5-5 | codegraph vs baseline | +0..+80 pts | -32%..+42% | -25%..+41% | -35%..+22% * | -41%..+57% * | -39%..+53% * | -58%..+91% * | -8%..+3% * | -23%..+39% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs baseline | -80..+40 pts | -40%..+34% | -41%..+15% | -35%..+22% * | -50%..+1% * | -41%..-1% * | -55%..+25% * | -15%..+2% * | -46%..+14% * |
| claude-code/claude-opus-5-5 | codecite-directive vs baseline | -60..+60 pts | -41%..+29% | -20%..+20% | -41%..+11% * | -45%..+31% * | -38%..+22% * | -27%..+44% * | -9%..+12% * | -22%..+17% * |
| claude-code/claude-opus-5-5 | codegraph vs codecite | +0..+0 pts | -29%..+13% | -24%..+124% | -9%..+30% * | -23%..+51% * | -24%..+47% * | -49%..+503% * | -5%..+4% | -23%..+125% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs codecite | -100..-20 pts * | -39%..+5% | -38%..+94% | -18%..+27% * | -34%..-3% * | -29%..-5% * | -47%..+361% * | -13%..+3% * | -42%..+93% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codecite | -80..+0 pts | -47%..+2% | -17%..+117% | -27%..+18% * | -29%..+26% * | -28%..+16% * | -22%..+474% * | -5%..+13% * | -18%..+117% * |
| claude-code/claude-opus-5-5 | codegraph-nohook vs codegraph | -100..-20 pts * | -32%..+19% | -51%..+19% | -23%..+27% * | -50%..+10% * | -42%..+8% * | -64%..+81% * | -11%..+3% * | -53%..+19% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codegraph | -80..+0 pts | -40%..+15% | -33%..+34% | -27%..+18% * | -40%..+43% * | -38%..+33% * | -44%..+125% * | -5%..+13% * | -33%..+38% * |
| claude-code/claude-opus-5-5 | codecite-directive vs codegraph-nohook | -40..+80 pts | -34%..+31% | -19%..+73% | -29%..+18% * | -15%..+67% * | -12%..+40% * | -25%..+118% * | -4%..+17% * | -19%..+81% * |
| claude-code/claude-sonnet-5-5 | codecite vs baseline | +0..+60 pts | -27%..+86% | -84%..+32% | -47%..+0% * | -27%..+260% * | -42%..-20% * | -91%..+56% * | +3%..+548% * | -80%..+29% * |
| claude-code/claude-sonnet-5-5 | codegraph vs baseline | -40..+40 pts | -17%..+64% | -42%..+234% | -33%..+33% * | -28%..+307% * | -36%..+21% * | -47%..+441% * | -16%..+519% * | -41%..+220% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs baseline | -40..+40 pts | -55%..+45% | -50%..+488% | -27%..+56% * | -90%..+269% * | -28%..+10% * | -56%..+932% * | -91%..+434% * | -47%..+414% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs baseline | -40..+40 pts | -36%..+84% | -79%..+206% | -33%..+44% * | -27%..+342% * | -34%..+40% * | -87%..+375% * | -9%..+522% * | -75%..+193% * |
| claude-code/claude-sonnet-5-5 | codegraph vs codecite | -60..+0 pts | -36%..+53% | +30%..+445% * | +0%..+100% * | -14%..+29% * | -10%..+63% * | +31%..+968% * | -24%..+1% * | +30%..+395% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs codecite | -60..+0 pts | -65%..+31% | +56%..+807% * | -11%..+120% * | -87%..+23% * | +6%..+51% * | +79%..+1511% * | -92%..-1% * | +51%..+704% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codecite | -60..+0 pts | -49%..+71% | -55%..+426% | -25%..+100% * | -11%..+63% * | -10%..+89% * | -69%..+877% * | -17%..+2% * | -53%..+398% * |
| claude-code/claude-sonnet-5-5 | codegraph-nohook vs codegraph | -40..+40 pts | -60%..+46% | -43%..+189% | -20%..+40% * | -89%..+17% * | -24%..+39% * | -51%..+229% * | -91%..+11% * | -42%..+156% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codegraph | -40..+40 pts | -42%..+81% | -79%..+79% | -40%..+44% * | -21%..+46% * | -25%..+69% * | -88%..+81% * | -13%..+26% * | -78%..+75% * |
| claude-code/claude-sonnet-5-5 | codecite-directive vs codegraph-nohook | -40..+40 pts | -32%..+179% | -86%..+68% | -45%..+50% * | -13%..+879% * | -28%..+52% * | -92%..+88% * | -4%..+1079% * | -84%..+65% * |

What CodeGraph's prompt hook injected, medians per run (tokens are bytes / 4, an estimate); tier is how many runs reached each tier at most:

| model | arm | hook runs | tier | bytes | tokens added (est.) |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | codegraph | 1 | high 5 | 9,253 | 2,313 |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 1 | none 5 | 0 | 0 |
| claude-code/claude-opus-5-5 | codegraph | 1 | high 5 | 9,253 | 2,313 |
| claude-code/claude-opus-5-5 | codegraph-nohook | 1 | none 5 | 0 | 0 |
| claude-code/claude-sonnet-5-5 | codegraph | 1 | high 5 | 9,253 | 2,313 |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 1 | none 5 | 0 | 0 |

Calls that read or search files, median per run (does the tool displace them?):

| model | arm | Read | Grep | Glob | Bash |
|---|---|---|---|---|---|
| claude-code/claude-haiku-5-5 | baseline | 6 | 1 | 0 | 8 |
| claude-code/claude-haiku-5-5 | codecite | 4 | 0 | 0 | 8 |
| claude-code/claude-haiku-5-5 | codegraph | 4 | 2 | 0 | 7 |
| claude-code/claude-haiku-5-5 | codegraph-nohook | 6 | 2 | 0 | 6 |
| claude-code/claude-haiku-5-5 | codecite-directive | 4 | 2 | 0 | 4 |
| claude-code/claude-opus-5-5 | baseline | 0 | 0 | 0 | 12 |
| claude-code/claude-opus-5-5 | codecite | 0 | 0 | 0 | 11 |
| claude-code/claude-opus-5-5 | codegraph | 0 | 0 | 0 | 10 |
| claude-code/claude-opus-5-5 | codegraph-nohook | 0 | 0 | 0 | 10 |
| claude-code/claude-opus-5-5 | codecite-directive | 0 | 0 | 0 | 10 |
| claude-code/claude-sonnet-5-5 | baseline | 2 | 0 | 0 | 8 |
| claude-code/claude-sonnet-5-5 | codecite | 3 | 0 | 0 | 6 |
| claude-code/claude-sonnet-5-5 | codegraph | 0 | 0 | 0 | 9 |
| claude-code/claude-sonnet-5-5 | codegraph-nohook | 0 | 0 | 0 | 8 |
| claude-code/claude-sonnet-5-5 | codecite-directive | 4 | 0 | 0 | 6 |

replay-identity-stack-449, arms adoption: 3 models, 5 epochs per sample, at most 5 sandboxes: Inspect ran 54 min (exit 0).
