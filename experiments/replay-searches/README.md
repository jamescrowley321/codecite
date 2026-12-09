# Replayed agent searches

Every search the eval agents made on the replay tasks, replayed through the
agent's own tool, `codecite search` and the history benchmark's `git grep`
ranking, and scored by whether the file the agent went on to edit came back
first (#424). Deterministic: no model runs, and the same logs and binaries
give the same numbers.

Why: in the agent-channels run Sonnet and Opus never called codecite, so the
agent eval can't show what codecite's retrieval would have done for them
(`experiments/benchmark-audit/`, gap 3). This asks it with the agents' real
questions instead.

## Results

111 searches from 63 runs (76 distinct), scored against the files the agent
edited next. Full tables, by kind, model, task and arm, are in
`results/scorecard.md`.

| Engine | Recall@1 | Recall@10 | MRR |
| --- | ---: | ---: | ---: |
| Agent's own tool, replayed (`rg -l`, globs) | 0.28 | 0.61 | 0.41 |
| `codecite search`, the same words | **0.40** | **0.85** | **0.54** |
| History benchmark's grep ranking, the same words | 0.22 | 0.80 | 0.38 |

- **codecite ranked the edited file higher than the agent's own tool on 58
  searches and lower on 16** (22 tied with both in the top 10, 15 neither).
  Against the grep ranking: 61 to 29.
- **The agent's tool lists the file somewhere 71% of the time** (median 6
  files), but in path order, so it is first in 28%. codecite puts it in the
  top 10 in 85% and first in 40%.
- **Baseline arm alone** (65 searches): codecite 0.85 Recall@10, the agent's
  tool 0.57, the grep ranking 0.78. Counting each distinct search once (76):
  0.83, 0.55 and 0.76, with Recall@1 close (0.33, 0.30, 0.25).
- **Where the agent's tool wins:** Claude Code's Grep tool (29 searches),
  aimed at a directory with a precise regex, puts the file first in 59%
  against codecite's 38%, at about the same Recall@10 (0.86 against 0.90).
  And on the Terraform task (40 searches) codecite never ranks the file
  first (Recall@1 0.00, Recall@10 0.70), where the agent's tool does in 28%.
- **Reads** (201) aren't searches: 71% of the files the agents read were ones
  they went on to edit.

How far this goes:

- **Small and Haiku-heavy.** 93 of the 111 searches are Haiku's; Sonnet made
  8 and Opus 10 that survived the filters below. Repeats across epochs weigh
  the pooled rows; the distinct row removes them.
- **The label is noisy.** An agent searches for callers, examples and tests
  as well as for the file it will edit, so no engine can reach 1.
- **Not like for like on scope.** The agent's tool searches where the agent
  pointed it (a directory, a glob); codecite and the grep ranking search the
  whole repository with the words alone. That favours the agent's tool on
  Recall@1 and costs it nothing on Recall@10.
- **The agent's rank is path order.** Claude Code orders Grep and Glob by
  modification time, which the replay can't reproduce; "listed at all" is
  the measure that ignores order.
- **Cut commands.** The store keeps 300 characters of each call, and 575
  Bash calls were cut inside their command. Their searches are dropped, so
  agents that search with long command lines are under-counted.
- Four repositories, all the owner's, at six base commits.

## What was replayed

**Transcripts.** The CI eval workflow's log artifacts for the replay tasks
(`eval-logs-*replay*`, 22 artifacts, 66 logs, 450 Claude Code runs on Haiku,
Sonnet and Opus). Only logs written since #199 keep Claude Code's tool calls
(the sample store's `tool_calls`); the 285 runs before it hold none and are
counted, not read. That leaves 165 runs: the quick A/B of the assist hook on
the four first-generation replay tasks (baseline and assist arms, 120 runs)
and the baseline calibration of the three `-v2` tasks (45 runs).
`sources.json` lists every log and what it held.

The agent-channels and CodeGraph adoption runs (#414, #431) ran by hand and
their logs are gone: no `.eval` file from either is left on this machine, and
only their scorecards are committed. Neither were #384's. The fixture tasks (`fastapi-middleware`,
`backchannel-logout`, `client-auth-uri`, `house-rules`) are left out: their
project is a small fixture beside a separate corpus, not one repository at a
commit, and `spec-questions` edits nothing.

**Intents.** Each Grep, Glob and Read call, and each `grep`, `rg`,
`git grep` and `find -name` in a Bash call (which is how the agents mostly
searched: 2,090 Bash calls against 101 Grep and 5 Glob). A grep after a pipe
that names no file filters another command's output and is skipped; a `cd`
carries to later commands, and one that leaves the project makes the
relative paths after it unknown. Its label is every file the agent edited after it
in the same run. Dropped, and counted per task in `results/<task>-dropped.json`:

- searches after the run's last edit (no label);
- searches whose every path is a file: the agent already knew the file and
  looked inside it;
- searches naming a path not in the tree: one the replay's cwd tracking got
  wrong;
- searches outside the project (161, counted in `sources.json`): an absolute
  path elsewhere, a shell variable (`$D/descope`, the Go module cache), the
  home directory, or a relative path after a `cd` that left the project or a
  cut command that may have moved the cwd;
- searches whose edited files are all new at the base commit;
- searches with no word to search with (a regex of punctuation alone);
- inverted greps (`-v`, grep's `-L`, `--files-without-match`), counted in
  `sources.json` (none here);
- patterns rg can't compile, replays past 60 seconds, Globs reaching outside
  the tree (`..`, an absolute pattern), and labels codecite-bench can't read
  as a file (a `#`, or a lowercase root name without an extension such as
  `justfile`): none in these logs;
- a Grep or Glob whose input was cut at the store's 300 characters, since the
  cut may have taken its path, glob or type (none here; `truncated`), and
  every search of a Bash call cut inside its command (575 calls;
  `truncated_bash`). A Bash call cut after its command keeps all its
  searches.

Not searches, so neither kept nor counted: `rg --files`, `rg --type-list`,
and a grep or rg reading its patterns from a file (`-f`).

The replay follows the call: a grep without `-r` skips a directory it is
given, so rg gets only its file arguments; `--include` and `-g` become rg
globs and `--exclude`, `--exclude-dir` negated ones; rg's `-T` and
`--type-not` pass through; grep, git grep and find read dotfiles, so rg gets
`--hidden`, as it does for rg's own `--hidden`, `-.` and `-uu`, and for Claude
Code's Grep, which is assumed to read them too. A Glob's braces
(`*.{ts,tsx}`) are expanded. A redirection's target (`2>&1`, `&>/dev/null`)
is never read as a path, and a backslash line continuation joins its lines.

**Engines.** All three see the repository at the task's base commit.

| Engine | What it gets | Ranking |
| --- | --- | --- |
| Agent's tool | The call as made: `rg -l` with its pattern, paths, globs, excludes, types, case, word and hidden-file options (a grep's basic regex converted); a Glob from its path, braces expanded; a find's `-name`; a Read's file | None: files in path order. Claude Code's Grep and Glob sort by modification time, which a fresh checkout doesn't keep, so the rank is where the agent would meet the file reading the list |
| `codecite search` | The intent's words: a regex's escapes and punctuation, and a path's or glob's separators, become spaces | BM25 over chunks, one result per file (`codecite-bench`, as the history benchmark) |
| Grep ranking | The same words | The history benchmark's baseline: files by how many of the words they hold (`codecite-bench --grep`) |

codecite and the grep ranking don't get the agent's paths or globs: they
search the whole repository, where the agent's tool searched where it was
pointed.

## Run it

Needs release builds of `codecite` and `codecite-bench`
(`cargo build --release --locked -p codecite -p codecite-bench`), the
history benchmark's clones in `~/.cache/codecite/history/` (`evals/history/run.sh`
makes them), `gh` logged in, and uv.

```sh
cd experiments/replay-searches
uv run replay-searches fetch /tmp/replay-logs     # CI artifacts, about 8 MB
uv run replay-searches extract /tmp/replay-logs   # -> intents.jsonl, sources.json
uv run replay-searches score                      # -> results/
```

`fetch` takes only artifacts from `evals.yml` runs on this repository's own
branches, never a fork's, and unpacks each beside its directory, renaming it
only once whole. `score` takes about a minute per task. `uv run replay-searches report`
rebuilds `results/scorecard.md` from the per-intent results.
`uv run --locked pytest` tests the parsing, scoring and CLI steps.

## Files

- `intents.jsonl`: every labelled intent, one per line, with its log, task,
  model, arm and epoch.
- `sources.json`: every log read, with its samples, runs with calls, intents
  and unlabelled searches.
- `results/<task>.jsonl`: every scored intent with the rank each engine gave
  its first labelled file (null when outside the top 10 for codecite and the
  grep ranking, or not listed at all for the agent's tool) and how many files
  the agent's tool listed.
- `results/<task>-dropped.json`: what was dropped and why.
- `results/scorecard.md`: the tables above and more, by kind, model, task
  and arm.
