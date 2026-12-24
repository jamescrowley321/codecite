# search-speed: 30 questions shaped like real work, on Keycloak (#500)

#498 proposed benchmark questions for the four jobs codecite is used for, and
its owner's decisions fixed the first version: one pin, queries written once
by a model from the question text, labels from commits only, a second question
file in `experiments/search-speed` scored by `search-speed score`. This plan
builds that first version.

## Decisions

- **Where.** `experiments/search-speed/work/`: `questions.json` (question,
  job, source commit, label), `queries.json` (one query per tool and
  question) and `QUERIES.md` (how the queries were written).
- **The pin** is Keycloak's in `questions.json`. The prepared tree is shallow,
  so labels are mined from a separate clone of the public repository.
- **Four jobs, 30 questions:** about 10 feature, 8 conformance gap, 6 refactor
  and 6 questions about the code, each from one commit after the pin.
- **One label rule,** in code (`work.label`), applied to the commit's file
  list:
  - Only files that exist at the pin count. A file the commit adds is not in
    the index.
  - Tests, docs and CI files are `neutral` for a feature, a conformance gap
    and a question. The rest are the `answers`.
  - For a refactor every file the commit touched is an answer, tests
    included. Docs are `neutral`: the release notes are in every removal.
  - A label edited by hand carries `hand: true`.
- **File level.** `rg -l`, `git grep -l` and zoekt print files, so every
  metric is at file level. #498's line-level labels are left for later.
- **One call per tool and question,** not #498's three. `codecite def` runs
  only where the writer gave a symbol.
- **Blind queries.** A fresh model session gets the question texts, the jobs,
  the repository's top-level listing and each tool's syntax. It gets no
  label, commit or path, and uses no tool. Its output is committed as it
  came. `queries.json` is frozen by a sha256 in `work.py`.
- **Metrics,** #498's, per job:
  - feature: share of the answer files in the first 10 files returned, over
    `min(answers, 10)`;
  - conformance and question: reciprocal rank of the first answer file;
  - refactor: recall over every answer file, no cutoff, with precision and
    the share of questions found whole beside it.
- **Unranked tools.** `rg -l` and `git grep -l` print in path order. Their
  rank-aware scores are the expected value over every ordering of the set
  they returned, in closed form.
- **The same list for every tool.** A feature, a gap and a question are
  scored on each tool's first 10 distinct files; a refactor on every file.
- **codecite's cap.** `codecite search` prints at most the corpus's
  `max_results`, 50 in the prepared corpus, and a result is a piece of a
  file. Every job asks for 50, so 10 distinct files can be filled. The report
  marks a refactor list that reached the cap.
- **A failed call is a failure:** counted, named, left out of every mean. A
  query with a flag outside the allowed list is a failed call too.
- **Report.** `results/work/`: `score.jsonl`, `metadata.json`, `summary.md`.
  Per job and tool: questions, failures, the mean and codecite search's paired
  difference with a bootstrap interval. Then every question's score per tool.
  No file holds a time or a date.

## Steps

1. Mine candidate commits after the pin; read each; write 30 question texts
   that describe the task without file names or new identifiers.
2. `work.py` test-first: the label rule, loading and validation (structure,
   paths at the pin, a query per tool, no answer file named in a question's
   text), command lines, the four metrics and the expected values, the tables.
3. `search-speed work-label --clone DIR` writes the labels from history.
4. Get the queries from a fresh session; commit them unchanged; freeze the
   hash.
5. `search-speed score --set work`; run it twice and compare the bytes; time
   it.
6. README: what the set measures, what 30 questions can and cannot show, how
   to add questions.

## Left out

- More questions, other repositories, a SCIP index, hand-labelled enforcement
  sites, line-level scoring, the mechanical keyword row, CI.
- These results in `README.md`, `docs/comparison.md` or any headline.
