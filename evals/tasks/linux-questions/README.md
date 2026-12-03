# linux-questions

Where is the code that does X, in the Linux kernel at
`7d0a66e4bb9081d75c82ec4957c50034cb0ea449` (6.18), the pin the retrieval
benchmark uses (#255, `experiments/retrieval-generalization/`). One question
per sample; the agent writes `location: <path>:<line>` to `/work/answer.txt`,
and a line anywhere inside the labelled definition passes (`score.py`).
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
  question from its comment and body without naming it.

A label's range starts at the comment attached above the definition, where
codecite's chunk starts, so a codecite citation's start line scores; `def`
is the line naming it. The set check refuses a question that has every word
of the definition's name, or the file's name when it is distinctive (it has
a digit, `_` or `-`, or six letters or more). No codecite or
  CodeGraph output was looked at.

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

`drivers/` holds 14 of the 30; the set check allows at most half in one
top-level directory.

## Checks

- `check.sh` (CI's `eval-task`): `score.py` passes every reference location
  and fails a wrong file, a line past the definition, a missing file and
  malformed output. Needs no Linux checkout.
- `LINUX_REPO=~/repos/linux uv run --locked python -m codecite_evals.repo_questions`:
  the set is well-formed, no question gives its answer away, and at the pin
  every label's `def` line names the definition, its `start` takes in the
  comment attached above, and its `end` is inside the file.
