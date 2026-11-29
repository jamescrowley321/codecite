# grep with ripgrep's crates (#351)

A spike: does `codecite grep` close the gap to `rg` if it scans with ripgrep's
library crates (`grep-searcher`, `grep-regex`) instead of `Regex::is_match` on
each line, and reads from the working tree instead of SQLite?

`spike/` is a standalone crate (excluded from the workspace, its own
lockfile). Each mode answers `codecite grep <corpus> -F <pattern> --limit N`:
the first N matching lines of the current documents, in index order. See the
doc comment in `spike/src/main.rs` for the modes.

```sh
cargo build --release --manifest-path experiments/grep-crates/spike/Cargo.toml
experiments/grep-crates/spike/target/release/grep-crates-spike tree-par \
  --db <corpus.db> --tree <work tree> --pattern <text> [--limit 5] [--threads N]
```

## First reading

Full-scan miss (`zqxvorbitalfernglyph`), warm, one run each, on the
cli-vs-rg corpora (PR #347). The `rg` row is that PR's p50.

| mode | Keycloak | Linux |
| --- | ---: | ---: |
| `sqlite-lines` (today's algorithm) | 131 ms | 1,744 ms |
| `sqlite-searcher` | 56 | 418 |
| `sqlite-searcher-par` | 39 | 196 |
| `sqlite-rowid` | 42 | 296 |
| `tree` | 55 | 384 |
| `tree-par` | 17 | 97 |
| `rg -n -w -F` | 23 | 110 |

Not yet measured: cold, other question classes, and match-for-match equality
with `codecite grep`. #351 does those with a uv and Click harness.
