# Refresh the published search speed (#478)

**Goal:** the published search speed numbers are measured on a `main` that has
#547 and #545, and every sentence that quotes one matches.

**Decisions**

- Same method as #505: the release binary built from `main`, codecite's indexes
  rebuilt with it, zoekt's left alone, `prepare`'s own results kept out of the
  repository.
- A timed run starts only at a 1-minute load under 2 with no `cargo` or `rustc`
  running. The load at the start and the end is recorded.
- The score pass and the work set should give the committed bytes. A difference
  is explained before anything is published.
- Generated blocks come from `search-speed docs`. The side-by-side table keeps
  its own date and numbers.

**Steps**

1. Build, prepare, then `run`, `run --full`, `score` and `score --set work`.
2. `search-speed docs`, then the sentences in the README, `docs/` and the
   website that quote a replaced number.
3. The session note in `hook.rs`: say that the stale reason names a source from
   the manifest. Tests first.
4. Name `--related` on the reference page that lists `requirements`' options.
5. Run the search-speed checks, the docs examples, the website build and the
   Rust gates with and without `codecite/embeddings`.
