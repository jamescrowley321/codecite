# freshness: an unjudged index, the git fallback test and allow_stale (#504)

Three items the last review of #501 left.

## An index the run could not read

`Quick::judges_index` is false when the index run read neither a checksum
nor a digest from git's index file. `Quick::check` asks it only when the
file still can't be read. Once `git add` has replaced a symlinked
`.git/index` with a regular file, it compares the new digest with the empty
one and reports `staged changes differ`.

- `Quick::check` returns after HEAD when the record doesn't judge the index.
  The docs already say so.
- Tests: the case through the binary, and the unit test that asserted the
  opposite.

## The `git rev-parse` fallback test

The test's `.git` file was one git refuses too, so it returned early. It
now names the git directory through a symlink whose name isn't UTF-8:
`gitdir` can't read that file, and git resolves it. It has no early return.

## `allow_stale`

It stays one switch, and what it does follows from what it had to pass:

- **The age rule would refuse:** it passes the refusal. The check of local
  checkouts still runs, and `stale_reason` gives the age, then the change.
- **Nothing to refuse:** it turns the check off for the call, as before.

The refusal says nothing of a checkout that moved, so an agent that answers
it with `allow_stale` must still be told. There is no new option, and
`freshness_check = false` still turns the check off at any age. Splitting
the switch would need a second option on every query and tool.

- `Store::query_staleness` joins the two reasons, cut to the usual length.
- The tool descriptions say to set `allow_stale` only after a
  `stale_index` error. `docs/design.md` and the reference pages follow.
