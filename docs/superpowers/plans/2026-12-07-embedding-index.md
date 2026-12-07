# Embedding index (experiment) Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** An opt-in embedding index in the codecite binary, fused with BM25 in one ranking, and a describe benchmark that decides whether it ships.

**Architecture:** A new crate `codecite-embed` (behind cargo feature `embeddings`) pins, fetches and runs bge-small-en-v1.5 with candle, producing int8 vectors. `codecite-core`'s store keeps them in an `embedding` table keyed by the sha256 of the embedded text and fuses a brute-force dense top 200 with BM25's top 50 by RRF. `codecite-index` embeds during `codecite index` when the corpus opts in; the CLI embeds the query and hands the vector to the store. The describe benchmark (200 behaviour queries over the history benchmark's five repositories) scores BM25, dense and hybrid.

**Tech Stack:** Rust 2024 (rust-version 1.99.1), candle (`candle-core`, `candle-nn`, `candle-transformers`), `tokenizers`, rusqlite/FTS5, Python 3 with uv for the query checker, `codecite-bench`.

**Spec:** `docs/superpowers/specs/2026-12-06-embedding-index-and-agent-channels-design.md` (track A). James approved it as an experiment: off by default, measured before anything is concluded.

## Global Constraints

- Off by default. With the switch off, indexing and search results are byte-identical to `main`, and a build without the `embeddings` feature carries no model code.
- No hosted API, no Python at runtime, no model resolved by name or branch. Model: Hugging Face repo `BAAI/bge-small-en-v1.5`, a 40-hex commit, and each file (`model.safetensors` or the ONNX file, `tokenizer.json`, `config.json`) with its sha256, as constants in code (#109).
- Fetch by plain HTTPS through `codecite-index`'s fetch path (size cap, timeout, hashed while streaming); cache under `<cache dir>/codecite/models/<sha256>/` (directory 0700); re-hash before every load; a mismatch stops the run naming both hashes; no network after the first fetch.
- Chunks are truncated to 512 tokens; batches sized by a token budget.
- Storage: `embedding(chunk_sha256 BLOB, model TEXT, vector BLOB, PRIMARY KEY (chunk_sha256, model))`, int8 vectors, in the corpus file.
- Ranking: BM25's final order (role weights and boosts applied) top 50, dense top 200, RRF k = 60, dense weight 0.5, then the existing first-per-file and limit. One ranking for every repository; no per-repository or per-language weight.
- If candle embeds more than twice as slowly as the spike's ONNX figure on the same chunks (#411, `experiments/hybrid-embeddings/results/embed-bge-small-en-v1.5.json`), stop and record a ruling: switch to `ort` with `load-dynamic`, its library pinned and fetched like the model. Never `ort`'s default download, never the `fastembed` crate.
- `codecite assist` uses the dense path only if model load plus query embedding is under 500 ms at p90; otherwise assist stays BM25.
- Ships (still opt-in) only when pooled hybrid Recall@10 beats BM25 on the describe benchmark, no repository drops by more than 2 queries (0.05), and the history and retrieval benchmarks show no loss.
- Name no client or outside project. Conventional commits ending `Co-Authored-By: Claude Opus 5.5 <noreply@anthropic.com>`. Before every push: `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `cargo test --workspace --locked`, and `cargo clippy`/`cargo test` with `--features embeddings` where the feature exists.

## Review Focus

1. A corpus indexed with embeddings, then searched by a binary built without the feature (or with the switch later turned off): search must fall back to BM25, not error. Test in Task 6.
2. A corpus where only some chunks have vectors (an interrupted index, or a chunk added by a later run without the switch): fusion ranks the unembedded chunks by BM25 alone and never drops them. Test in Task 6.
3. A query whose dense top 200 includes chunks of old document versions or of paths excluded by `--path`/`--language`/`only`: the dense side must obey the same filters as BM25. Test in Task 6.
4. A chunk longer than 512 tokens or empty after cleaning: embedded truncated, or skipped with a count, never a panic. Test in Task 3.
5. Model cache directory missing, unwritable, or holding a truncated file: re-fetched or a clear error naming the path, never a load of bad bytes. Test in Task 2.

---

### Task 1: Describe benchmark: format and name check

**Files:**
- Create: `evals/describe/README.md`, `evals/describe/<repo>/queries.toml` (empty set) for `blind-peer-review`, `codecite`, `identity-model`, `identity-stack`, `terraform-provider-descope`
- Create: `evals/src/codecite_evals/describe.py`
- Test: `evals/tests/test_describe.py`

**Interfaces:**
- Produces: queries in the history format (`[[query]]` with `id`, `class = "describe"`, `text`, `answers`), corpus = the history repo's corpus name, same pinned commit as `evals/history/<repo>/manifest.toml` (reuse that manifest; don't copy it). `describe.leaks(text: str, files: dict[str, str]) -> list[str]` returns the identifier words in `text` that occur in the labelled files' identifiers or paths. `python -m codecite_evals.describe check <clone-root>` exits non-zero listing every leaking query.

- [ ] **Step 1: Write failing tests**

```python
def test_a_query_naming_a_function_in_its_file_leaks():
    files = {"src/pkce.py": "def verify_code_challenge(verifier, challenge): ..."}
    assert describe.leaks("where is verify_code_challenge checked?", files) == ["verify_code_challenge"]

def test_split_identifier_words_leak():
    files = {"src/pkce.py": "def verify_code_challenge(): ..."}
    assert "challenge" in describe.leaks("which code checks the challenge?", files)

def test_plain_english_and_short_words_do_not_leak():
    files = {"src/a.py": "def get_the_value(): pass"}
    assert describe.leaks("where do we get the value from the user?", files) == []  # allowlist + words < 4 letters

def test_path_components_leak():
    assert describe.leaks("what does the middleware do?", {"src/middleware/auth.py": ""}) == ["middleware"]
```

Identifiers are split on case changes, `_`, `-`, `.` and `/`; compared lower-case; words under 4 letters ignored; a short allowlist of common English words (`where`, `which`, `value`, `when`, `with`, `from`, `that`, `this`, `user`, `file`, `code`, `data`, `list`, `name`, `type`, `test`, `error`) never leaks. Note that "challenge" leaking is the point: a describe query must paraphrase.

- [ ] **Step 2:** `cd evals && uv run --locked pytest tests/test_describe.py -v` → FAIL (module missing).
- [ ] **Step 3:** Implement `leaks` and the `check` command (reads each repo's queries, reads labelled files from `<clone-root>/<repo>` at the pinned commit via `git show <commit>:<path>`).
- [ ] **Step 4:** Tests pass; `uv run --locked pytest` whole suite green.
- [ ] **Step 5:** Commit `feat(evals): add the describe benchmark's format and name check`.

### Task 2: Describe benchmark: the 200 queries

**Files:**
- Modify: `evals/describe/<repo>/queries.toml` (40 each)
- Create: `evals/describe/spot-check.md` (20 queries drawn with `random.Random(20261207)`)

**Interfaces:**
- Consumes: Task 1's format and `check`.

- [ ] **Step 1:** For each repository, at its pinned commit (clone into `~/.cache/codecite/history` as `evals/history/run.sh` does), read the code and write 40 queries: each describes one behaviour the way a developer new to the repository asks, labels the 1–3 files that implement it, and spreads across the repository (no more than 4 queries per file).
- [ ] **Step 2:** `uv run --locked python -m codecite_evals.describe check ~/.cache/codecite/history` → exits 0. Rewrite leaking queries; don't drop them.
- [ ] **Step 3:** Write `spot-check.md`: the 20 drawn queries with their labels, for James to review. This is a gate: the benchmark's numbers are reported as provisional until James has reviewed it.
- [ ] **Step 4:** Commit `test(evals): write the describe benchmark's 200 queries`.

### Task 3: `codecite-embed`: pinned model, fetch and embedder

**Files:**
- Create: `crates/codecite-embed/Cargo.toml`, `src/lib.rs`, `src/model.rs`, `src/embed.rs`
- Modify: workspace `Cargo.toml` (deps), `deny.toml` if a new licence appears
- Test: unit tests in `model.rs` and `embed.rs`; `crates/codecite-embed/tests/memory.rs`

**Interfaces:**
- Consumes: `codecite_index::fetch`'s download (size cap, timeout, streaming hash) — expose the minimal function needed from `fetch.rs`, or move it to `codecite-core` if `codecite-index` would otherwise depend on `codecite-embed` in a cycle.
- Produces:
  - `pub const MODEL: ModelSpec` (repo, commit, files with sha256, `dim = 384`, `max_tokens = 512`), `pub const MODEL_ID: &str = "bge-small-en-v1.5@<commit7>"`.
  - `pub fn load(cache_dir: &Path, fetch: &dyn Fn(&str) -> Result<Vec<u8>>) -> Result<Embedder>`
  - `impl Embedder { pub fn embed(&self, texts: &[&str]) -> Result<Vec<Vec<i8>>>; pub fn embed_query(&self, text: &str) -> Result<Vec<i8>> }` — bge: CLS pooling, L2-normalised, queries prefixed `"Represent this sentence for searching relevant passages: "`, quantised by `round(x * 127)`.
  - `pub fn dot(a: &[i8], b: &[i8]) -> i32`.

- [ ] **Step 1: Failing tests** (`model.rs`): `a_tampered_file_stops_with_both_hashes` (serve the model with one byte changed via the test server; error message contains expected and actual sha256; cache holds no file); `a_second_load_makes_no_request` (count requests); `a_truncated_cached_file_is_fetched_again`; `an_unwritable_cache_names_the_path`.
- [ ] **Step 2: Failing tests** (`embed.rs`, `#[ignore]` unless `CODECITE_EMBED_MODEL_DIR` points at a cached model, run in CI's bench job): `embedding_is_deterministic`; `a_matching_passage_scores_above_an_unrelated_one` (`"parse a JSON config file"` vs a JSON-loading function and a TCP socket function); `an_over_long_chunk_is_truncated_not_rejected`; `an_empty_text_embeds_without_panic`.
- [ ] **Step 3:** Run → FAIL.
- [ ] **Step 4:** Implement with candle's BERT and `tokenizers`; token-budget batching (total tokens per batch ≤ 8,192).
- [ ] **Step 5:** `tests/memory.rs`: embed 64 chunks of 512 tokens; assert peak RSS (from `/proc/self/status` `VmHWM`) under a bound you measure and set at 1.5× the measured figure. Record the figure in the crate README.
- [ ] **Step 6: Speed check.** Embed the spike's 300-chunk cost-probe sample (or 300 chunks of codecite's own corpus) and compare s per 1k chunks with the spike's ONNX figure at a similar load. More than 2× slower → stop, record the ruling (Global Constraints), switch to `ort` `load-dynamic`.
- [ ] **Step 7:** Tests pass (`cargo test -p codecite-embed --locked`, plus ignored tests with the model dir); clippy clean. Commit `feat(embed): pin and run bge-small locally with candle`.

### Task 4: Store: the embedding table

**Files:**
- Modify: `crates/codecite-core/src/store.rs` (append a migration to `MIGRATIONS`), `crates/codecite-core/src/store/write.rs`
- Create: `crates/codecite-core/src/store/embedding.rs`
- Test: unit tests in `embedding.rs`

**Interfaces:**
- Produces on `Store`:
  - `pub fn embedding_hashes(&self, model: &str) -> Result<HashSet<[u8; 32]>>`
  - `pub fn put_embeddings(&self, model: &str, rows: &[([u8; 32], Vec<i8>)]) -> Result<()>`
  - `pub fn chunks_to_embed(&self) -> Result<Vec<(i64, [u8; 32], String)>>` — current-version chunks: id, sha256 of the text to embed (path + symbol or heading + chunk text, cut to 2,000 chars, as the spike did), that text.
  - `pub fn has_embeddings(&self, model: &str) -> Result<bool>`
- Embeddings whose hash no current chunk has are deleted at the end of an index run (`prune_embeddings`).

- [ ] **Step 1: Failing tests:** `the_migration_adds_the_embedding_table_to_an_old_corpus`; `put_then_hashes_round_trips`; `a_rewritten_document_with_unchanged_chunks_needs_no_new_embedding` (index, embed, rewrite the file adding one function, `chunks_to_embed` minus `embedding_hashes` = only the new chunk); `prune_removes_vectors_no_chunk_uses`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Implement. **Step 4:** Pass; whole workspace green.
- [ ] **Step 5:** Commit `feat(store): keep embeddings keyed by the embedded text's hash`.

### Task 5: Index: the opt-in switch

**Files:**
- Modify: `crates/codecite-index/src/manifest.rs` (corpus-level field), `crates/codecite-index/src/index.rs`, `crates/codecite/src/main.rs` (`index` flag), `crates/codecite/Cargo.toml` (`embeddings` feature forwarding to `codecite-embed`), `docs/reference.md`
- Test: `crates/codecite-index` tests, `crates/codecite` CLI tests

**Interfaces:**
- Consumes: Task 3's `load`/`embed`, Task 4's store functions.
- Produces: manifest field `embeddings = true` on the corpus (top level, beside `max_age_days`); `codecite index --embeddings` for a work tree without a manifest; the index report gains `embedded N, reused M, embedding Xs` when on. Built without the feature, the field or flag is an error naming the feature.

- [ ] **Step 1: Failing tests:** `the_field_defaults_off_and_indexing_matches_main` (no `embedding` rows; search output identical to a corpus indexed before this change); `a_second_index_embeds_nothing` (report says `embedded 0`); `without_the_feature_the_field_is_an_error_naming_it`; `the_report_counts_embedded_and_reused`. Use a stub embedder (a `trait Embed` the index takes) so these run without the model.
- [ ] **Step 2:** FAIL. **Step 3:** Implement; embed after the FTS index is written, in token-budget batches, then prune. **Step 4:** Pass. `docs/reference.md` documents the field and flag in its existing style.
- [ ] **Step 5:** Commit `feat(index): embed chunks when a corpus opts in`.

### Task 6: Search: RRF fusion

**Files:**
- Modify: `crates/codecite-core/src/store/search.rs`, `crates/codecite/src/main.rs` (search embeds the query when the corpus has embeddings and the feature is on), `crates/codecite-mcp/src/server.rs` (same for the MCP `search` tool)
- Test: `search.rs` unit tests, CLI tests

**Interfaces:**
- Consumes: Task 4's `has_embeddings`; Task 3's `embed_query`, `dot`.
- Produces: `SearchQuery` gains `pub dense: Option<&'a [i8]>`; `pub fn rrf(bm25: &[i64], dense: &[i64], k: f64, w: f64) -> Vec<i64>` (ranks only; score `1/(k+r_bm25) + w/(k+r_dense)`, a missing side contributes 0, ties by citation as today).

- [ ] **Step 1: Failing tests:** `rrf_orders_by_fused_rank` (hand-built lists, k 60, w 0.5); `without_a_query_vector_search_is_bm25_exactly`; `chunks_without_vectors_still_rank_by_bm25` (Review Focus 2); `dense_hits_obey_path_language_only_and_current_version` (Review Focus 3); `a_corpus_with_embeddings_searched_without_the_feature_falls_back` (Review Focus 1).
- [ ] **Step 2:** FAIL. **Step 3:** Implement: BM25 phase 1 with limit 50, dense brute-force scan over current-version chunks passing the same filters, top 200, `rrf`, then the existing fetch and first-per-file and limit. **Step 4:** Pass.
- [ ] **Step 5:** Commit `feat(search): fuse an opt-in dense ranking with BM25 by RRF`.

### Task 7: Assist latency gate

**Files:**
- Modify: `crates/codecite/src/main.rs` (`assist`), `crates/codecite/src/hook.rs` if assist's search lives there
- Create: `experiments/embedding-assist-latency/README.md` and its script

**Interfaces:**
- Consumes: Task 6.

- [ ] **Step 1:** Measure `codecite assist` wall time (fresh process: model load + query embedding + search) over the describe queries on identity-model with embeddings on: p50 and p90.
- [ ] **Step 2:** If p90 < 500 ms, assist passes the query vector like search; else assist never loads the model. Write the failing test for whichever branch applies (`assist_uses_dense_when_the_corpus_has_embeddings` or `assist_never_loads_the_model`), implement, pass.
- [ ] **Step 3:** README records the numbers and the decision. Commit `feat(assist): gate the dense path on its latency`.

### Task 8: Benchmarks, CI and docs

**Files:**
- Modify: `crates/codecite-bench/src/main.rs` (score a describe query file; hybrid and dense arms), `evals/history/run.sh` or a new `evals/describe/run.sh`, `.github/workflows/ci.yml` (`bench` job), `docs/design.md` (Search section, Vectors row), `evals/README.md`

**Interfaces:**
- Consumes: Tasks 1–7.

- [ ] **Step 1:** `codecite-bench` scores the describe queries for BM25 (always), and dense and hybrid when built with the feature: Recall@10 and MRR per repository and pooled, plus index time and corpus size with and without embeddings. Results to `evals/describe/results/` (scorecard.md + per-query JSON). Test: a two-query fixture scored by each arm.
- [ ] **Step 2:** Run the describe, history and retrieval benchmarks locally on an idle machine, with and without embeddings; check the ship rule; record the numbers in `evals/describe/README.md` (results first), marked provisional until James's spot check.
- [ ] **Step 3:** Index the Linux kernel at `7d0a66e4bb9081d75c82ec4957c50034cb0ea449` (`~/repos/linux`) with embeddings, in the background, on an idle machine: report index time, embedding time, chunks and size. Report only.
- [ ] **Step 4:** CI: the `bench` job builds with `--features embeddings`, caches `~/.cache/codecite/models` and the describe corpora's embedding tables (Actions cache keyed by the model sha256 and the pinned commits), and runs the describe benchmark. A cold cache may be slow; it must not fail the job.
- [ ] **Step 5:** `docs/design.md`: Search section and the Vectors row state the opt-in index and its numbers; link the spec. `evals/README.md` lists `describe/`.
- [ ] **Step 6:** Full pre-push checks; commit `feat(bench): score the describe benchmark with BM25, dense and hybrid`; push; open the PR against main (`Refs #95, #109, #257`), with the benchmark table versus main's latest `bench` summary, provenance section and ticked box, ending `🤖 Generated with [Claude Code](https://claude.com/claude-code)`. Add the `eval` label only after James has seen the numbers. Stop; James merges.
