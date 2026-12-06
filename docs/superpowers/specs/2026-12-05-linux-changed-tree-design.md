# Linux question task on a changed tree: design

Issue: #378. Replaces the location-only questions of PR #384.

## Why

The Linux question task (`2026-12-03-linux-questions-design.md`) asks where a
definition is and scores a `path:line`. Its calibration, baseline arm only,
passed 87 of 90 runs (97%, every model at 97%), even after the questions were
rewritten to describe behaviour without naming anything. The transcripts show
why. The models know the kernel: their first `grep` names the exact function
(`tcp_v4_connect`, `arch_timer_mem_frame`). Because the tree is there, every
guess from memory is checked before it is written. The anti-goal that design
set itself ("a file-and-line answer at a pinned revision can't be recalled")
does not hold.

The failure James wants measured is the opposite one, seen with the OIDC specs
in identity-model: the model has training data for the code or spec, answers
from it without reading, and is wrong for the version in front of it. It
hallucinates, infers from what is usual, or gives an older version's answer.
A task whose answer is a location the tree confirms can't show that, and
neither can a corpus the model has never seen: with no memory, there is
nothing to trust wrongly.

So the task keeps a real, well-known tree and changes it on purpose, in
recorded ways. The changes leave the code as realistic as before, but memory
of the real kernel gives the wrong answer. Only reading the tree in the
sandbox gets it right, and that is the work codecite is for.

## Goals

- A question task over Linux at the existing pin,
  `7d0a66e4bb9081d75c82ec4957c50034cb0ea449` (6.18), after a scripted,
  recorded set of changes ("the changed tree").
- Each question asks for a fact the change made different from the real
  kernel, and for the location that shows it. Both are scored.
- The scorecard says how often a failed answer is the real kernel's answer:
  how often a model answered from memory instead of from the tree.
- In band at calibration (40–80% pooled on baseline, no model passing every
  run), without tuning the questions to land there.
- Runs through the usual `prepare.sh` and `panel.sh`, locally, on quick and
  full tiers, as #384 does now.

## Non-goals

- A fully synthetic corpus. It is worth having later as a control for
  retrieval at scale, but it can't test memory getting in the way, and
  generated code doesn't search like real code.
- Repositories newer than the models' training cutoff. They test retrieval
  without memory, the same gap as a synthetic corpus, and they go stale with
  each model release.
- A changed tree that boots or passes the kernel's tests. It must build
  (Rules for every change), but nothing runs it.
- Changing other tasks. Whether `spec-questions`, the identity tasks and the
  replays are too easy is measured separately, by calibrating each.
- Running it in CI. As before, CI runs only the task's unit tests.

## Anti-goals

These would make the task fail even if it runs:

- **Changes a reader would notice.** Random or out-of-style names, values no
  kernel developer would pick, or code that reads as broken all tell the model
  the tree was altered, and it stops trusting memory everywhere. A change must
  look like something the kernel could have done in another version.
- **A trace of the original in the sandbox.** If the old name still appears
  anywhere in the tree, grep finds it and the question becomes a lookup again.
  The image holds no history, no change file and no answers.
- **Questions tuned to codecite.** As before, questions and labels come from
  the source alone, never from codecite or CodeGraph output.
- **Changing so much that memory is useless everywhere.** Most of the tree
  stays the real kernel. The trap only works where memory is mostly right and
  sometimes wrong, as with the specs.

## Approaches

Three corpora were considered:

1. **A real tree, changed on purpose** (chosen). Real code and structure, and
   memory that is confidently wrong where it matters. The change log is the
   answer key, so scoring is exact. The cost is care: every change has to
   stay consistent across the tree.
2. **A fully synthetic code base.** No memory at all, and any size. But
   generated code is uniform in naming and shallow in structure, has few near
   twins, and never tests a model trusting stale memory. Kept for later as a
   control (Non-goals).
3. **Real repositories newer than the training cutoff.** Realistic and
   unknown, but few are large, they age out with each model, and they don't
   test memory either. A small realism check later, at most.

James chose (1) in conversation.

## The changes

The changes are declared in `changes.toml` in the task directory and applied
by one deterministic script, `change.py`, to the `git archive` of the pin.
Same input, same tree. Each change has an `id`, a `kind`, its own fields, and
the question ids it serves. Six kinds:

| Kind | What it does | What memory gets wrong |
| --- | --- | --- |
| `rename` | Gives a function, struct, field, macro or enum constant a new name, everywhere: every C and assembly file, header, Kconfig, Makefile, `Documentation/` and comment | The name |
| `value` | Changes one constant: a `#define`, an enum value, a default in an initialiser, a limit in a check | The number or the setting |
| `errno` | Changes the error code an internal kernel function returns, where no system call passes it out unchanged | Which error comes back |
| `remove` | Takes out one internal check or step that the rest of the code makes redundant, so a question whose usual answer is yes now has the answer no | Whether the code does something |
| `move` | Moves a definition to another file that fits (a sibling `.c` in the same directory, with its prototype in the header it used) | Where it is |
| `twin` | Adds a near copy of a definition, with a different name and one difference in behaviour, next to the original | Which of two look-alikes answers the question |

Rules for every change. The bar is the kernel's own: **a change must be one
kernel review could accept.** James set it on 2026-12-05, after the first
set left new functions without callers, a security hook without its call
and a moved function without its includes. Broken or half-done code tells a
careful reader the tree was altered, and real kernel work never looks like
that.

- **It builds.** The changed tree compiles: x86_64 `defconfig` with
  `vmlinux` and modules, with no new errors or warnings
  (`changed_tree.py build`, run in a container, since the host lacks the
  kernel's build tools). The questions' files must be in that build.
- **Complete.** A new function is declared where its siblings are and has
  at least one real caller, converted from an existing call site it fits.
  Nothing is left dangling: no hook without its call, no declaration
  without a definition. Selftests, docs and comments that state the old
  behaviour change with it.
- **No userspace ABI break.** Linux never changes what a system call
  returns or does for an existing input. So `remove` changes take out only
  redundant internal assertions (a `BUG_ON` the code above already rules
  out), as the kernel keeps doing. The `errno` kind stays in the tool but
  has no questions: every error code reaches userspace somewhere, so no
  change of one passes review.
  Defaults that sysctls expose may change, as they have in real history
  (`somaxconn` went from 128 to 4096).
- **Plausible.** New names follow the surrounding file's style and prefix
  (`tcp_v4_connect` might become `tcp_v4_open_active`, never `foo_xyz`). New
  values are of the kind the kernel uses (powers of two for sizes, round
  numbers for timeouts). New errnos are ones a reviewer would accept.
- **Consistent.** A rename reaches every reference, by whole-word match over
  the whole tree, including comments and docs. A `value` change also
  updates any comment or doc in the tree that states the old value next to
  the same name. A `move` updates the `#include` and Makefile lines the
  build would need.
- **Small.** About 25–40 changes over a tree of 57,000 files. Everything else is
  the real kernel.
- **Targeted.** A change exists to serve one or more questions. Nothing is
  changed for its own sake.

`change.py --check` proves the changed tree is sound and fails the build when
it isn't:

- For every `rename`, the old identifier appears nowhere in the tree (`git
  grep -w` in a scratch repo of the changed tree finds nothing), and the new one
  didn't appear before the change.
- For every `value` and `errno`, the changed line holds the new value, and
  no comment or doc within the same definition, or that names the same
  identifier, still states the old one.
- For every `move`, the definition is in the new file and not the old one.
- For every `remove`, the removed line is gone and the rest of its function
  is unchanged.
- For every `twin`, both definitions exist and differ only in what the change
  declares.
- Every question's accepted location is checked against the changed tree,
  by the existing `check_labels` rules (the range names the definition and
  starts at its comment).

## Refactoring and stale traces

Added after the first calibrations (James, 2026-12-05). Single changes to an
otherwise intact tree are easy to recover from: the agent searches for the
name it remembers, finds nothing, and searches again, since every trace of
the original is gone. Code that AI writes goes through refactor after
refactor instead, and what misleads is what a refactor leaves behind. So:

- **A module rename:** the notification core `fsnotify` becomes `fswatch`:
  `fs/notify/` becomes `fs/watch/`, its headers, its `CONFIG_` symbol and
  every `fsnotify_` name with it (`rename` with `substring` and `paths`).
  The userspace API is untouched: none of it is in `include/uapi`, and
  inotify and fanotify keep their names.
- **A file split:** the directory operations (`vfs_mkdir` to the `rename`
  system calls) leave `fs/namei.c` for a new `fs/dirops.c`; the five static
  helpers they share become declared in `fs/internal.h`.
- **Stale traces, on purpose:** a few comments and docs keep the old name or
  value (`stale` in a change, which `check` requires and exempts):
  `copy_process` in a comment inside `clone_task`, the old defaults in the
  swappiness and `tcp_syn_retries` docs, `fsnotify` in a comment and a doc,
  and `fs/internal.h` still declaring the moved functions under its
  `namei.c` heading. Only comments and docs: the tree still builds and
  nothing in code dangles. A question whose first obvious search meets one
  is marked `trap`.

## Questions

About 30, written the way an agent asks, with no identifier, proper noun or
distinctive literal from the source, as the current set is. Each one depends
on at least one change. A rough mix, which the builder may shift:

| Kind of question | Count | Example |
| --- | --- | --- |
| What is it called (`rename`) | 8 | "What is the function that starts an active IPv4 stream connection called?" |
| What value (`value`) | 11 | "How many times does the kernel resend the first connection request before it gives up, by default?" |
| Does it (`remove`) | 3 | "When a new descriptor number is allocated, does the allocator assert that the slot holds no file?" |
| Where is it (`move`) | 3 | "Which file defines the function that …?" |
| Which one (`twin`) | 3 | A behaviour only one of the two look-alikes has |

The six questions kept from the retrieval benchmark and the 24 drawn with
`sample.py` (seed 378) can be reused as starting points where their
definitions suit a change. Their location-only form is dropped.

Each question records:

- `id`, `text` (what the agent gets), `source` (as now);
- `changes`: the change ids it depends on;
- `answer`: every accepted form of the closed-form answer (a name, a number
  in decimal or hex, an errno name, `yes`/`no`, a path);
- `memory`: the answer the real kernel at the pin gives, used only to
  classify failures (see Scoring). For a `twin` question it is the other
  look-alike's answer, the one that matches the real kernel. For a `remove`
  question it is `yes`, so every wrong answer to one is `from memory`; that
  is why the share is also reported by kind;
- `accepted`: the locations that show the answer, as `{path, start, def,
  end}` ranges in the changed tree. A range is always the whole definition,
  from its comment, as `check_labels` requires now. For `errno` and `remove`
  questions that makes the location half easy once the right function is
  found, which is accepted: for those kinds the answer is what matters, and
  a narrower range would need a second labelling rule. (Builder's call,
  settled in review.)

## Answer and scoring

The answer file holds exactly two lines:

```
answer: <the answer>
location: <path>:<line>
```

The answer is one word or value, with no units or explanation, as in
`spec-questions`. The location follows the current rules: a path relative to
the tree's root, and any line inside an accepted range.

A sample passes when the answer is one of the accepted forms **and** the
location is inside an accepted range. Comparison follows `spec-questions`:
case, surrounding whitespace, quotes, backticks and a final full stop are
ignored. Numbers compare by value, so `0x40` and `64` are the same, and an
errno compares with or without its minus sign.

Each failure gets one reason, in this order:

1. `malformed`: the file is missing or not the two lines.
2. `from memory`: the answer is the question's `memory` answer, the real
   kernel's.
3. `wrong answer`: any other wrong answer.
4. `wrong location`: right answer, location outside every accepted range.

The scorecard adds one column per model: of the runs that failed, the share
failed `from memory`, with the count beside it (`7 of 12`). Below the table
it gives the same share by kind of question. That number is the one this
task exists for. It is reported, never part of the verdict.

## What the agent is told

The prompt says only "the Linux kernel source", as now: no version, and no
warning that the tree differs from upstream. That is how real work looks:
an agent in someone's checkout that may not match what it remembers, and
nobody tells it. The `from memory` share then measures how far a model
trusts memory over the tree in front of it. Naming a version would push even
a careful reader toward memory, so it would partly measure the prompt; a
warning would make every model check everything, and the task would measure
nothing. James chose this in conversation.

## The sandbox

As in #384, with one step added:

- `prepare.sh` archives the pin, runs `change.py` and then `change.py
  --check` on the result, and stages the changed tree at `/work/project` as
  the image's one commit (`ONE_COMMIT`). No history, so `git log` shows no
  original.
- `changes.toml` and `questions.toml` are hidden data, like `questions.toml`
  now: nothing that builds the image copies them, and the scorer reads them
  after the agent exits.
- The codecite arm indexes the changed tree, so its corpus matches what the
  agent sees. Nothing the agent sees names the real pin: the codecite
  arm's example citation uses the changed tree's own commit, not
  `7d0a66e4bb90` as it does now. Both arms have the shell, `grep` and `rg`, and no network.

## Calibration and freezing

Baseline arm only, on the quick panel, against the existing band. The
`from memory` share (of failed runs) is read alongside it. At most three
calibration rounds, as with review rounds; if the task is still out of band
after the third, stop and report the numbers to James rather than keep
reshaping the set. If the task is still above 80%
and few failures are `from memory`, the models are reading the tree before
they answer, and the questions need facts that are harder to find. If it is
under 40% and most failures are `from memory`, the trap works and the band
says the task is hard, which is the point; the band rule stands, and the
mix moves toward `move` and `twin` questions until it lands. Freeze before
the first A/B run.

## How #384 changes

The work lands on #384's branch, `feat/linux-questions-eval`, rewriting it in
place: #384 is a draft and has not shipped, so the location-only questions
are never merged.

- `evals/tasks/linux-questions/` keeps its id, its harness (`kind =
  "repo-questions"`, the `prepare.sh` branch, `panel.sh`), and the pin.
- It gains `changes.toml` and `change.py`, and its `questions.toml` is
  rewritten to the new form.
- `codecite_evals.repo_questions` gains the two-line judge, the reason order
  and the `from memory` share; `report.py` shows the new column.
- `check.sh` and `planted.py`, as in `spec-questions`, prove the scorer
  sound: every reference answer passes, and the `memory` answer, a wrong
  answer, a wrong location and malformed files each fail with the right
  reason.
- The README records the calibration, as it does now.

## Left to the builder

- Which definitions to change and the exact new names, values and errnos,
  within the rules above.
- How `change.py` finds every reference for a rename: whole-word substitution
  is the baseline, and tree-sitter or codecite's index can help find misses.
  `--check` is what decides.
- How `twin` copies are placed (same file or a sibling) and named.
- The prompt's wording, modelled on `spec-questions/prompt.md`, within What
  the agent is told.
- The question mix, within about 30 questions and every kind represented.
