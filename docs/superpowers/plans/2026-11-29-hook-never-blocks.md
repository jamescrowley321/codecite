# `codecite hook claude` never blocks or rewrites a tool call (#341) — plan

**Goal:** pin, in tests, that every `codecite hook claude` event only adds
context: for every event and failure case the hook exits 0 and its output
carries no `permissionDecision` of `deny` or `ask`, no `decision: "block"`,
no `continue: false` and no `updatedInput`. `docs/design.md` states the rule
as a decision.

**Settled by `docs/design.md`:** Anti-goals ("Blocking, denying or rewriting
an agent's Grep, Glob or `rg`. A hook may only add context beside the tool's
own result") and the Decisions row "Hooks". The Claude Code plugin bullet
already says the hooks never print a `permissionDecision`. No design
question is open: this issue is tests plus a sharper decision row.

## Shape

- **One checker, every reply.** A test helper `assert_only_adds_context(out,
  event)` in `crates/codecite/tests/hook.rs`: exit status 0 (Claude Code
  reads exit 2 as a block), stderr empty, stdout empty or one JSON object
  whose only top-level key is `hookSpecificOutput`, whose keys are exactly
  `hookEventName` (equal to the event) and `additionalContext` (a string).
  An allowlist of keys rather than a denylist: any future key such as
  `permissionDecision`, `updatedInput`, `decision`, `continue` or
  `suppressOutput` fails the test until someone decides it on purpose. The
  existing `tool_reply` helper calls it, so every existing tool-hook test
  checks the rule too.
- **The matrix.** One table-driven test over the three events
  (`session-start`, `post-tool-use`, `pre-tool-use`) and these cases, each
  run against the binary with a temporary `XDG_DATA_HOME`:
  - a call that gets context (Grep, Glob and Bash for `post-tool-use`;
    Write, Edit and MultiEdit for `pre-tool-use`; a checkout for
    `session-start`), so the allowlist is exercised on real replies;
  - every tool the plugin matches plus one it doesn't (`Read`), for each
    event;
  - malformed input: empty, `{`, `[]`, `null`, a JSON string, wrong field
    types (`tool_input` a string, `pattern` a number, `file_path` an
    array), non-UTF-8 bytes, and input over the 1 MiB read cap;
  - a missing corpus: no data directory, an empty one, `CODECITE_CORPUS`
    naming a corpus that doesn't exist, and a corpus file that isn't
    SQLite;
  - a stale corpus (a commit after indexing) and an ambiguous directory
    (two corpora over one checkout);
  - an unwritable state directory for `pre-tool-use` (`XDG_RUNTIME_DIR` a
    file).
- **A timeout.** The plugin's `hooks.json` gives each hook a `timeout`,
  and Claude Code kills a hook that runs past it. A killed process has no
  exit code, so a kill test can't show the hook avoids exit 2. Instead the
  hook keeps its own deadline two seconds under the plugin's timeout (3 s
  for `session-start`, 8 s for the tool hooks): a watchdog thread waits
  out any reply being written, then exits 0. The test: a hook whose stdin
  is held open (Claude Code never closing the pipe) exits on its own before
  the plugin's timeout, with code 0, empty stdout and empty stderr.
  `plugin.rs` asserts every hook in `hooks.json` has a `timeout` of at most
  10 seconds.
- **A unit test in `hook.rs`** that `reply()` builds only the two keys, so
  the rule fails fast at the function every reply goes through.

## Tasks

### Task 1: the checker

- In `crates/codecite/tests/hook.rs`, add `assert_only_adds_context(out:
  &Output, event: &str) -> Option<String>` as above; make `tool_reply` and
  the session-start tests (`hook_prints_the_note_for_the_checkout`,
  `hook_survives_bad_stdin`, `tool_hooks_survive_bad_stdin`) go through it.
- In `crates/codecite/src/hook.rs` tests, add `reply_carries_only_context`:
  parse `reply("PreToolUse", "x")`, assert its object keys are exactly
  `["hookSpecificOutput"]` and the inner keys exactly `["additionalContext",
  "hookEventName"]`.
- Learn: `serde_json::Value::as_object()` returns `Option<&Map>`;
  collecting `map.keys()` into a `BTreeSet<&str>` compares key sets
  without caring about order.
- Run `cargo test -p codecite --test hook --locked`. Commit `test(hook):
  check every reply only adds context (#341)`.

### Task 2: the matrix

- Add `every_event_and_failure_only_adds_context` in `tests/hook.rs`:
  a `cases` table of `(label, stdin bytes, envs)` built per environment
  (indexed `demo` and `rules`, missing data dir, empty data dir, missing
  `CODECITE_CORPUS`, a corrupt `.db`, stale, ambiguous, unwritable state
  dir), each run for all three events and checked with the Task 1 helper.
  Assert at least one case per tool event really replied, so the matrix
  is not vacuously silent.
- `run_with` takes `&str` stdin; add `run_bytes(args, &[u8], envs)` for
  non-UTF-8 and oversized input, and have `run_with` call it.
- Learn: `Vec<(&str, Vec<u8>)>` lets one table hold text and raw-byte
  inputs; `b"..."` is a byte-string literal, `.to_vec()` owns it.
- Run the hook tests. Commit `test(hook): every event and failure case
  only adds context (#341)`.

### Task 3: the timeout

- In `src/hook.rs`, add `Event::deadline` and a watchdog thread in `run`
  that sleeps the deadline, takes the `WRITING` lock the reply is written
  under, and exits 0.
- Add `a_stuck_hook_gives_up_before_its_timeout` in `tests/hook.rs`:
  spawn each event with `Stdio::piped()` stdin, write a partial JSON
  object and keep the pipe open, poll `try_wait` until the event's timeout
  from `hooks.json`, then `wait_with_output()`: code 0, stdout and stderr
  empty.
- In `tests/plugin.rs`, add `every_hook_has_a_short_timeout`: every
  command hook in `hooks.json` has a numeric `timeout` between 1 and 10.
- Learn: dropping a `ChildStdin` closes the pipe, so keep it bound to a
  variable (`let stdin = child.stdin.take()`) for as long as the pipe must
  stay open; `ExitStatus::code()` is `None` when a signal killed the
  process, which is why the test waits for the hook to exit by itself.
- Run the tests. Commit `test(hook): a killed hook prints nothing and every
  hook has a timeout (#341)`.

### Task 4: the decision

- `docs/design.md` Decisions, row "Hooks": state the rule for every event:
  a codecite hook only adds context (`additionalContext`); for every event,
  including a missing corpus and malformed input, it exits 0 and
  never prints a `permissionDecision`, a `decision`, `continue: false` or
  an `updatedInput`, so it never denies, asks about, blocks or rewrites a
  tool call; pinned by `crates/codecite/tests/hook.rs`. Keep the Anti-goals
  line; make the plugin bullet's "never print a `permissionDecision`"
  match.
- `docs/usage.md`: if the hooks section restates the rule, align it.
- Run the full gates (`cargo fmt --check`, clippy, `cargo test --workspace
  --locked`, `cargo deny check`). Commit `docs(design): state that hooks
  only add context as a decision (#341)`.

No history benchmark: the change touches no indexing, search, ranking or
CLI output.
