# Cut phase 1's per-candidate reads (#342) — plan

**Goal:** a cold search stops reading one `chunk` leaf (and the `document`
and `source` rows behind it) for every candidate chunk. After #308 that is
what is left of a cold search's page reads besides `chunk_fts_docsize`
(Linux: 127,616 `chunk` leaf reads of 180,698 over the exact-symbol queries;
cold exact-symbol 3.2 s p50, 5.4 s p95).

**Settled by the issue and `docs/design.md`:** the issue names the two
candidates (keep the ranking columns together, or pre-cut to FTS5's own rank,
#251's fourth step) and says to keep what the benchmarks accept. Design's
Ranking section requires that both phases score "the one way, so the results
are the same as a single query's, bit for bit". This plan keeps that: the
pre-cut is exact, never approximate, so ranked citations stay identical and
the benchmarks only have to confirm it.

## Shape

The score of a candidate is `raw × role_weight × boost`, with `raw =
-bm25(chunk_fts, 10, 5, 1) > 0`, `role_weight ≤ MAX_ROLE_WEIGHT` (1.0, the
largest `Role::weight`; manifest role globs pick a role, never a weight) and
`boost` 1.0 or `NAME_BOOST` for a chunk whose symbol a query word names.

- **Pre-cut.** One FTS5-only statement orders every match by `raw` and keeps
  the best `N` rowids: `SELECT rowid, -bm25(chunk_fts, ?2, ?3, ?4) AS raw
  FROM chunk_fts WHERE chunk_fts MATCH ?1 ORDER BY raw DESC LIMIT ?5`. It
  reads the FTS index and `chunk_fts_docsize` only, no `chunk`, `document` or
  `source` row. `N = PRECUT_FACTOR × limit` (start at 20, tuned in Task 5).
- **Boosted chunks join the cut.** Every chunk a boost could lift is added to
  the candidates whatever its `raw`: the chunks whose symbol's `name_key` is
  one of the boost keys, found through `chunk_symbol` and `symbol_name_key`.
  The boost keys are the boosted names for `RANK_BOOSTED`; for `RANK_LEGACY`
  they are every run of consecutive names joined with U+001F, which is
  exactly the set of stored keys its `instr` test can match (a key never
  holds `\x1f\x1f`, since names are non-empty). At most
  `MAX_NAME_DEFINITIONS` definitions per name, so the set stays small.
- **Score the candidates the one way.** The existing statement (`RANK`,
  `RANK_BOOSTED` or `RANK_LEGACY`) runs again, restricted to the candidate
  rowids (`AND chunk_fts.rowid IN (SELECT value FROM json_each(?11))`), so
  the score, the filters, the `is_current` test and the tie-break order are
  the same SQL text as the full statement. The full and restricted forms are
  built from one `macro_rules!` that expands to `concat!`, so they cannot
  drift.
- **Prove the cut, else fall back.** The restricted result is the true
  answer when either the pre-cut returned fewer than `N` rows (it holds every
  match), or it returned `limit` rows and the last one's score is strictly
  greater than `raw_N × MAX_ROLE_WEIGHT`, where `raw_N` is the `N`-th
  pre-cut `raw`. Every match left out is unboosted and has `raw ≤ raw_N`, so
  it scores at most `raw_N × MAX_ROLE_WEIGHT`; strictly below the `limit`-th
  score it can neither enter nor tie into the results. Otherwise (fewer than
  `limit` rows survived the filters, or the bound is not strict) the full
  statement runs as today. Products are computed by SQLite in both forms; the
  bound's product is computed in Rust with the same two `f64` operands, and a
  strict comparison only, so no rounding argument is needed beyond IEEE
  multiplication being deterministic.
- **One read transaction** still holds every statement of a search.
- **Not changed:** phase 2 (`FETCH`), `boosted_names`, the schema. No
  migration, so base and branch binaries build identical indexes.
- **The covering table** (ranking columns kept together) is not built unless
  Task 5 shows the fallback taking a large share of the exact-symbol queries
  on Linux: once the cut holds, a query reads `N` + a few `chunk` rows, and a
  narrower table only helps the fallback. Task 5 records the fallback rate
  and the decision either way in the experiment's README.

## Tasks

### Task 1: the shared SQL and the restricted statements

`crates/codecite-core/src/store/search.rs`.

1. Test first: `restricted_rank_matches_full_rank_on_its_candidates` — on
   the existing fixture, for each of the three statements, run the full form
   and the restricted form with every rowid the query matches; results equal.
   And `restricted_rank_looks_up_rowids` — `EXPLAIN QUERY PLAN` of each
   restricted form shows `json_each` driving and no full scan of `chunk`
   (assert as the existing plan tests do). If SQLite does not push the
   rowid constraint into FTS5, put `json_each(?11) j` first and join
   `chunk_fts.rowid = j.value` instead, and assert on that plan.
2. Replace the three `const` strings with a `rank_sql!` `macro_rules!`
   taking the score expression, the extra joins and an extra `WHERE` clause,
   expanding to `concat!(...)`. Define `RANK`, `RANK_BOOSTED`, `RANK_LEGACY`
   and `RANK_CUT`, `RANK_BOOSTED_CUT`, `RANK_LEGACY_CUT` from it.
   Learn: `concat!` joins string literals at compile time but cannot take a
   `const`, so a `macro_rules!` that passes literals through is how two
   statements share their text; `macro_rules!` fragments of kind `literal`.
3. Existing tests (`unboosted_rank_matches_the_original_…`,
   `ranking_reads_no_text`, the plan tests) stay green unchanged.

### Task 2: the pre-cut and the boosted candidates

1. Test first: `precut_returns_the_best_raw_scores` (rowids in `raw` order,
   at most `N`) and `boost_keys_cover_every_legacy_match` (for names `foo`,
   `bar`, `foobar`: keys include `foo`, `bar`, `foobar`, `foo\x1fbar`,
   `bar\x1ffoobar`, `foo\x1fbar\x1ffoobar`).
2. Add `PRECUT` (the FTS5-only statement), `BOOSTED_CHUNKS` (chunk IDs whose
   symbol's `name_key` is in `json_each(?1)`) and `fn boost_keys(names) ->
   Vec<String>`.
   Learn: `windows`-style nested ranges `names[i..=j].join("\u{1f}")` to list
   every run of consecutive items.

### Task 3: prove the cut or fall back

1. Test first, all comparing `search` with the full statement's results (the
   existing `ORIGINAL_RANK` helper path) through a test-only entry point
   `ranked_with(fts, names, query, precut: Option<u32>)`:
   - `precut_of_one_falls_back_or_proves` on the existing fixture for
     `precut` 1..=6, every query of the fixture, with and without filters and
     `--only`.
   - `a_boosted_chunk_outside_the_cut_still_wins`: a definition whose `raw`
     ranks below `N` but whose boost lifts it first.
   - `tied_raw_scores_at_the_cut_fall_back`: identical chunks so `raw_N`
     equals the `limit`-th score; the result equals the full ranking.
   - `old_versions_in_the_cut_fall_back`: non-current spec chunks take the
     top `N`; the result equals the full ranking.
   - `random_corpora_rank_as_the_full_query`: a deterministic generator
     (a small LCG, no new dependency) writes ~300 chunks over ~40 words with
     symbols, roles and two sources, then 200 queries × `precut` in 1..=40 ×
     limits 1, 5, 10 compare equal.
   Learn: `f64` has no `Ord`; compare with `>` for the strict bound and
   `partial_cmp` only where an order is needed.
2. Implement `ranked` as: pre-cut → candidates (pre-cut ∪ boosted) →
   restricted statement → proof → full statement on failure. `search` calls
   it with `Some(PRECUT_FACTOR * limit)`.
   Learn: `let … else` to bail out to the fallback when the proof's inputs
   are missing.
3. Gates: `cargo fmt --check`, `cargo clippy --workspace --all-targets
   --locked -- -D warnings`, `cargo test --workspace --locked`, `cargo deny
   check`.

### Task 4: end to end

1. `crates/codecite` CLI and MCP search tests pass unchanged (results are
   identical). Add one CLI test on a fixture past `N` matches checking the
   output equals a `--limit 50` run's first rows, so a cut that drops a
   result shows up through the binary.
2. Exercise the real binary: index this repository, run `codecite search`
   on a broad term, a symbol, a path filter and a miss; compare with the
   base binary's output byte for byte.

### Task 5: measure (`experiments/cold-cache-search/`)

Run dirs under `/var/tmp/r342/`; checkouts `~/repos/{linux,kubernetes,
keycloak}` at the pins in `../fts-tuning/corpora.toml`. Indexers and long
runs as `systemd-run --user --setenv=PATH="$PATH"` units, waited for in
until-loops.

1. Build release for base (`origin/feat/skip-minified-generated`, in a
   scratch worktree) and branch. `run_index.py` both (≈7 min each).
2. Fallback rate: a throwaway patch (not committed) that counts proofs and
   fallbacks to stderr; run every `queries.json` query on all four corpora;
   tune `PRECUT_FACTOR` (try 10, 20, 50) for the fewest page reads with the
   fallback rare. Record the table in the README.
3. `profile.py` on Linux and FHIR, base and branch →
   `results/profile-precut-{base,branch}.json`. Acceptance: fewer page reads
   per query.
4. `search_baseline.py --cold` on all four corpora, base then branch;
   `compare.py` → `results/precut-summary.md`. Acceptance: Linux cold
   exact-symbol p95 falls; ranked citations identical (compare.py fails
   otherwise).
5. `warm_ab.py` 30 rounds all queries → `results/warm-ab-precut.md`, and
   300 rounds of miss and rare-term → `results/warm-ab-precut-short.md`.
   Acceptance: no class rises more than 10% at p50.
6. History benchmark (`evals/history/run.sh` after building release) and the
   retrieval benchmark (`XDG_DATA_HOME=<dir> codecite index identity-bench …;
   codecite-bench`): commit `evals/history/results/`; every `all` row equal to
   the base scorecard's.
7. If the fallback rate on Linux exact-symbol is high enough that its p95
   stays near the base, add the covering table as a further task (new plan
   section in the PR), else record why it was not built.

### Task 6: docs

- `experiments/cold-cache-search/README.md`: a "Pre-cut" section with the
  page-read table, the cold and warm results and the fallback rate.
- `docs/design.md`: Ranking's two-phase bullet gains the pre-cut and its
  proof; the targets paragraph's "Pre-cutting … would trade the joins for a
  result change" sentence becomes the measured result; the Search speed
  milestone item names what was kept.
