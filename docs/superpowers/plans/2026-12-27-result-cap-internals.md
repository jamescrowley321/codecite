# fix: read the result cap once, and keep it off internal lookups (#486)

#485 made the most results per call a manifest field, `max_results`. #529
then lowered a limit over the cap to it instead of refusing it.

## What the code does today

- `dense_ranked` reserves its heap from `query.limit`. The internal searches
  skip the cap, so a huge limit on a hybrid or dense corpus asks for hundreds
  of gigabytes and the process aborts.
- Nothing is refused since #529, but the cap is still read up to three times:
  `limit_or_default`, `lowered_limit`, and the CLI again for its header. With
  the cap lowered between the first two, a call that set no limit is cut
  shorter and told its limit was lowered.
- The assist hook looks a symbol up with `Store::definition`, which stops at
  the cap. When grep already named those, the hook shows nothing.

## Decisions

- **The heap reserves at most the ceiling (500) and grows from there.** The
  limit itself stands, so an internal search returns what it did.
- **One resolved limit.** `Store::result_limit` takes the limit asked for, or
  none, reads the cap once and returns a `ResultLimit`: the limit to run
  with, the limit it was lowered to and the cap. `search_results_at` and
  `grep_at` run at it. The CLI's header names the same cap. It replaces
  `limit_or_default` and `lowered_limit`. `search`, `search_results` and
  `grep` still take a plain `limit` and resolve it themselves.
- **`Store::definition_internal`,** as `search_internal` is to `search`. The
  hook stops at the five definitions it shows, so a name with many costs no
  more matching against grep's output than it needs.

## Tests

- `store/search.rs`: an internal search at `u32::MAX` on a hybrid and a dense
  corpus returns what a limit of 50 does; a cap lowered between resolving and
  searching changes neither the list nor the note.
- `store/grep.rs`: the same lowered cap for grep.
- `assist.rs`: sixty definitions, caps of 1, 4 and 50, grep having named the
  first 0, 4, 58 and 60.
