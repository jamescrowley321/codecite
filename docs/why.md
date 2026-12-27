# The problem

An AI coding agent finds code the way a person with only `grep` would: it
guesses words, searches, opens whole files and reads until it finds the
place. That goes wrong in three ways.

| What goes wrong | Why |
| --- | --- |
| **It misses the code.** | The question uses different words from the code. `validate token` is not `validateToken`, and "how are prompts assembled" names no identifier at all. |
| **It floods its context.** | A broad grep lists dozens of files, and the agent reads them whole to find a few lines. |
| **It can't show its work.** | When it answers, nothing pins the answer to a file, a line range or a commit, so a reviewer can't check it, and gaps get filled from memory. |

## One question, two tools

A plain-English question about a real repository, with the answer in
`scripts/compose-prompt.cjs`:

> How are the instructions each lens receives assembled from the persona,
> the shared contract and the diff?

With the keywords an agent would pick, `git grep -l` lists 49 files,
starting with `.github/workflows/evals.yml`, `.github/workflows/lint.yml`
and `CHANGELOG.md`, and the answer is not in the first ten. `rg -l` with
the same keywords does better: the answer is 6th of 10 files.

`codecite search` returns ten ranked lines from 8 files, and the answer is
second:

```console
$ codecite search --limit 10 -- blind-peer-review 'How are the instructions each lens receives assembled from the persona, the shared contract and the diff?'
10 results · indexed 2026-12-12T07:31:24Z
blind-peer-review@39e9e62aacec:scripts/run-local.mjs#L25 · variable CONTRACT · const CONTRACT = join(ROOT, "contracts", "shared_review_contract.md");
blind-peer-review@39e9e62aacec:scripts/compose-prompt.cjs#L1-L8 · window · // Compose the prompt a lens agent receives: persona + shared contract + d…
…
```

Each line is a citation the agent can read with `codecite read` and a
reviewer can check. The full transcript, with every tool's output, is on
[How it compares](comparison.md#a-plain-english-question-blind-peer-review-blind-peer-review-d02).

## What codecite is for, and what it isn't

| Use codecite for | Use `rg` for |
| --- | --- |
| "Where is the code that does X?" when you don't know its name | A literal string you know exactly |
| Code and docs ranked together | Every match, unranked |
| An answer pinned to a commit and line range | A one-off scan of a small tree, where `rg` is faster |

It doesn't win everywhere. On plain-English questions Semble finds the
answer more often. Cold on Linux, `codecite search` ties zoekt: its
median is higher (253 ms against 206 ms), but question by question neither
is clearly faster. Cold on a
small repository, `rg` and `git grep` beat it (17 ms and 12 ms against
28 ms).
[How it compares](comparison.md) has the
numbers, losses included.

**Next:** [How it works](how-it-works.md) · [Get started](usage.md)
