# Replay the agents' own searches through codecite (#424)

**Goal:** score `codecite search`, the agent's own tool (`rg` and globs) and
the history benchmark's `git grep` ranking on every search the eval agents
made, labelled with the file the agent went on to edit. Deterministic, no
model spend.

**Where:** `experiments/replay-searches/`, a uv + Click project like
`experiments/cli-vs-rg/`.

## Steps

1. **Find the transcripts.** Local logs of the agent-channels and CodeGraph
   adoption runs are gone; the CI eval workflow keeps each run's logs as an
   `eval-logs-*` artifact. Take the replay tasks' artifacts: their corpus is
   one repository at a base commit, and the history benchmark's clones hold
   it. Only logs since #199 keep Claude Code's tool calls in the store.
2. **Parse intents, test-first** (`shell.py`, `extract.py`): Grep, Glob and
   Read inputs, and grep, rg, git grep and find in Bash commands, with `cd`
   tracked and pipe filters skipped; tolerate inputs cut at 300 characters.
   Label each with the files edited after it.
3. **Replay and score, test-first** (`score.py`): extract the base commit,
   replay the agent's call with rg or a glob, and write a `codecite-bench`
   queries file so codecite and the grep ranking are scored exactly as the
   history benchmark scores them. Drop in-file searches and labels new at
   the base.
4. **Report** (`report.py`): Recall@1, Recall@10 and MRR per engine, pooled
   and by kind, model, task and arm; codecite's wins and losses against each
   other engine; distinct intents apart from repeats.
5. **Commit** the intents, per-intent results and scorecard, and write the
   README with the results.
