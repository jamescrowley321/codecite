# Search on large repositories: skip bm25() on common-word matches (#490)

**Goal:** make `codecite search` cheaper on large repositories with the same
results in the same order. No new option, no index change.

**Measured:** `bm25()` over every match is about 80% of a hot search on
Keycloak, Kubernetes and Linux. The second full-text pass, which ranks the 200
pre-cut candidates, is about 15%. Opening the file, reading rows and cutting
snippets come to about 1 ms. The phase table is on the issue.

**Decisions**

- A chunk without any of a query's rarer terms scores at most the sum of the
  other terms' `2.2 * IDF`. So score only the chunks that hold a rarer term, or
  that a name boost could lift, and keep the answer when its last result scores
  strictly more than that sum. Otherwise the pre-cut runs as before.
- The candidates go through the `_CUT` statement the pre-cut already uses, so
  score, filters and tie-breaks have one text.
- Three constants decide when to try: at most 8 terms, candidates at most a
  quarter of the matches, and at most 0.6 of the bound left out at first. They
  change the time, never the answer. Without them, plain-English questions got
  up to 30% slower.
- One-word queries gain nothing: every match holds the one term.

**Steps**

1. Test that a rare and a common word rank by the rare word's chunks, that a
   boosted chunk without the rare word still wins, and that random corpora with
   common and rare words rank as the full statement does, to the score's bits.
2. Add `Store::rank_rare` before the pre-cut in `Store::rank`.
3. Compare the full output of both binaries over the search-speed and benchmark
   queries, then run `search-speed compare`.
4. Update Ranking and Speed targets in `docs/design.md`.
