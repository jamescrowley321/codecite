# Docs four-part rebuild Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Reorganise the README, docs, eval docs and site around problem → how it works → how it compares → how to use it, with every performance report verdict-first.

**Architecture:** Markdown moves and rewrites, plus three Python generators retargeted from `docs/how-it-works.md` to a new `docs/comparison.md` and restructured to emit verdict, summary table, method, then detail. The Docusaurus site picks up new pages through `DOC_SLUGS` and `sidebars.ts`.

**Tech Stack:** Markdown, Python (uv, Click, pytest) in `experiments/*`, Docusaurus 3 in `website/`.

**Spec:** `docs/superpowers/specs/2026-12-18-docs-four-part-rebuild-design.md`

## Global Constraints

- Every number comes from results already committed; no benchmark reruns.
- Losses stay as prominent as wins; no token-savings claim.
- Generated blocks change only through their generator; `<!-- example: x -->` markers move with their block.
- No dangling link in the repository; `npm run build` in `website/` passes (broken links and anchors throw).
- Recall is never pooled into one number across question types.
- One PR per task group, each against `main`, never stacked; conventional titles; provenance section with the ticked accountability box.
- `experiments/search-speed` belongs to the performance session: this plan changes only its `docs` page default and `test_docs.py` path. Tell that session when PR 2 merges.

## Review Focus

- An old site URL or anchor (`/docs/how-it-works#how-it-compares-with-other-tools`, `/docs/reference#search`) must still land on the moved content: PR 2 and PR 4 add the old-anchor redirect and check it in the built site.
- A generator run against a page with the old markers missing must fail with the existing `DocsError`, not write a page: PR 2 keeps `splice`'s marker check and runs each `docs --check`.
- README's generated table must match the comparison page's figures: both come from one function in `side_by_side/docs.py`.
- A frozen spec or plan linking `docs/reference.md#<old-anchor>` must still resolve on GitHub: PR 4 keeps each old heading in `docs/reference.md` as a one-line pointer.
- `scripts/docs-examples` must still find every example marker after moves: each PR runs its check.

---

### PR 1: Spec, plan, problem page and README

**Files:** Create `docs/why.md`; modify `README.md`, `website/docusaurus.config.ts` (`DOC_SLUGS`: `'docs/why.md': '/why'`, plus the `include` list), `website/sidebars.ts`.

- [ ] `docs/why.md`: what goes wrong when an agent greps and reads whole files (misses renamed identifiers, floods context, cites nothing it can check), shown with one real side-by-side transcript excerpt; who codecite is for and isn't (`rg` is still right for literal strings). Under 80 lines.
- [ ] README rewritten per spec, at most ~145 lines (relaxed from ~120 in review): pitch and `search-vfs-read` example, Problem (3 bullets → why.md), How it works (3 bullets → how-it-works.md), How it compares (hand-written table for now with the five tools, split by question type, from the current side-by-side numbers → `docs/how-it-works.md#how-it-compares-with-other-tools`), Get started (install, `codecite index`, `search`, `read`, plugin), Learn more, Contributing, License. "Good to know" content moves to `docs/usage.md` (languages) and the reference (staleness, licensing) in PR 4; until then link to their existing sections.
- [ ] Sidebar: Overview, The problem, How it works, Using codecite, Reference, Specs, Roadmap, Evaluation, Project.
- [ ] Verify: `cd scripts/docs-examples && uv run pytest -q`; `cd website && npm ci && npm run build`.
- [ ] Commit `docs: lead the README with the problem and a split comparison table`, open the PR.

### PR 2: The comparison page

**Files:** Create `docs/comparison.md`; modify `experiments/side-by-side/src/side_by_side/{docs,cli}.py`, `experiments/deltas/src/deltas/{docs,cli}.py`, `experiments/search-speed/src/search_speed/cli.py` (page default only), `experiments/search-speed/tests/test_docs.py` (path only), `docs/how-it-works.md`, `README.md`, website config and sidebar, a site client module for old anchors.

**Interfaces:** `side_by_side.docs.summary(out) -> str` returns the verdict bullets and summary table (Markdown); `section(out)` begins with `summary(out)`. README gets `<!-- side-by-side-summary:begin/end -->`, filled by `side-by-side docs --readme README.md` from a `readme_table(out) -> str` sharing the same figures.

- [ ] Test first (`experiments/side-by-side/tests/test_docs.py`, new): `summary()` on the committed `results/` names the question type where another tool leads (`describe` against `semble`), never prints a pooled recall, and lists `codecite-search`, `rg-l`, `zoekt`, `semble`, `codegraph-query` in the table; `section()` has `## Method` before any `### ` detail table; transcripts are inside `<details>`.
- [ ] Restructure `section()`: verdict, summary table, method list (the machine and versions sentence becomes list items), detailed tables each with a one-line caption, transcripts in `<details>`.
- [ ] Same verdict-first shape for `deltas docs`; retarget all three `--page` defaults to `docs/comparison.md`.
- [ ] Move the three marker blocks and their hand-written intros from how-it-works to comparison.md; leave a two-line pointer in how-it-works. Regenerate with each `docs` command; `docs --check` passes for all three.
- [ ] Old-anchor redirect: a client module mapping `/docs/how-it-works#how-it-compares-with-other-tools`, `#when-the-repository-changes`, `#speed-per-lookup` to `/docs/comparison#…`. Repoint every in-repo link (`grep -rn "how-it-works.md#\(how-it-compares\|when-the-repo\|speed-per\)"`) outside frozen specs and plans.
- [ ] Verify: each experiment's `uv run pytest -q`; site build; docs-examples check.
- [ ] Commit `docs: a verdict-first comparison page generated from the side-by-side results`; open the PR; message the performance session when it merges.

### PR 3: how-it-works trimmed to ideas

- [ ] Each index section becomes: what it is, what it answers, where it stops, one Linux example; tables and lists over paragraphs. Detail that is configuration moves to the reference (linked). Target under 350 lines.
- [ ] Verify links and site build; commit `docs: trim how-it-works to one short section per index`.

### PR 4: Usage and the reference split

- [ ] `docs/usage.md` takes the manifest walk-through and languages from the old README; keeps every heading its tests read (run `cargo test --workspace --locked`).
- [ ] Split `docs/reference.md` into `docs/reference/{manifest,indexing,queries,agents,house-rules,citations,releases}.md`; `docs/reference.md` becomes an index whose old `##`/`###` headings remain as one-line pointers to the new page.
- [ ] `DOC_SLUGS` and sidebar category; old-anchor redirects for `/docs/reference#…`; repoint in-repo links outside frozen docs, including `.github/workflows/release.yml` comments and AGENTS.md.
- [ ] Verify: full CI commands, site build, docs-examples; commit `docs: split the reference into task pages`.

### PR 5: Eval docs split

- [ ] `evals/README.md` becomes the overview (what each benchmark answers, verdict, links); `evals/benchmarks.md` (history, retrieval, describe, comparators, the bench gate) and `evals/agent-eval.md` (A/B eval sections) take the rest, headings unchanged.
- [ ] Repoint "evals/README.md, <Section>" references in AGENTS.md, `ralph/`, `.github/workflows/*.yml` comments by path.
- [ ] Site: slugs `/evals/benchmarks`, `/evals/agent-eval`; build; commit `docs: split the eval docs into an overview and two pages`.

### PR 6: Homepage

- [ ] With the frontend-design skill: mockups to James first, then `website/src/pages/index.tsx` sections follow the four parts, comparison shown visually from the same figures.

### PR 7 (only if James wants it): verdict-first CI summaries

- [ ] `codecite-bench` and the scorecard builders print a verdict line before their tables; full CI.
