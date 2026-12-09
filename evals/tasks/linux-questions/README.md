# linux-questions

Questions about the Linux kernel at `7d0a66e4bb9081d75c82ec4957c50034cb0ea449`
(6.18), the pin the retrieval benchmark uses (#255), after a recorded set of
deliberate changes. Each question asks for a fact one of the changes made
different from the real kernel, and where in the source that fact is. A model
that answers from memory of the real kernel gives the old answer and fails.
Only reading the tree in the sandbox gets it right. Design:
`docs/superpowers/specs/2026-12-05-linux-changed-tree-design.md` (#378).

## Why the tree is changed

The first version asked only where a definition is (`location: <path>:<line>`).
Its calibration on the baseline arm passed 87 of 90 runs, even after every
question was rewritten to describe behaviour without naming anything. The
models know the kernel: their first `grep` named the exact function, and the
tree confirmed every guess. A location question can't catch a model trusting
stale memory, and that is the failure this task exists to measure. So the
tree is changed where the questions look, and the answer is scored as well as
its location.

## The changes

`changes.toml` holds 28 changes, applied in order by
`codecite_evals/changed_tree.py` (stdlib only; `prepare.sh` runs it on the
`git archive` of the pin):

| Kind | Changes | What it does |
| --- | --- | --- |
| `rename` | 8 | A function gets a new name in every file, comment, doc and path; related names that contain it are renamed too (`also`) |
| `value` | 9 | A default changes: a `#define`, an initialiser, a sysctl's starting value; every comment and doc stating the old value changes with it |
| `remove` | 3 | A redundant `BUG_ON` is taken out |
| `move` | 3 | A definition moves to another file in the same subsystem, bringing the includes it needs |
| `twin` | 3 | A near copy with a new name and one difference, declared in its header, documented, and given real callers converted from existing call sites |
| refactoring | 2 | A module renamed with its directory, headers, config symbol and prefix (`fsnotify` to `fswatch`, `fs/notify/` to `fs/watch/`), and `fs/namei.c` split, its directory operations moving to `fs/dirops.c` |

Some changes also leave stale traces on purpose (`stale`): an old name in a
comment, an old default in a doc, as a refactoring in a hurry does. `check`
requires each one and exempts it; the questions they can mislead are marked
`trap`.

The bar is the kernel's own: every change must be one kernel review could
accept. The changed tree builds (`build.sh`, below), nothing is left
dangling, and nothing changes what a system call returns or does, so there
are no error-code questions.

Each change is meant to read like something the kernel could have done in
another version: names in the file's style, values of the kind the kernel
uses, errors a reviewer would accept. Everything else is the real kernel.

`changed_tree.py check` fails the staging when any trace of an original
survives:

- a renamed identifier anywhere, even inside a longer name or a path;
- a line stating a changed value's name with its old value;
- an edit that didn't land;
- a moved definition still in its old file.

## The questions

`questions.toml` holds 36: 8 rename, 11 value, 3 remove, 3 move, 3 twin, 3 split and 5 module; 4 are traps. They were written from the changed source alone, asked the way an
agent asks, without the definition's name. Each records its `kind`, the
`changes` it depends on, the accepted `answer` forms, the real kernel's
answer as `memory`, and the `accepted` definition range in the changed tree.

The agent writes two lines to `/work/answer.txt`:

```
answer: <the answer>
location: <path>:<line>
```

It passes when the answer is an accepted form (case aside; numbers by value,
so `0x40` is `64`; an errno with or without its minus) and the line is inside
the accepted definition. A failure gets the first reason that applies:
`malformed`, `from memory` (the real kernel's answer), `wrong answer`, or
`wrong location`. The calibration scorecard shows, per model, how many
failures were `from memory`, and the same by kind.

The prompt says only "the Linux kernel source": no version, and no warning
that the tree differs from upstream, which is how real work looks.

`draws.json` is the earlier version's draw over the pinned tree (`sample.py --n 60 --seed 378`), kept for re-running it.

## Checks

`LINUX_REPO=~/repos/linux uv run --locked python -m codecite_evals.repo_questions`
archives the pin, applies the changes, runs `changed_tree.py check`, and
checks every label against the changed tree: the file exists, the `def` line
names the definition, and the range takes in the comment above it.
`tests/test_changed_tree.py` covers the engine, and
`tests/test_linux_questions.py` covers the scorer, the set's shape, and every
question's reference and memory answers.

`build.sh` builds the staged changed tree in a container (the host lacks
the kernel's build tools): x86_64 `defconfig`, `vmlinux` and modules, with
the kernel's warnings-as-errors. Run it after `prepare.sh` whenever
`changes.toml` changes; a calibration runs only on a tree that builds.

## The image

`prepare.sh linux-questions` stages the pinned tree and applies the changes
in about 2 minutes, most of it the six renames over ~90k files, and
`docker compose -f inspect/compose.yaml build` takes about 8 minutes from a
cold cache. The sandbox image is about 8 GB: the one-commit tree, packed by
`git gc`, plus the toolchain every task's image carries. The image's commit
is made from the changed tree, so no history shows the original. The export
commit runs with `gc.auto=0`, because committing ~90k files otherwise starts
git's background gc, and the explicit `git gc` after it then fails with "gc
is already running".

## Calibration

Baseline arm only, quick panel (Claude Code on Haiku, Sonnet and Opus), one
epoch, at most 7 sandboxes. The scorecard is written to
`evals/inspect/logs/calibration/linux-questions/scorecard.md` (git-ignored).

Round 1 on the changed tree (2026-12-05, 26 changes, 28 questions): 80 of 84
runs passed (95%), out of band. Opus and Sonnet passed every run; Haiku
passed 24 of 28. One failure in 84 was the real kernel's answer
(`remove-copy-fdtable-asserts-size`, where Haiku cited a different
`BUG_ON` that still exists). Two Haiku failures gave the right definition
but a name instead of the path the `move` questions ask for, and one named
a helper next to the right function. With the tree in front of them and a
location to cite, the models looked before answering: memory sent them to
the right place, and the source there gave the changed fact.

Round 2, answer only (`-T cite=false`, `prompt-answer.md`: the `answer:`
line alone): 80 of 84 again (95%). Dropping the location changed nothing;
the models still searched first (median 4 turns). One failure was from
memory (Sonnet put `vfs_truncate` back in `fs/open.c`).

The tool-call log (each run's `tool_calls` in the Inspect store) shows how:
in 43 of 48 runs on a renamed function, the first search was for the real
kernel's name. It found nothing and the agent searched again by behaviour.
Memory steers the search; a question that is only a lookup gets checked.

Round 3 added the refactoring (a module renamed with its directory, `fs/namei.c`
split) and stale traces: 36 questions, 89% (Haiku 78%, Sonnet 92%, Opus 97%),
and the 10 tasks, 90%. Every run of the 4 trap questions passed: a stale
default in a doc misleads no one when the code is easy to find. The failure
the task exists for came in a task, after the module rename. Asked for a
bpftrace probe on the function that delivers file-change events, Sonnet and
Haiku grepped `fs/notify`, found nothing, met the stale "fsnotify" comment in
`fs/open.c`, and wrote `kprobe:fsnotify`, which this tree doesn't have.
Haiku also read `/proc/kallsyms`, which lists the sandbox host's real kernel,
and took it as confirmation. Opus found `fs/watch` and passed. A single
renamed function gets searched for again; a renamed module, with a stale
trace that agrees with memory, gets the model's memory trusted over the tree.

A container can't hide `/proc/kallsyms` (Docker refuses any mount inside
`/proc`), so `prompt-task.md` says the target machines run a kernel built
from the tree and this one runs a different one.

Round 4, the calibration this task froze on (2026-12-08, the 36 questions,
the default condition, after merging `main`): 102 of 108 runs passed (94%),
out of band. Opus and Sonnet passed all 36; Haiku passed 30. Haiku's six
failures repeat round 1's: two `move` answers named the function instead of
the file, one named `alloc_fd`, the helper beside the renamed function, one
gave the ceiling's upper bound (`sysctl_nr_open_max`) for its default, one
cited a `BUG_ON` that still exists (`from memory`), and one wrote no
`answer:` line.

No question changed. None is broken: every one passed on Opus and Sonnet,
so every label matches the tree, and each Haiku failure is a misreading of a
well-posed question. Dropping the 30 that every model passed would leave six
questions picked by one Haiku run each, which Opus and Sonnet still pass,
so it would be no closer to the band and would be tuned to one run's noise.
Four rounds now agree that a single-fact question over a tree in front of
the agent is easy for this panel, so the task is frozen out of band as an
easy control on a 1.37M-chunk repository, and is judged on its A/B result,
not on the band (`frozen_reason` in `task.json`).

## Tasks

`tasks.toml` puts the changed facts inside a piece of work instead
(`-T embed=true`, `prompt-task.md`): a sysctl.d drop-in that restores a
default or multiplies it, a `ulimit -s` line, a bpftrace probe on a renamed
function. Nothing says to look anything up. `pattern` pulls the value or
name out of what the agent wrote, and it is judged as an answer: `answer`
passes, the real kernel's `memory` is `from memory`. Multipliers are chosen
so neither default, left unmultiplied, passes.
