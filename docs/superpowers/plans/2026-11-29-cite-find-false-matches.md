# Cite check false matches (#244) — plan

**Goal:** `codecite cite check` stops failing a document over two kinds of
text that aren't citations: a pip VCS pin (`pkg @
git+https://github.com/o/r@0123abc#egg=pkg`) and a Markdown link whose text is
a citation without a fragment (`[app@0123456:README.md](https://github.com/o/r/blob/main/README.md#install)`).
Both come from `CANONICAL` in `crates/codecite-core/src/citation/find.rs`.

**Settled by the issue:** a commit pin matches only with a `:path`; only
`sha256:` pins may leave it out. A match whose path holds `](` is cut at the
`]` or rejected. No design question is left open.

## Shape

- **Commit pins need a path.** Split the pin alternation so the path group
  hangs off each branch:
  `@(?:sha256:[0-9a-f]{12}(?::PATH)?|[0-9a-f]{7,64}:PATH)#FRAGMENT`.
  `PATH` is today's class, `[^\s#`'"<>|]+`. A pip pin then never matches,
  because its `@0123abc` is followed by `#`, not `:`.
- **A path never runs into a link.** The `regex` crate has no look-around, so
  the class can't say "any `]` not followed by `(`" cheaply. Instead,
  `find_citations` checks each match: when the text before its first `#` (the
  name, pin and path; none of the name, the pin or `#` can hold `#`) holds
  `](`, the match is rejected. Cutting at the `]` would leave no fragment,
  so cutting and rejecting give the same result; rejecting is the simpler
  code. The search then resumes just after the `](`, not after the whole
  match, so a citation inside the link target is still found
  (`[app@0123456:README.md](b@abcdef0:b.rs#L2)` finds `b@abcdef0:b.rs#L2`).
  A path like `app/(auth)/[id]/page.tsx` holds `]` and `(` but never `](`,
  so it still matches.

## Tasks

### Task 1: tests for both false matches (red)

In `find.rs`'s tests:

- Add to `text_that_only_looks_close_is_not_found`:
  `pkg @ git+https://github.com/o/r@0123abc#egg=pkg`,
  `github.com/o/r@0123abc#egg`, `app@0123456#install` and
  `[app@0123456:README.md](https://github.com/o/r/blob/main/README.md#install)`.
- New test `a_sha256_pin_may_leave_out_the_path`: `notes@sha256:1a2b3c4d5e6f#L3-L9`
  is still found (already covered in `finds_every_canonical_form`; assert it
  next to `app@0123456#L1` not being found, so the asymmetry is explicit).
- New test `a_citation_in_a_link_target_is_found`:
  `[app@0123456:README.md](b@abcdef0:b.rs#L2)` finds only `b@abcdef0:b.rs#L2`,
  with column 25; and `[app@0123456:a.rs#L1](https://x.org/a#top)` finds
  `app@0123456:a.rs#L1` (the fragment ends at `]`, so the link was never the
  problem there).
- Run `cargo test -p codecite-core --locked citation::find`; the new cases
  fail.

### Task 2: the fix (green)

- Rewrite `CANONICAL` as above and its doc comment (a commit pin needs
  `:path`; a path stops before `](`).
- Change the loop in `find_citations` from `find_iter` to a `find_at` loop:

  ```rust
  let mut at = 0;
  while let Some(m) = pattern().find_at(line, at) {
      let before_fragment = &m.as_str()[..m.as_str().find('#').unwrap_or(m.len())];
      if let Some(link) = before_fragment.find("](") {
          at = m.start() + link + 2;
          continue;
      }
      // push as today
      at = m.end();
  }
  ```

  > Learn: `Regex::find_at(haystack, start)` searches from a byte offset but
  > still sees the text before it, so `\b`-style context stays right, unlike
  > slicing `&line[at..]`. `while let Some(m) = ...` is the loop form of `if
  > let`: it runs until the pattern stops matching. `str::find` returns a
  > byte offset, which is what `find_at` takes; columns are still counted in
  > `char`s from `line[..m.start()]`.

  `m` never matches empty (the name needs a character), so `at = m.end()`
  always moves forward, and `link + 2` lands on a char boundary because `](`
  is ASCII.
- Update the `find_citations` doc comment with the two rules.
- Run the find tests and `cargo test -p codecite-core --locked`, then the
  `cite check` tests in the CLI crate (`cargo test -p codecite --locked
  cite_check`).

### Task 3: docs and the real CLI

- `docs/usage.md`, "Check every citation in CI": after the list of forms it
  finds, add that a commit pin is found only with its `:path`, so a pip VCS
  pin is not taken for a citation, and a path stops before a Markdown link's
  `](`. `docs/design.md`'s `cite check` row says "the canonical citations
  codecite prints", which every printed form still matches; leave it unless a
  sentence there turns out to say otherwise.
- Exercise the real binary: in a scratch git repo (git init + commit, as a
  local source must be a work tree), index it, write a README holding the pip
  pin, the link, and one good citation, and run `codecite cite check` on it
  with the base and branch builds. Base reports the two false failures;
  branch reports only the good citation, counted and passing.
- Gates: `cargo fmt --check`, `cargo clippy --workspace --all-targets
  --locked -- -D warnings`, `cargo test --workspace --locked`, `cargo deny
  check`.

The change touches neither indexing, search, ranking nor the CLI's output
format, only which written text `cite check` takes for a citation, so the
history benchmark does not judge it.
