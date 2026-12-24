# How the queries in `queries.json` were written (#500)

The queries were written blind: by a model that saw the question texts and
never the labels.

## Procedure

1. The 30 question texts were written first, each from one commit after the
   pin, and the labels derived from those commits (`search-speed work-label`).
2. A fresh model session was started for the queries: Claude Fable 5.2, as a
   subagent of Claude Code with no earlier context. It was given:
   - each question's id, job and text, as they stand in `questions.json`;
   - the repository's name and its top-level directory listing;
   - what a good result is for each job, in a sentence;
   - each tool's command line and query syntax, and the flags `rg` and
     `git grep` may take (`ALLOWED` in `src/search_speed/work.py`);
   - that zoekt's index has no symbol information, so `sym:` is of no use.
3. It was given no label, no commit, no file path and no tool output. It was
   told to use no tool and to answer from the message alone. Its session
   shows no tool call.
4. It wrote all five queries for all 30 questions in one reply. No tool got a
   second try.
5. Its reply is `queries.json`'s `queries` object, byte for byte as JSON
   values. Only the `description` and `version` fields were added.
6. The file's sha256 went into `work.py` (`QUERIES_SHA256`) and the file was
   committed before any score was computed. `search-speed score --set work`
   refuses a file with another hash.

## What to know when reading the scores

- **The writer knows Keycloak.** Keycloak is public, and the model had read
  it in training. Many of its grep queries name a class it expected to exist
  (`class DeviceGrantType`). That is what a person who knows the codebase
  types. It is not what a newcomer types, and it would not carry over to a
  private repository. The scores of `rg -l`, `git grep -l` and zoekt here are
  those of a well-informed user.
- **It was told how each job is scored,** so it kept grep patterns narrow
  where order matters and wide for a refactor.
- **`codecite def` got a symbol on 5 questions,** all refactors. The other
  25 have `null` and no `codecite def` call.
- **The writer was told codecite prints 10 results** (50 for a refactor).
  The scorer now asks for 50 on every question and cuts every tool's list to
  its first 10 files, so codecite is scored on as many files as the others.
  The queries did not change.
- **A query that turns out badly stays.** A question can be retired. A query
  is never retuned after scoring.

## Changing the file

Only to add queries for new questions, written the same way in one new
session, with `version` raised and `QUERIES_SHA256` updated in the same
commit. See the README, "Add questions".
