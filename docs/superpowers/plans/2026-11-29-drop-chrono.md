# Drop chrono Implementation Plan

**Goal:** `cargo tree -i chrono` finds nothing and `deny.toml` no longer ignores RUSTSEC-2026-0543 (#267).

**Architecture:** No code change is expected. `chrono` came in only because `rmcp` 3.10's `server` feature turned on `schemars`' `chrono04` feature. `rmcp` 3.12.0 moved that behind its own optional `chrono` feature (`chrono = [dep:chrono, schemars?/chrono04]`), part of its `default` set. codecite's workspace dependency already sets `default-features = false`, so raising the `rmcp` floor to 3.12 and updating the lock file drops `chrono` from the graph. Checked in a scratch crate: `rmcp 3.12.0` with `server, macros, transport-io, client` and no default features has no `chrono`.

**Tech stack:** Cargo, `cargo-deny`.

> **Learn: Cargo feature unification.** Cargo builds each crate once per build with the union of every feature anyone asks for. One dependency enabling `schemars/chrono04` was enough to compile `chrono` into the whole binary, even though no codecite code names it. `cargo tree -i <crate> -e features` walks that graph backwards and shows which feature edge pulled a crate in, which is how #267 traced `chrono` to `rmcp`. `default-features = false` opts out of a crate's `default` set, so a feature moved into `default` upstream stays off for us.

## Files

- Modify: `Cargo.toml` (workspace `rmcp` version floor)
- Modify: `Cargo.lock` (`rmcp`, `rmcp-macros` and their dependencies; `chrono` removed)
- Modify: `deny.toml` (drop the RUSTSEC-2026-0543 ignore)

## Task 1: Upgrade rmcp and drop the ignore

- [ ] **Step 1: See the failing check.** Remove the RUSTSEC-2026-0543 entry from `deny.toml`'s `ignore` list (and the list itself if it ends up empty and the file reads fine without it). Run `cargo deny check advisories`. Expected: fails on `chrono` (RUSTSEC-2026-0543).
- [ ] **Step 2: Upgrade.** In `Cargo.toml` set `rmcp = { version = "3.12", default-features = false, features = ["server", "macros", "transport-io"] }`. Run `cargo update -p rmcp -p rmcp-macros`.
- [ ] **Step 3: Confirm chrono is gone.** `cargo tree -i chrono` reports "did not match any packages"; `cargo deny check` passes.
- [ ] **Step 4: Build and fix any API break.** `cargo clippy --workspace --all-targets --locked -- -D warnings`. If `rmcp` 3.11/3.12 changed an API codecite uses (`#[tool]`, `ToolRouter`, `Json`, `ServerHandler`, the client test helpers), fix the call sites in `crates/codecite-mcp` and note the change in the PR.
- [ ] **Step 5: Gates.** `cargo fmt --check && cargo clippy --workspace --all-targets --locked -- -D warnings && cargo test --workspace --locked && cargo deny check`.
- [ ] **Step 6: Exercise the server.** Build `codecite`, run `codecite mcp` with an `initialize` + `tools/list` request over stdio, and compare the tool list with the base binary's (byte-identical expected: the output schemas come from codecite types, none of which use `chrono`).
- [ ] **Step 7: Commit.** `chore(deps): upgrade rmcp to 3.12 and drop chrono (#267)`.

No history benchmark: this changes no indexing, search, ranking or CLI output.
