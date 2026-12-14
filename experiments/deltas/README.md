# Deltas: how each code-search tool handles a changing repository (#444)

A repository changes under a code-search tool while an agent or an engineer works. This
benchmark replays real change sequences and asks, per tool, what an update costs, whether the
tool finds what changed, whether it still returns what is gone, and whether search slows
after many updates. Design: `docs/superpowers/specs/2026-12-12-deltas-design.md`.

```sh
uv run deltas derive                  # labels.json: deltas and questions, from git alone
uv run deltas run --detach            # the five small repositories; log in ~/.cache/deltas/run.log
uv run deltas run --repo keycloak     # the large one, under the practical budget
uv run deltas score                   # results/summary.md
uv run deltas docs                    # the deltas section of docs/how-it-works.md
uv run pytest && uv run ruff check
```

A correctness-only run (no search-speed timing) is `uv run deltas run --rounds 0`; run it
with `nice -n 19` while another timed run holds the machine. `--after-unit <unit>` waits for a
systemd user unit to finish before each repository.

## Deltas and questions

From each repository's pin (`evals/history/<repo>/manifest.toml`; Keycloak's from
`experiments/retrieval-generalization/corpora.toml`): up to six real later commits on the
first-parent line (commits that change no definition are stepped over), then four
uncommitted edits: add a function, rename a symbol, delete a file, move a file.

Each question is one symbol the delta added, removed or moved, labelled from `git grep` and
the per-language definition patterns in `src/deltas/defs.py`; the rules are in
`src/deltas/labels.py`. `labels.json` records every commit, edit and question, and the run
replays exactly that.

## What each tool does to catch up

| tool | update | step |
| --- | --- | --- |
| codecite search, def | incremental | `codecite index` |
| CodeGraph query, explore | incremental | `codegraph sync .` |
| ck | incremental | `ck --index .` |
| Codanna | incremental | `codanna index .` |
| Semble | on search | its next search rebuilds its cache |
| zoekt | rebuild | `zoekt-index` again |
| rg, git grep, Probe | none | read the tree every call |

The tool adapters, the process timer, the memory cap, the index step and the quiet wait are
imported from `experiments/side-by-side` (an editable path dependency), not copied.

## Budget

A first index over 600 s or an update over 60 s makes a tool "not practical at this size"
for that repository; it is skipped there from then on. A call over 60 s is killed and scored
as a failure.

## Results

`results/calls-<repo>.jsonl` (one row per call or update), `results/metadata.json`,
`results/versions.json`, `results/pin/index.json` and `results/final/index.json` (index
builds at the pin and at the final tree), `results/summary.md`.
