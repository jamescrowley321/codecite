# Serena beside codecite Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Tell people how to run Serena next to codecite, and tell an agent that has both which one to use for what.

**Architecture:** Documentation only: one reference page, its entries in the index and the website, and a few lines in the codecite skill. No command, output or index changes.

**Tech Stack:** Markdown, Docusaurus (`website/`), one Rust test over the skill's text.

**Spec:** `docs/superpowers/specs/2027-01-01-serena-design.md`, Part 1.

## Global Constraints

- Describe only what exists. Nothing here mentions a `codecite serena` command.
- Every Serena command and tool name is checked against Serena 2.1.0, run with a throwaway `SERENA_HOME`. Any `serena` command, `--help` included, creates that folder.
- Serena is GPL-3.0-or-later: link to it, copy none of its text or code.
- `SKILL.md` stays within 70 lines, and its `definition`/`search` step under "Call order" is left alone: another change edits it.
- Without Serena, the skill gives the same advice as before.

## Review Focus

- **Serena's default interface.** 2.1 starts in REPL mode, so Claude Code sees `serena_repl` and no `find_symbol`. The page and the skill name both forms; the skill test pins both names.
- **Line numbers.** Serena counts from 0 and a citation from 1. Both texts say so; the skill test pins it.
- **An implementations lookup in Python.** Pyright has none. The page says some languages lack it.
- **References that leave files out.** The page says what decides which files count.

---

### Task 1: The skill

**Files:**
- Modify: `plugins/codecite/skills/codecite/SKILL.md`
- Test: `crates/codecite/tests/plugin.rs`

- [ ] **Step 1: Write the failing test**

```rust
#[test]
fn skill_says_when_to_use_serena() {
    let s = text("plugins/codecite/skills/codecite/SKILL.md");
    assert!(s.contains("If Serena's tools are present (`serena_repl`, or `find_symbol`"), "{s}");
    assert!(s.contains("Serena counts lines from 0"), "{s}");
}
```

- [ ] **Step 2:** `cargo test -p codecite --test plugin --locked`. Expected: the new test fails.
- [ ] **Step 3:** Add one paragraph to "When it beats grep": Serena for exact definitions, references and implementations in code being edited; codecite to search by topic, for docs and rules, and to cite. Make room by tightening the introduction, the `grep` paragraph, "Reading results" and "Which corpus", keeping every fact.
- [ ] **Step 4:** Run the same command. Expected: every test passes, `skill_is_short_and_named` (70 lines) included.

### Task 2: The page

**Files:**
- Create: `docs/reference/serena.md`
- Modify: `docs/reference.md` (one table row), `website/docusaurus.config.ts` (`DOC_SLUGS`), `website/sidebars.ts` (`referenceItems`), `docs/design.md` (the "Language servers" decision row)

- [ ] **Step 1:** Write the page: what each tool is for, install, connect to Claude Code with `serena setup claude-code`, the two interfaces, the which-tool table, limits.
- [ ] **Step 2:** Before adding the website entries, run `npm run build` in `website/`. Expected: it fails naming `docs/reference/serena`.
- [ ] **Step 3:** Add the entries. Run `npm test` and `npm run build`. Expected: both pass.
- [ ] **Step 4:** Run `cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings` and `cargo test --workspace --locked`, one at a time.
- [ ] **Step 5:** Commit as `docs(serena): ...`.
