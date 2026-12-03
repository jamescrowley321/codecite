# Cold-cache search (#308, #342)

Where a search spends its time when the database is not in the page cache,
what moving each document's text to its own table does to it (#308), and what
pre-cutting phase 1 to the best raw scores does on top (#342).

## Scripts

- `run_index.py <run_dir> --binary <bin> --checkout-root <dir>` indexes Linux, Kubernetes and Keycloak
  from clean local checkouts at the pins in `../fts-tuning/corpora.toml` and
  FHIR from its committed manifest, each into `data/<corpus>-1` with a private
  copy of the cache. It writes `index-metadata.json` (the binary's SHA-256, as
  `../fts-tuning/search_baseline.py` expects) and one `index.jsonl` row per
  corpus: chunks, database bytes, fresh wall seconds.
- `profile.py <run_dir> --binary <bin> --corpus <c>...` takes each
  exact-symbol query of `../fts-tuning/queries.json`, evicts the database and
  binary from the page cache (`posix_fadvise(DONTNEED)`), runs one
  `codecite search` under `strace -f -y -e trace=pread64`, and maps every
  4 KiB page it read to its b-tree and page type with `dbstat`. It prints JSON.
- `compare.py <base_run> <branch_run> --prefix <p>` puts two runs of
  `../fts-tuning/search_baseline.py` side by side, with the load averages, and
  fails if any query's ranked citations differ.
- `warm_ab.py <base_run> <base_bin> <branch_run> <branch_bin>` runs every
  query of `../fts-tuning/queries.json` warm, in `cli` and `mcp` mode,
  alternating base and branch on every call, and fails if their citations
  differ.
- `precut_rate.py <run_dir> --binary <probe> --factor <n>...` runs every
  query once with a probe binary built from `precut-probe.patch` (not part of
  the product: it reads the factor from `PROBE_FACTOR` and prints how phase 1
  ended) and tables, per corpus and class, how many cuts held every match
  (`Complete`), were proved (`Proved`), had no match (`Empty`) or ran the
  full statement (`Full`: the cut could not be proved, or a filter or more
  than 8 boosted names skipped it).

Run the indexer as a `systemd-run --user` unit with `--setenv=PATH="$PATH"`
(the unit's own PATH has no `sqlite3`).

## Base: where the cold reads go

`results/profile-base.json`: the base binary (`d9d7701`, schema 15) on its own
fresh index, all exact-symbol queries summed.

| B-tree, page type | Linux reads | Share | FHIR reads | Share |
| --- | ---: | ---: | ---: | ---: |
| `document` overflow | 826,182 | 73.8% | 64,129 | 68.1% |
| `chunk` leaf | 127,619 | 11.4% | 11,240 | 11.9% |
| `document` leaf | 124,548 | 11.1% | 15,564 | 16.5% |
| `chunk_fts_docsize` leaf | 32,406 | 2.9% | 1,667 | 1.8% |
| `chunk_fts_data` leaf | 6,965 | 0.6% | 1,157 | 1.2% |
| Total | 1,120,181 | | 94,166 | |

Phase 1 of search reads `document.role` and `document.role_weight` for every
candidate chunk. Both columns sit after `document.text`, a whole file's text,
so SQLite follows each text's overflow chain page by page to reach them. The
FTS index itself is about 1% of the reads.

## Branch: document text in its own table

`ae29674` moves `document.text` into `document_text` (migration 0016), so a
`document` row is a few short columns and phase 1 never touches a text.

`results/profile-branch.json`, same queries, summed:

| B-tree, page type | Linux base | Linux branch | FHIR base | FHIR branch |
| --- | ---: | ---: | ---: | ---: |
| `document` overflow | 826,182 | 0 | 64,129 | 0 |
| `chunk` leaf | 127,619 | 127,616 | 11,240 | 11,240 |
| `document` leaf | 124,548 | 11,726 | 15,564 | 1,497 |
| `chunk_fts_docsize` leaf | 32,406 | 32,406 | 1,667 | 1,667 |
| `chunk_fts_data` leaf | 6,965 | 6,769 | 1,157 | 1,150 |
| `document_text` overflow | 0 | 613 | 0 | 278 |
| Total (all page types) | 1,120,181 | 180,698 | 94,166 | 16,158 |

What is left is one `chunk` leaf and one `chunk_fts_docsize` leaf per
candidate chunk.

`results/summary.md` (`--cold`, base then branch, 44 queries, ranked
citations identical): exact-symbol `cli-cold` p95 falls from 11,232 to 5,370 ms
on Linux and from 3,318 to 1,254 ms on FHIR; cold p50 falls 30–65% on every
class that scores candidates. Database sizes move by under 0.2%, fresh index
time by at most +6% (FHIR).

The host was shared (load average 2–16, from a VM and other sessions), so
batch timings drift. The warm rows of the cold run and two interleaved warm
batch reruns (`results/warm-batch-1.md`, `results/warm-batch-2.md`) flagged
rises over 10%: FHIR `cli` on every class (behaviour, broad-term,
exact-symbol, path-filter, rare-term, miss; broad-term p50 +116 ms in batch 1),
FHIR `mcp` on path-filter, rare-term and miss, and a few `mcp` p95 rows
elsewhere (Linux rare-term +225% in the cold run's warm rows). A batch runs
one binary for seconds at a time, so a load swing lands on one side.

`warm_ab.py` settles each flagged row by alternating every call: every query of
every class on all four corpora, `cli` and `mcp`, base and branch back to back,
with the side that goes first flipping each round. With the host quiet (load
1.3–6.6):

- `results/warm-ab.md` (30 rounds, all 44 queries): the branch is faster on
  every class with many candidates (exact-symbol, ambiguous-symbol,
  behaviour, broad-term, path-filter), 14–63% at p50 in both modes on all
  four corpora.
  FHIR behaviour p50 73.1 → 47.3 ms, broad-term 104.2 → 72.1 ms,
  exact-symbol 95.0 → 63.5 ms, path-filter 38.0 → 31.0 ms; Linux rare-term
  `mcp` p95 4.2 → 4.4 ms (+3.0%). Two `cli` miss rows rose: FHIR p50 3.3 →
  3.9 ms, Kubernetes p95 4.6 → 5.6 ms.
- `results/warm-ab-short.md` (300 rounds, miss and rare-term only, the
  classes whose calls take a few milliseconds): every row within +5% or faster,
  FHIR `cli` miss p50 3.1 → 3.0 ms, Kubernetes `cli` miss p95 3.8 → 4.0 ms. The
  miss rises were process-start jitter; a miss never reaches scoring.

No warm row rises by more than 10% once the calls alternate. The first,
FHIR-only A/B (`results/warm-ab-fhir.md`, 80 rounds, an earlier version of
`warm_ab.py` with three queries) agrees.

## Pre-cut: rank the best raw scores only (#342)

After #308, a cold search still read one `chunk` leaf and one
`chunk_fts_docsize` leaf per candidate. #342 has phase 1 run an FTS5-only
statement first, keeping the `20 × limit` matches with the best raw
`bm25()`, adds every chunk a name boost could lift, and scores only those
with the ranking statement's own SQL. The cut stands when the pre-cut held
every match or when the `limit`-th score is strictly above the last pre-cut
raw score times the largest role weight; otherwise the full statement runs,
so the results never change. Base is `feat/skip-minified-generated`
(#250); both binaries build the same index, byte for byte in size.

**Fallback rate** (`results/precut-rate.md`, all 44 queries with their path
filters, probe patch on the final `search.rs`): no proof failed at factor 10,
20 or 50. 32 or 33 cuts were proved, 3 or 4 held every match (rare terms), the
4 misses matched nothing (`Empty`), and the 4 path-filter searches skipped the
cut (`Full`). The first run (`results/precut-rate-unfiltered-cut.md`), before
filtered searches skipped the cut and before `Empty`, ran the path-filter
queries without their filter; it proved 36 or 37 cuts and counted misses as
complete.

**Page reads** (`results/precut-reads.md`, `results/profile-precut-*.json`,
one cold search each):

| Corpus | Query | Base | Factor 10 | Factor 20 | Factor 50 |
| --- | --- | ---: | ---: | ---: | ---: |
| linux | `vfs_read` | 37,131 | 9,079 | 9,322 | 9,604 |
| linux | `vfs_write` | 33,425 | 8,843 | 9,028 | 9,414 |
| linux | `do_sys_openat2` | 33,658 | 8,724 | 8,910 | 9,487 |
| linux | `tcp_v4_connect` | 13,856 | 5,334 | 5,438 | 5,747 |
| linux | `task_struct` | 49,079 | 17,368 | 17,541 | 17,850 |
| linux | `sock_create` | 22,605 | 7,178 | 7,361 | 7,750 |
| fhir | `FhirContext` | 9,215 | 2,141 | 2,503 | 2,925 |
| fhir | `RestfulServer` | 6,469 | 1,357 | 1,462 | 1,648 |

2.6 to 4.4 times fewer reads. The factor barely moves them, so 20 stays: it
leaves room for the proof on queries whose best matches are tests or docs,
whose role weight is below 1.0. The first profile of `task_struct` read 570k
pages: FTS5 took `chunk_fts.rowid IN (json_each(...))` as a rowid constraint
and re-read the phrase's doclists once per candidate. A unary `+` in front of
the column keeps it a filter on one MATCH walk, and a plan test asserts it.

**Cold** (`results/precut-summary.md`, `--cold`, base then branch, ranked
citations identical for all 44 queries; its warm `cli` and `mcp` rows come
from `compare.py`'s batch runs, which don't alternate base and branch, and
`warm_ab.py` below supersedes them, as it did for #308): exact-symbol `cli-cold` p95 falls
from 4,324 to 1,154 ms on Linux and from 834 to 195 ms on FHIR, and every
class that scores candidates falls 64–78% at p50 cold. A first run that cut
filtered searches too (`results/precut-summary-unfiltered-cut.md`) had warm
path-filter searches 91–172% slower on FHIR and Kubernetes: the pre-cut
computes `bm25()` for every match, while the full statement does so only for
the rows that pass the path filter. A language, path or `only` filter now
skips the cut, and path-filter runs at the base's speed.

**Warm** (`results/warm-ab-precut.md`, 30 rounds alternating every call,
load 4–14): the classes with many candidates got faster at p50 on all four
corpora in both modes, 13–28% for exact-symbol and behaviour, except Linux
ambiguous-symbol and broad-term `mcp` (+3.5%, +4.9%). Path-filter, rare-term
and miss rows rise by at most 7.2% at p50 but one, FHIR `cli` miss (3.5 →
4.2 ms), which the short run settles.

**Warm, few-match classes** (`results/warm-ab-precut-short.md`, 300 rounds of
miss and rare-term): a first run had FHIR `mcp` miss 12% and rare-term 14%
slower at p50 (0.2–0.3 ms). A search with no match still ran the boosted
chunk lookup and the restricted ranking, and one whose pre-cut held every
match still ran the lookup, though neither can change the answer. Since
`c82d2cc` an empty pre-cut returns at once and a complete one skips the
lookup. Rerun with it: every row within +7.1% at p50 (FHIR `mcp` rare-term,
1.7 → 1.9 ms, the pre-cut's own full-text walk), FHIR `mcp` miss 14% faster,
and ranked citations identical on every call. The 30-round run predates
`c82d2cc`, which touches only searches with fewer than `20 × limit` matches.

**Retrieval benchmark** (`results/retrieval-bench-precut.md`,
`codecite-bench` on the retrieval benchmark's corpus, after `c82d2cc`): the
base's and the branch's outputs are byte for byte the same, ranks of every
query that isn't first included. CI reruns it on every PR's head.

**Covering table: not built.** The plan kept a narrower table of the ranking
columns in reserve for the fallback. With no fallback on any of the 44
queries, a search reads the cut's `N` chunks and a few boosted ones, and a
covering table would only speed the fallback.
