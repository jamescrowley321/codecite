# fix: search-speed's failure paths say what went wrong (#499, #503)

Small fixes left from the reviews of #497, #502 and #505, plus the part of
#495 that outlived #497's rewrite.

## Decisions

- **`compare`** names a line with no pairs apart from one with too few,
  pointing at `calls.jsonl`, and exits 1 on it. It exits 1 too when the budget
  left a step unmeasured.
- **`mcp.Session.request`** raises `McpError` on a reply that is not an
  object, so the step records a failed call and restarts the server.
- **`restart`** stops the run when the warm-up search returns an error.
- **`webserver.Session`** gives all its start attempts one deadline.
- **`work.py`**: `SUPPORT` matches test directories at the root; one `read`
  checks the question file's fields for `write_labels` and `score`;
  `corpus_limit` raises `BenchError` on a timeout or a non-object.
- **`short_lists`** gives the count printed, which each new row records as
  `printed`. The committed rows lack it and keep their wording: no committed
  result changes.
- **The landing page** shows milliseconds under one second.

## Left out

- **Restoring `docs/comparison.md` when the second rename fails.** Click
  already refuses a directory as `--page` or `--site`, and both drafts are
  written beside their destinations first. What is left is a rename failing
  in a directory just written to. Both files are in git, and `docs --check`
  in CI catches a mismatch.
- **One deadline over the pieces of a hot call's reply (#495).** Neither
  server sends pieces: codecite's sends no notifications, and zoekt writes
  its JSON in one write. The run's limit is checked after every call.
