# codecite against rg, git grep and CodeGraph (#335)

What one lexical lookup costs an agent with each tool it might reach for, on
small and large repositories, with a warm and a cold page cache. Process start
is included in every number: an agent pays it on every call.

## What is measured

- **Tools.** `rg -n -w -F -- T`, `rg -l -w -F -- T`, `git grep -n -w -F -- T`,
  `codecite search <corpus> T`, `codecite grep <corpus> -F T`,
  `codecite def <corpus> T` and `codegraph query T -p <tree>` (CodeGraph
  1.6.0), human output, default limits, each run at the work tree's root.
  `codecite def` runs only on symbol and miss questions.
- **Questions** (`questions.json`) are single tokens, so every tool can take
  the same one: exact symbols, an ambiguous symbol, a rare term, a broad term
  and a miss. Keycloak, Kubernetes and Linux reuse the one-token labels of
  `../fts-tuning/queries.json` at its pins. The five history repositories
  (blind-peer-review, codecite, identity-model, identity-stack,
  terraform-provider-descope) get seven hand-picked questions each at the pins
  in `evals/history/`. `bench.py validate` checks every class's rule with
  `git grep` before a run and refuses the file if one fails. Two frozen
  fts-tuning texts are re-cased to their source spelling, `totpAppFreeOTPName`
  (Keycloak) and `RunKubelet` (Kubernetes): the fts-tuning labels are
  lowercase FTS tokens, and `rg`/`git grep` here are case-sensitive.
- **Work trees.** Each repository is a private detached clone at its pin
  under the run directory, indexed by codecite (as a `local` source, into the
  run's own `XDG_DATA_HOME`) and by `codegraph init`.
- **Warm:** one untimed sweep, then 10 timed rounds. **Cold:** before every
  call, `posix_fadvise(DONTNEED)` on every file in the work tree (`.git/` and
  `.codegraph/` included), on the corpus database with its `-wal`/`-shm`, and
  on the tool's binary; 5 timed rounds (3 on Linux). Within a round the
  (question, tool) order is shuffled with a fixed seed.
- **Recorded:** wall ms, stdout bytes, exit code, lines, one JSON line per call
  in `results/calls-<repo>.jsonl`; load averages and tool versions in
  `results/metadata.json`; index timings in `results/index.jsonl`.
  `results/summary.md` has the p50/p95 table for every repository.

## Rerun

```sh
cargo build --release --locked -p codecite
systemd-run --user --unit=cli-vs-rg --setenv=PATH="$PATH" --setenv=RG="$RG" \
  --working-directory="$PWD" experiments/cli-vs-rg/run.sh /var/tmp/cli-vs-rg
python3 -m unittest experiments/cli-vs-rg/test_bench.py
```

The history clones come from `evals/history/run.sh`; Keycloak, Kubernetes and
Linux from `~/repos/<name>`. The full matrix took about 30 minutes to measure
here, after about 15 minutes of indexing (Linux: codecite 228 s, CodeGraph
507 s). `INDEX=0` reuses a run directory's trees and indexes.

## Results

Run on 2026-11-28, codecite at this branch, ripgrep 15.1.0, git 2.34.1. Load
averages (1 min) were 1.1 to 2.1 for the small repositories, 1.8 to 4.6 for
Keycloak, 4.6 to 8.2 for Kubernetes and 8.2 to 8.4 for Linux, so the large
repositories' numbers carry the host's ±50% swing.

p50 wall ms (p95 in `results/summary.md`):

| repository | state | rg -n | rg -l | git grep | codecite search | codecite grep | codecite def | codegraph |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| small (range of five) | warm | 5.3–8.1 | 5.3–7.9 | 3.7–5.4 | 3.8–4.9 | 4.6–9.7 | 2.7–2.8 | 138–142 |
| small (range of five) | cold | 17–24 | 17–24 | 11–15 | 23–40 | 30–86 | 17–18 | 146–175 |
| keycloak | warm | 23 | 23 | 47 | 23 | 47 | 3.2 | 272 |
| keycloak | cold | 143 | 143 | 104 | 337 | 799 | 21 | 648 |
| kubernetes | warm | 49 | 46 | 135 | 35 | 33 | 3.9 | 330 |
| kubernetes | cold | 313 | 307 | 262 | 480 | 1,199 | 30 | 680 |
| linux | warm | 116 | 112 | 347 | 67 | 277 | 3.5 | 722 |
| linux | cold | 1,070 | 1,106 | 813 | 1,919 | 4,892 | 29 | 993 |

Output size differs by orders of magnitude on large repositories: on
Kubernetes `rg -n` prints a median 673 KB per question, `codecite search`
765 bytes; on Keycloak 36 KB against 937 bytes.

### Do small repositories lose cold to rg?

Yes, on the full-text commands. With a cold cache, `git grep` (11–15 ms) beats
every codecite command on every question class in all five small
repositories, and `rg` (17–24 ms) beats `codecite search` (23–40 ms) and
`codecite grep` (30–86 ms). `codecite def` (17–18 ms) ties `rg` on symbols
and misses but still loses to `git grep` by 4–6 ms. Warm, codecite is level
or ahead: `codecite def` at 2.7 ms and `codecite search` at 3.8–4.9 ms against
`rg` at 5–8 ms and `git grep` at 4–5 ms. On a small repository every tool
answers in tens of milliseconds, so the cold loss costs an agent little.

### Every case where rg or git grep wins

A (class, state) where `rg -n`, `rg -l` or `git grep -n` has a lower p50
than every codecite command that ran on that class (`results/summary.md`):

- **blind-peer-review, codecite, identity-model, identity-stack,
  terraform-provider-descope — cold:** every class (exact-symbol,
  ambiguous-symbol, rare-term, broad-term, miss), `git grep` always, `rg` on
  some.
- **identity-stack — warm, broad-term:** `git grep` 4.1 ms against
  `codecite search` 4.1 ms, a tie at the rounding.
- **keycloak — warm, rare-term:** `rg` 23–24 ms against `codecite search`
  31 ms.
- **keycloak — cold:** ambiguous-symbol (`git grep` 106 ms against
  `codecite def` 196 ms), rare-term (103 ms against `codecite search` 504 ms),
  broad-term (112 ms against 271 ms).
- **kubernetes — cold:** ambiguous-symbol (`git grep` 265 ms against
  `codecite def` 268 ms), rare-term (252 ms against 588 ms), broad-term
  (274 ms against 476 ms).
- **linux — cold:** broad-term only (`git grep` 842 ms against
  `codecite search` 1,917 ms).

Everywhere else codecite wins: warm on every large repository class but
Keycloak's rare term, and cold on exact symbols and misses on all three large
repositories, where `codecite def` answers in 21–30 ms p50 against 0.1–1.1 s
for `rg` and `git grep`. CodeGraph's `query` is the slowest tool warm on every
repository (138–722 ms) and beats `rg` cold only on Linux.

### What it means for Search speed

The cold full-text path is where codecite loses: `codecite search` and
`codecite grep` take 1.8 to 6 times as long as `git grep` on a cold cache,
and `codecite grep` is the slower of the two (4.9 s p50 on Linux cold). Symbol
lookups through `codecite def` already win everywhere warm and on large
repositories cold.
