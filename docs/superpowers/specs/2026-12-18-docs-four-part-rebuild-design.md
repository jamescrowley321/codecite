# Docs rebuilt around four parts

## Why

The README is crowded, the docs are walls of text (`docs/reference.md` is
1,587 lines, `docs/how-it-works.md` 912, `evals/README.md` 789), and the
performance reports are hard to read: generated tables of ten tools by six
columns, long caveat sentences, and no up-front verdict. The site renders
those same files, so it inherits every problem.

James wants the docs to answer four things, in this order:

1. **The problem**: what goes wrong without codecite.
2. **How we solve it**: what codecite does about it.
3. **How we compare**: against the other tools, losses included.
4. **How to use it**: getting started, then the details.

## Goals

- A reader landing on the README or the site gets all four parts on one
  screen each, with a link to go deeper.
- Every performance report leads with a verdict (where codecite wins, where
  it loses, how fast) before any table.
- No page is a wall: short sections, lists and tables over paragraphs, one
  idea per section.
- The site's sidebar follows the four parts; its homepage is redesigned
  last.

## Non-goals

- New measurements. Every number comes from results already committed;
  rerunning benchmarks is out of scope.
- Changing what codecite does. Where the code and a doc disagree, the doc is
  fixed (AGENTS.md), but no behaviour changes.
- `docs/design.md`, `docs/roadmap.md` and `docs/specs.md` keep their roles;
  they get formatting passes only if they fall in a touched section.

## Anti-goals

- **Losing honesty.** The current docs state losses (Semble on plain-English
  questions, `rg` on cold full-text and small repositories). The verdicts
  keep them, at the same prominence as the wins.
- **Losing detail.** Nothing is deleted: detail moves to a page lower in the
  order, or to `experiments/<topic>/`, and stays linked.
- **A token-savings claim.** The docs describe bounded output and precision,
  never fewer agent tokens.
- **Hand-editing generated blocks.** Tables between `<!-- x:begin -->` and
  `<!-- x:end -->` markers change only by changing their generator.

## Constraints

- The site renders the repository's Markdown in place (`website/`); pages
  are listed in `DOC_SLUGS` in `website/docusaurus.config.ts` and
  `website/sidebars.ts`. Broken links and anchors fail the build.
- Three generators splice into `docs/how-it-works.md` by marker:
  `side-by-side docs`, `deltas docs` and `search-speed docs`
  (`experiments/*/src/*/docs.py`). `experiments/search-speed/tests/test_docs.py`
  reads that page.
- `scripts/docs-examples/` regenerates the `<!-- example: x -->` console
  blocks; moving a block keeps its marker.
- `docs/usage.md` is read by tests, so a PR touching it runs full CI.
- External links into `docs/how-it-works.md#...` and `docs/reference.md#...`
  exist (README, release notes, AGENTS.md, workflow comments). A moved
  section leaves no dangling link in the repository; old site URLs that
  disappear get a redirect page, as `website/static/evals/index.html` does
  today.

## Approaches

- **A. Rebuild around the four parts** (picked). New problem page, a
  standalone comparison page with a verdict first, how-it-works trimmed to
  ideas, reference split into task pages, README as a one-screen summary of
  the four parts, site sidebar in that order, homepage last.
- **B. Reformat in place.** Same files, tighter prose, more tables. Least
  churn, but the docs still don't tell the four-part story.
- **C. A plus a homepage built around a visual comparison.** Folded into A
  as its last PR.

James picked A with the homepage last.

## The new layout

| Part | File | Site URL | What it holds |
| --- | --- | --- | --- |
| Overview | `README.md` | `/docs` | One screen per part, each linking to its page |
| 1. The problem | `docs/why.md` (new) | `/docs/why` | What an agent with grep does wrong, shown with one real example; who codecite is for and isn't |
| 2. How we solve it | `docs/how-it-works.md` | `/docs/how-it-works` | The pipeline diagram and one short section per index: what it is, what it answers, where it stops. Linux numbers stay as examples |
| 3. How we compare | `docs/comparison.md` (new) | `/docs/comparison` | Verdict, one chart-like summary table, then the generated side-by-side, deltas and search-speed blocks moved here from how-it-works |
| 4. How to use it | `docs/usage.md` | `/docs/usage` | Install, quick start, the daily commands, connecting an agent |
| Reference | `docs/reference.md` (index) + `docs/reference/*.md` | `/docs/reference`, `/docs/reference/...` | One page per area: `manifest`, `indexing`, `queries`, `agents`, `house-rules`, `citations`, `releases`. `docs/reference.md` stays as a short index listing them, with the old section headings kept as one-line pointers, so the frozen specs and plans that link it still land somewhere useful (builder's call) |
| Specs, Roadmap, Evaluation, Design | unchanged files | unchanged URLs | Under a "Project" sidebar group |

### README

At most about 145 lines (first set at 120; relaxed in review, because the
comparison table, its losses and the pointers to the old "Good to know"
topics don't fit in 120):

1. One-line pitch and the `vfs_read` console example (kept).
2. **The problem**, three bullets.
3. **How it works**, three bullets and the citation format.
4. **How it compares**: a five-row table (`codecite search`, `rg -l`,
   zoekt, Semble, `codegraph query`) with recall@10 split by question type
   (change questions from PR titles and issues, symbol lookups, plain
   English) and warm p50 on the small repositories and on Linux; one
   sentence on where it loses, link to the comparison page. Recall is never
   pooled into one number: pooled, Semble edges ahead, and the split shows
   where each tool is strong (builder's call, James to confirm). This table is generated from the same results as
   the comparison page, behind its own marker, so it can't drift.
5. **Get started**: install, then the no-manifest path (`codecite index`,
   `search`, `read`), then the plugin. The manifest walk-through moves to
   the usage guide.
6. Links, contributing, license.

"Good to know" is dropped from the README: languages move to usage,
staleness and licensing to the reference.

### The comparison page

Order, top to bottom:

1. **Verdict**, five bullets at most: where codecite finds more, where it
   loses and to whom, speed against `rg`, what it costs to index a large
   repository. Generated, because every figure in it is.
2. **Summary table**: one row per tool, recall@10 by question type (never
   pooled), warm p50 on small repositories and on Linux, first index on
   Linux. `codecite def` and `codegraph explore` appear in the detailed
   tables only. Generated.
3. **Method**, a short list: questions, scoring, machine, how to rerun.
   The machine and version sentence moves from the top of the block to
   here, as a list.
4. The detailed tables (by repository size, by question set, failures),
   each under its own heading with a one-line "what this shows" caption.
5. Worked examples (the three transcripts) behind `<details>` blocks, so
   they don't push the rest down.
6. Change handling (deltas) and speed per lookup (search-speed), same
   treatment: verdict line, table, method, detail.

The three generators get `--page docs/comparison.md` as their default and
emit this structure: verdict and caption lines first, tables after,
method as a list. Their tests move with them.

### CI and eval reports

The bench job's step summary (`codecite-bench`, history and describe
scorecards) and `evals/README.md` get the same rule: a verdict line first
(passed, or which queries flipped and why it fails), the tables after.
`evals/README.md` is split like the reference, under `evals/` (builder's
call): `evals/README.md` stays as the overview (what each benchmark answers,
its current verdict, links); `evals/benchmarks.md` takes the history,
retrieval and describe benchmarks, comparators and the bench gate;
`evals/agent-eval.md` takes the A/B eval (tasks, gate run, spend limits,
arms, scorecard, running locally, calibration, how a sample runs). Section
headings keep their names, so references like "evals/README.md, The bench
gate" are rewritten by path only.

### The site

- Sidebar: Overview, The problem, How it works, How it compares, Using
  codecite, Reference (category), then the Project group.
- `DOC_SLUGS` gains the new pages; split pages are added by directory.
- Old anchors that move (`/docs/how-it-works#how-it-compares-with-other-tools`,
  `/docs/reference#...`) keep working: a small client-side redirect in the
  site maps the old hash to the new page.
- The homepage redesign comes last, with the frontend-design skill: the
  four parts as its sections, the comparison as a visual, and mockups shown
  to James before it is built.

## Delivery

One PR each, in this order, each against `main` and buildable on its own:

1. This spec, the new `docs/why.md`, and the README rewrite (comparison
   table hand-linked until PR 2 generates it).
2. The comparison page: generators retargeted and restructured, blocks
   moved out of how-it-works, README table generated, redirects.
3. how-it-works trimmed to ideas.
4. Usage guide absorbs the quick start; reference split into task pages.
5. `evals/README.md` split.
6. Homepage redesign. Site sidebar and slugs fold into the PRs above as
   each page lands.
7. Bench and scorecard step summaries lead with a verdict (a code change to
   `codecite-bench` and the scorecard builders, full CI). Separate, last,
   and only if James wants the CI output in scope.

## Left to the builder

- Exact wording, and which example best shows the problem in `why.md`.
- How the verdict sentences are templated in each generator.
- Whether the old-anchor redirect is a remark plugin, a client module or a
  static page.
- The reference split's page boundaries, within the list above.
