# Side by side: one question, every code-search tool (#440)

The same labelled question goes to codecite and to the code-search tools an
agent could use instead, each through its own CLI, and each is scored on
whether it found the right file, with its warm time and output size beside
it. It answers gaps 1 and 2 of the benchmark audit
(`experiments/benchmark-audit/README.md`, #421): codecite was judged mostly
against `rg` on speed and a word-count `git grep` on quality.

Two products: `results/scorecard.md`, the numbers, and
`results/transcripts.md`, three questions picked by rule and then one from
every other repository, with each tool's exact command and the first lines it
printed (tree paths shown relative to the tree). `docs` puts both, shortened
and with the first three transcripts only, into
`docs/comparison.md`, and `docs --readme` writes the README's comparison
table. `--check` with either writes nothing and fails when the page is out of
date.

## Questions

Only labels other benchmarks already froze (`src/side_by_side/questions.py`):

| set | questions | repositories | answer |
| --- | ---: | --- | --- |
| history | 206 | the five small ones, at `evals/history/` pins | any file the PR changed |
| describe | 200 | the same, same pins | the file that holds the behaviour |
| generic-symbol | 50 | Linux, Keycloak, Django, ripgrep, Excalidraw | the defining file |
| generic-plain | 21 | the same | the file that holds the behaviour |

The two generic sets come from `experiments/retrieval-generalization/cases.json`:
its scored cases with an answer, `exact` and `qualified` names and one-word
`term`s in generic-symbol, `behaviour` in generic-plain. Its `path` cases (a
path filter not every tool takes) and `no-result` cases are left out.

## Tools

Each runs at the work tree's root, at its defaults, with its default output,
capped at ten results where it has a cap (`src/side_by_side/tools.py`):

| tool | command | takes |
| --- | --- | --- |
| `codecite-search` | `codecite search --limit 10 -- <corpus> "<question>"` | the question |
| `codecite-def` | `codecite def -- <corpus> <symbol>` | symbol questions only |
| `rg-l` | `rg -l -i -F -e <kw> ...` (`-w`, case-sensitive, for a symbol) | keywords |
| `git-grep-l` | `git grep -l -i -F -e <kw> ...` (likewise) | keywords |
| `zoekt` | `zoekt -index_dir <dir> -l 'case:no ("kw" or ...)'` (no cap: first ten scored) | keywords |
| `codegraph-query` | `codegraph query -p . -l 10 -- "<question>"` | the question |
| `codegraph-explore` | `codegraph explore -p . --max-files 10 -- "<question>"` | the question |
| `codecite-codegraph` | `codecite codegraph search --limit 10 -- "<question>"`, reading `codegraph-query`'s `.codegraph/` (#455) | the question |
| `semble` | `semble search -k 10 --content all -- "<question>" .` | the question |
| `codanna` | `codanna mcp semantic_search_with_context --args '{"query": ..., "limit": 10}'` | the question |
| `probe` | `probe search --max-results 10 -- "<question>" .` | the question |

Deviations from a tool's bare defaults, each for a stated reason: Semble
searches `--content all` because the answers include docs and config (its
default is code only);
codecite names its corpus explicitly so a question whose first word is a
corpus name stays a question. Probe runs in its own systemd user scope capped
at 8 GiB of RAM and no swap: uncapped, one plain-English question took it to
24 GB before the kernel killed it; capped, it is killed at the cap and scored
as a failure. Its times include `systemd-run`'s start. Where no user scope
starts (no user manager, as over SSH without lingering), Probe is not run
rather than run uncapped. `rg -l` and `git grep -l` do not rank: their
ten are the first ten they print (rg's order varies run to run, git grep's is
path order), and `listed` in the scorecard says how often an answer was
anywhere in their whole list.

Versions are in `results/versions.json`; the embedding model each of
Semble and Codanna indexed with, and the Hugging Face revision of its
weights, are under `models` in `results/metadata.json`. Installed for this run, user-local:
zoekt with `go install github.com/sourcegraph/zoekt/cmd/{zoekt,zoekt-index}@latest`
(the module version is recorded, no ctags), Probe 0.6.0 with
`cargo install --locked probe-code@0.6.0` (it needs the system OpenSSL, so
build with Homebrew off `PATH`). CodeGraph, Semble and Codanna were already
installed.

ck (`BeaconBay/ck`, 0.8.1) was in the recorded run and was dropped on
2026-12-15, its rows removed from `results/`: its last commit was
2026-10-11, 26 of the 508 packages in its lockfile carried advisories in the
OSV database, and it took 1.4 h to index Keycloak and did not finish Linux
in 10 minutes.

## Keywords for grep-like tools

`rg`, `git grep` and zoekt can't take a plain-English question. Each question
is turned once into the keywords an agent would most likely grep for, by a
fixed rule (`src/side_by_side/keywords.py`), and the result is committed as
`keywords.json` so it can be read and argued with:

1. A question that is one symbol (`vfs_read`, `Flag.name_long`) gives its
   parts, split at `.` and `::`, matched as case-sensitive whole words. A
   one-word question labelled a term, not a name (`preadv2`), follows rule 2.
2. Otherwise, at most three keywords, matched case-insensitively as
   substrings, any of them (OR):
   1. code-like tokens first, in the order they appear: anything in
      backticks, and any word with `_`, an inner capital, `::`, a dot between
      letters, a `/` or a leading `--`. A path gives its last part, a
      qualified name its last part unless it is a file name, `--flag` loses
      its dashes;
   2. then the remaining words of four letters or more that are not stop
      words, longest first, each cut to a prefix both its forms share
      (`lenses` greps as `lens`, `binaries` as `binar`); a word whose form is
      already picked is skipped.

   A conventional-commit prefix (`feat(scope):`) drops its type and keeps its
   scope as a word.

`uv run side-by-side keywords` rewrites `keywords.json`; a test fails when
it and the rule disagree. The rule is not tuned to the answers: it never
reads them.

## Scoring and timing

A question's rank is the position, from 1, of the first answer file in the
first ten distinct files a tool printed. Recall@1, Recall@10 and MRR are
over every question the tool took. A call that crashed or exited with an
error scores as a miss and counts as a failure;
a tool that can't be installed or can't index is listed as not run. A tool
whose every call on a repository failed is treated like one whose index
failed there: it has no score on that repository (—), and the scorecard
lists it under "Tools that did not run".

Every (question, tool) runs once, untimed, as round 0: that call is scored
and keeps its command, its files and its first lines. Then a fixed-seed
sample of up to 20 questions per set and repository (`--timed-questions`) is
timed over `--rounds` (default 2) warm rounds: a new process per call, the
page cache loaded, process start included, the order shuffled with a fixed
seed. Before each repository the run waits for a quiet machine (no `rustc`
or `cargo`, 1-minute load under 3 for 3 minutes; `quiet.py`).

## Cost

There is no time cap: every tool indexes and answers to completion, however
long it takes (`--index-timeout` and `--call-timeout` exist for a quick run,
off by default). What a tool costs is part of the result:

- **Index**, built from scratch (`--fresh`, the default, deletes each tool's
  index first): wall time, CPU time (user plus system of the tool and every
  process it waited for), peak RSS, and the index's size on disk. In
  `results/index.json`.
- **Per call**: wall ms, CPU ms and peak RSS, in every row of the calls
  files.

Both come from `wait4`, so peak RSS is that of the largest single process
(CodeGraph's Node, Semble's Python), not the sum of a tool's processes.
Sizes on disk: codecite's database with its WAL, zoekt's shards,
`.codegraph/`, Codanna's `.codanna/index` (not the embedding model it
downloads), and Semble's cache directory (`XDG_CACHE_HOME` is pointed
at the run directory per repository; its model stays in the user's Hugging
Face cache). `scorecard.md` has a cost table per repository, and `docs` puts
the large repositories' costs on the page beside recall.


These are not the history benchmark's numbers: `codecite-bench` reads 50
results and scores the first ten distinct files; here codecite prints ten
results, which may hold fewer than ten files, as an agent calling the CLI
would see.

## Rerun

```sh
cargo build --release --locked -p codecite
cd experiments/side-by-side
uv run side-by-side run --detach            # the five small repositories
uv run side-by-side run --large --detach    # Linux, Keycloak, Django, ripgrep, Excalidraw
uv run side-by-side score                   # results/scorecard.md
uv run side-by-side transcripts             # results/transcripts.md
uv run side-by-side docs                    # docs/comparison.md's block
uv run side-by-side docs --readme           # the README's comparison table
uv run pytest && uv run ruff check
```

`--repo`, `--tool` and `--set` (each repeatable) run a subset; the tools run
replace their own rows in a repository's calls file and every other tool's
rows stay (`--set` with a subset of sets drops the other sets' rows of those
tools). The run directory defaults to
`$XDG_CACHE_HOME/side-by-side`: private work trees at each pin (sharing the
objects of `~/.cache/codecite/history/<repo>` or `~/repos/<repo>`, else
cloned), codecite's data home, CodeGraph's HOME and zoekt's shards. Tools
that index into the tree (CodeGraph, Codanna) have their directories
added to the tree's `.git/info/exclude`, and codecite indexes last, so no
tool searches another's index. Before codecite indexes, `index_repo` settles
the tree (`settle`, #461): it waits until nothing in the tree was modified in
the last 2.5 s, then refreshes git's index. A codecite from before #491 hashes, on
every query, each file modified within 2 s of its index run, so a tree indexed
straight after its checkout paid that on every timed call, which no real
checkout does: on Keycloak, about 130 ms a warm call instead of 20. Results
measured before 2026-12-19 overstate codecite's warm and hot latency by that.
From #491 on a query reads only HEAD and git's index file; the refresh keeps
git from rewriting that file under the timed calls.

`tools.py` holds only the adapters (command line, environment, index steps,
output parser), so other harnesses can import it: #427 (search-speed) and #423
(codecite-bench engines).

## codecite reading CodeGraph (#455)

`codecite-codegraph` was scored against `codegraph-query` on the same `.codegraph/` index, on the
five small repositories and ripgrep only (round 0, no timing), at three builds of
`codecite codegraph search`: `results/codegraph-reader/before` (every word must match),
`ranking` (exact names and definitions first) and `after` (that, plus the any-word pass with
stop words and stems). Recall@10, Recall@1 in brackets:

| tool | five small (406) | ripgrep (14) |
| --- | ---: | ---: |
| `codegraph-query` | 0.35 (0.09) | 0.86 (0.64) |
| `codecite-codegraph`, before | 0.00 (0.00) | 0.64 (0.64) |
| `codecite-codegraph`, ranking | 0.00 (0.00) | 0.64 (0.64) |
| `codecite-codegraph`, after | 0.36 (0.16) | 0.93 (0.86) |

The ranking change moves nothing here: these sets hold 9 symbol questions, all already
answered first. It is for a name many symbols share, as on Keycloak, which is left to a large
run. Reproduce one build with

```sh
uv run side-by-side run --run-dir ~/.cache/side-by-side --binary <codecite> \
  --results results/codegraph-reader/after --tool codegraph-query --tool codecite-codegraph \
  --repo blind-peer-review --repo codecite --repo identity-model --repo identity-stack \
  --repo terraform-provider-descope --repo ripgrep --rounds 0 --no-index --quiet-seconds 0
```

## Results

See `results/scorecard.md` and `results/transcripts.md`. The scorecard and the
docs block lead with correctness and warm search speed per repository size,
the five small repositories pooled, then ripgrep, Excalidraw, Django, Keycloak
and Linux; then one table of whether each tool can index and answer on
Keycloak and Linux at all (first index's wall time and peak RSS, or why not).
The per-set tables and the full cost per repository follow.

Notes on the recorded run (2026-12-12):

- Linux ran with `--index-timeout 600 --call-timeout 30`, the only capped
  repository: Codanna did not finish indexing in 10 minutes, and every
  Probe call timed out at 30 s, so those two have no Linux score.
- Linux has only 16 questions, so its accuracy column is indicative.
- Linux's Semble and Codanna index timings may be inflated: another index
  build overlapped them from 14:16 to 14:19 on 2026-12-12.
- The CodeGraph commands recorded in `calls-*.jsonl` put the question before
  `-p`; the adapter now puts it after `--` (as above), so a question that
  starts with `-` can't be read as an option. No recorded question starts with
  one, so the results stand.
- zoekt's recorded calls escaped a keyword's regexp characters only once
  inside its quotes, and zoekt's quoted strings drop one level of
  backslashes, so a `.` in a keyword (`AGENTS.md`, `uv.lock`) matched any
  character. The adapter now escapes twice. This touches zoekt on 12 of the
  477 questions, which could only have matched more files; the committed
  zoekt results keep the earlier escaping rather than being rerun.
- zoekt's recorded calls on the 50 symbol questions matched each part as a
  case-sensitive substring, not a whole word as `rg -w` and `git grep -w`
  do; the adapter now adds `\b` on each side. Those committed zoekt results
  also stand as run, and can only have listed more files.
- The embedding models under `models` in `metadata.json` were read from the
  run's indexes and caches on 2026-12-13, after the run; the harness now
  records them at run time.
