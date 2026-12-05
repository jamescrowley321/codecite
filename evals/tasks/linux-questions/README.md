# linux-questions

Where is the code that does X, in the Linux kernel at
`7d0a66e4bb9081d75c82ec4957c50034cb0ea449` (6.18), the pin the retrieval
benchmark uses (#255, `experiments/retrieval-generalization/`). One question
per sample; the agent writes `location: <path>:<line>` to `/work/answer.txt`,
and a line anywhere inside the labelled definition passes (`codecite_evals.repo_questions`).
Design: `docs/superpowers/specs/2026-12-03-linux-questions-design.md` (#378).

## The questions

`questions.toml` holds 30:

- 6 kept from the retrieval benchmark's 7 Linux cases that aren't plain
  exact-name lookups (`behaviour`, `path`, `term`), each rewritten as an agent
  asks. `linux-f255-linux-path-filter-3` is left out: its query is the name
  `vfs_read` itself, with a path filter, so it is an exact-name lookup.
  `preadv2` accepts both its native and its compat definition.
- 24 drawn from source alone: `sample.py --n 60 --seed 378` over the pinned
  tree (`draws.json`), taken in draw order until the set reached 30. A
  person read each definition at the pin, set its last line, and wrote the
  question from its comment and body without naming it. No codecite or
  CodeGraph output was looked at.

The texts were rewritten after the first calibration, on the baseline arm,
passed 119 of 120 samples (PR #384). Each first-draft question carried the
term to grep for: a driver, vendor, chip, register, struct or subsystem name
taken from the definition's own file, so a model searched once and landed in
the right directory. Each question now describes only what the code does,
with no identifier, proper noun or distinctive literal from the source, and
enough behaviour to pick out its one definition. Labels, ids and sources are
unchanged, and again no codecite or CodeGraph output was looked at.

A label's range starts at the comment attached above the definition, where
codecite's chunk starts, so a codecite citation's first line scores; `def`
is the line naming it.

Draws left out, before the set reached 30 (draws 38 and on were not reached):

| Draw | Name | Why |
| --- | --- | --- |
| 2 | `gcc_sa8775p_init` | a 4-line initcall wrapper |
| 7 | `hfi1_dbg_ibdev_exit` | defined twice (`defs` 2) |
| 10 | `tegra_ivc_init` | defined twice |
| 11 | `max9271_device` | 3 lines |
| 13 | `cpu_max_all_fans` | defined three times |
| 18 | `skl_int3472_get_sensor_adev_and_name` | defined twice |
| 19 | `raid6_neon2_xor_syndrome_real` | a 2-line prototype |
| 20 | `_static_cpu_has` | defined twice |
| 23 | `ia_css_tnr_config` | defined three times |
| 26 | `vidioc_s_modulator` | defined three times |
| 28 | `intel_pxp_runtime_suspend` | defined twice |
| 33 | `exynos7870_cmu_init` | a 4-line initcall wrapper |
| 34 | `encode_cookie` | defined twice |
| 36 | `pinctrl_utils_add_map_mux` | defined twice |

`drivers/` holds 14 of the 30.

## Checks

`LINUX_REPO=~/repos/linux uv run --locked python -m codecite_evals.repo_questions`
checks every label against the tree at the pin: the file exists, the `def`
line names the definition, and the range takes in the comment above it and
ends inside the file. `tests/test_linux_questions.py` covers the scorer.

## The image

`prepare.sh linux-questions` stages the pinned tree in about 5 s, and
`docker compose -f inspect/compose.yaml build` takes about 8 minutes from a
cold cache. The sandbox image is 8.1 GB: the one-commit tree, packed by
`git gc`, plus the toolchain every task's image carries. The export commit
runs with `gc.auto=0`, because committing ~90k files otherwise starts git's
background gc, and the explicit `git gc` after it then fails with "gc is
already running".
