# Measuring codecite by spec audits of a real library

Issue #509. A design only: the harness and the pilot of five sections follow in a plan under
the same issue.

## Problem

The real-work question set (#498) scores "find a conformance gap" as the rank of the first
file a known fix touched. That measures finding a file for a bug someone already described.
It does not measure spotting a rule the code fails to honour, and #498 leaves that out by
name: "the answer is a proof of absence, which no commit labels".

Three rounds of trial audits of identity-model's `release/v5` branch did exactly that job
with codecite as the lookup tool. They were useful, and they cannot be scored: one arm, no
known answers, every finding read by a person. This design turns the audit into a
measurement that runs in 30 minutes and needs a person for a small sample only.

## Decisions for James

Each has a recommended pick. The reasoning is in the section named.

1. **How an audit is scored.** Recommended: all three parts: seeded gaps for recall, a
   runnable reproduction for false alarms, a judged sample of 20 findings per batch for the
   rest. Seeds alone say nothing about false alarms; a sample alone is too small to compare
   arms. (Scoring)
2. **Where seeds come from.** Recommended: reverse the fix on the pinned tree, by `git apply
   -R` where it applies and by hand from the fix commit where it does not; no checkout of the
   fix's parent. One pin keeps every audit on the same tree, so findings compare across
   runs. (Seeded gaps)
3. **What the agent's tree holds.** Recommended: one language's source, the specs as text
   under `spec-text/`, and nothing else: none of the library's tests, its own `spec/`
   directory (capability matrix, contract files, vectors), docs or changelogs, no `.git`, no
   network.
   Tests, vectors and the contract files name the answers. The cost is that the agent can no
   longer say "the project already knows this". (Keeping the answer out of reach)
4. **Who writes the rule list.** Recommended: frozen per section in the worklist and given to
   both arms; an agent may add rows. In the trials three agents turned one section into 27,
   31 and 25 rows, which cannot be diffed. The cost: `codecite requirements` is no longer
   what produces the list. (The verdict table)
   - **Proposed amendment, from the coordinator:** keep the frozen list for scoring, and at
     prep also record what `codecite requirements` returns for each section and diff it
     against the frozen list: rules it misses, rules it splits or merges, rows it adds. The
     diff is reported and never scored, so the benchmark still exercises that command.
     (The verdict table)
5. **Two arms on every audit.** Recommended: yes, codecite plus `rg` and file reads against
   `rg` and file reads alone. No trial had a second arm, so nothing yet says codecite
   helped. (The two arms)
6. **Model.** Recommended: Claude Code on Sonnet alone for the pilot. Three models triple
   the batch; the panel can widen once the scoring is proven. (Budget)
7. **The pilot's five sections.** Recommended: ID Token Validation, JWT Validation, JWKS,
   Client Credentials, Token Exchange: the rows whose history has fixes in Go and Rust as
   well as Python. Discovery and PKCE, which the trials covered, come after. (The worklist)
8. **Repeats.** Recommended: two in the pilot, as two batches, to measure how often the same
   arm catches the same seed twice. The repeat count for later runs is set from that
   number. (Threats)
9. **Who judges the sample.** Recommended: James, with the arm hidden, 20 findings per
   batch. Each comes with its rule, its input and a reproduction that ran, so a judgment is
   a minute or two. A model judge can be scored against those labels later. (Scoring)
10. **Where it lives.** Recommended: `experiments/spec-audit/`, run by hand, never in CI,
    never a gate, agents in the agent eval's sandbox. (Where results live)
11. **Sandboxes at once.** Recommended: 10, which is what keeps a 30-audit batch inside 30
    minutes at the cap. (Budget)

## What the trials showed

Seven reports: PKCE (RFC 7636 §4 and §7, three languages in one audit), and ID Token
validation (OIDC Core §3.1.3.7) and discovery (OIDC Discovery §3 to §4.3, RFC 8414 §3) once
per language.

| | Range over the seven reports |
| --- | --- |
| Wall time | 3 to 7 minutes each |
| Rule rows | 12 to 36 |
| Findings | 5 to 11, most with an input that was run |
| codecite calls | 12 to 45; every audit also fell back to `rg`, `sed` or a whole-file read |

- **They found real gaps.** Twelve issues were filed on the library from them (#1336, #1337,
  #1345 to #1349, #1359 to #1363 on identity-model), for example a `max_age` check that
  passes an `auth_time` in the future in all three languages.
- **They found codecite bugs no benchmark had shown.** Thirteen codecite issues: #506, #507,
  #511, #513, #514, #525 to #528, #533 to #535, #539. One example, from the PKCE report:
  "`codecite read identity-now "RFC 7636 §4.5"` prints only the first line of the heading",
  the section that holds the client's `code_verifier` rule.
- **They cannot be compared with anything.** Every audit used codecite, so there is no time
  or catch count to set its numbers against.
- **The tables do not line up.** Each agent split the section into its own rows.
- **The agents shared a scratch root** and one reports directory, and could query the
  library's issue tracker. Fine for a trial; not for a score.

## Design

### One audit

One audit is one worklist section, one language, one arm, one repeat. The agent gets the
rule list, the tree and a prompt, and hands in:

- a verdict for every rule, with `path:line` evidence;
- its findings, each with the exact input and a reproduction;
- a log of where its search tools helped and where they got in the way;

and nothing is filed anywhere. The trial instructions carry over, less the step that checks
the tracker and the contract files.

### The worklist

From the library's `spec/capabilities.md`, whose table maps each capability to its spec and
gives a status per language. It has 26 rows. A row qualifies when its spec is a document in
the corpus and at least two languages have code.

| Rows | Count |
| --- | ---: |
| Qualify | 11 |
| Only Python has code | 12 |
| No language has code | 2 |
| The "spec" is an issue of the library, not a document | 1 |

The 11: OIDC Discovery, JWKS, JWT Validation, ID Token Validation, Client Credentials,
Authorization Code + PKCE, UserInfo, Token Introspection, Token Revocation, Token Exchange,
DPoP. All 11 have code in three languages and a shared vectors file, so "at least two"
changes nothing today.

- Some rows cite a whole RFC. The worklist file names the client-side sections for each row
  and holds the frozen rule list: 12 to 36 rules per row, going by the trials.
- The full worklist is 11 rows by 3 languages: 33 audits per arm per repeat.
- The pilot's five are chosen by seeds (decision 7), not by tier.

### The two arms

| | Baseline | codecite |
| --- | --- | --- |
| Tools | `rg`, file reads, a shell | The same, plus the `codecite` CLI and a corpus of this tree and the specs |
| Specs | Text files under `spec-text/` in the tree | The same files, and indexed |
| Prompt | The audit instructions | The same, plus the tool paragraph: the agent snippet from `docs/usage.md` |
| Model, tree, seeds, time limit | Same | Same |

An audit in the codecite arm that never calls codecite is `not measured`, as in the agent
eval. Its whole pair is dropped from every comparison, the baseline side included, and the
summary lists the dropped pairs.

Compared per arm, paired by section, language and repeat:

- seeds caught, of seeds planted;
- findings whose reproduction ran;
- false alarms: findings whose reproduction did not show what they claim;
- wall time and tool calls.

Tokens are reported and never decide, the repository's standing rule.

Against running two arms: it doubles the batch. For it: without the second arm the only
output is a list of codecite bugs, which the trials already give for free.

### Scoring

**Seeded gaps (recall).** A seed is a conformance bug the library fixed, put back.

- The fix commit is reversed on the pinned tree: all of it, tests and comments included, so
  nothing in the tree describes the check that is now missing.
- A seed is admitted only when the fix's own test, kept outside the agent's tree, fails on
  the seeded tree and passes at the pin. That check is mechanical and proves the gap is
  live.
- Up to three seeds per tree, each in the section under audit.
- Each seed records the frozen rule, or rules, its fix enforces.
- The agent is never told a tree is seeded, or how many seeds it holds.
- A tree with no admitted seed is still audited. It is reported for live findings and false
  alarms only, adds nothing to recall and forms no pair for the sign test (Seeded gaps, below).

**Reproduction (false alarms).** A finding counts only with `repro/<finding>/run.sh`, which
runs offline and finishes in 60 seconds. A run has three outcomes:

| Exit | Outcome |
| --- | --- |
| 0 | The gap shows |
| 1 | The gap does not show |
| Anything else, a timeout, or a build that fails | An error |

The harness, after the agent exits, runs the script on the audited tree and on the pin:

| On the audited tree | On the pin | The finding is |
| --- | --- | --- |
| Shows | Does not show | A seed candidate (below) |
| Shows | Shows | A gap live at the pin: goes to the sample |
| Does not show | | A false alarm |
| Error on either tree | | A reproduction error: counted apart per arm, never a seed caught and never a false alarm |
| No reproduction | | Read only: counted apart, scores nothing |

A seed candidate becomes a seed caught in two steps:

- **Which seed.** The script runs on each one-seed tree. The seed is the one whose tree
  shows the gap. A script that shows on several one-seed trees, or on none, goes to the
  sample. A finding is credited with at most one seed, and a seed counts once per audit
  however many findings catch it.
- **The rule must match.** The finding's cited rules must include one of the seed's rules,
  or a rule in the same spec section. Reversing a fix can change behaviour beyond the one
  check, so a finding that differs between the trees but cites another rule is not a catch:
  it goes to the sample.

**Where the scripts run.** A model wrote each script after reading source and spec text it
does not control, so no script and no admission test runs on the operator's machine or
inside the harness's own environment. Each run gets a fresh throwaway sandbox, built from
the audit image:

- no network at all;
- no host credentials, keys or environment;
- no harness state mounted: no seed ids, no results, no fix tests of other seeds, no `.git`;
- the tree mounted read-only, with a scratch directory that is thrown away;
- CPU and memory limits, and a hard 60 s kill.

The harness reads back only the exit status. The plan includes a test that hostile scripts
fail: one that reaches for the network, one that reads outside its mount, one that writes
to the tree, one that never exits.

Against the reproduction rule: some rules are proofs of absence. The PKCE report says of the
no-downgrade rule, "an absence claim from reading and grep, not a reproduction". Those stay
read only. Most trial findings did come with an input that ran, including missing features
(a token with a wrong `acr` is accepted), so the rule costs little.

**The judged sample.** A reproduction can show behaviour that breaks no rule. So 20 findings
per batch, drawn evenly from both arms out of the "live at the pin" row, are judged with the
arm hidden: a breach of the cited rule, or not. That gives each arm a rate of reproduced
findings that are not breaches.

A second known-answer list exists: the twelve issues the trials filed are gaps live at the
pin. Catching them is reported apart and never pooled with seeds, because agents using
codecite found them.

**Calling a difference.** The unit is the seed, paired across arms. The test is the exact
sign test over seeds one arm caught and the other missed, as the bench gate and #498 use.
Five of five one way is the least that reaches p < 0.05 one-sided.

Repeats run on the same seeded trees, so a seed's two repeats are not independent pairs and
are never pooled. Each repeat is tested on its own, and the summary shows both. A seed
enters a repeat's test once. The pilot reports its numbers and calls nothing unless one
repeat clears the test and the other points the same way.

### Seeded gaps: how many exist

Counted on `release/v5` at `b64cef15`, read-only, from the day Go and Rust arrived
(2026-08-20).

| Fix commits (subject starts `fix`, no merges) | Count |
| --- | ---: |
| All | 268 |
| Change library source | 224 |
| And change a test or shared vector in the same commit | 198 |
| And change at most 5 source files | 176 |
| Of those, cite a spec in the subject or body | 92 |
| Of the 176, source changes reverse cleanly at the pin (`git apply -R --check`) | 33 |

- **By language**, of the 176: Python 133, Go 27, Rust 19. That sums to 179: one commit
  touches all three languages and one touches Go and Rust, so 174 touch one language. Of
  the 33 that reverse cleanly: Python 21, Go 10, Rust 2.
- **By capability**, of the 176, sorted by words in the subject and paths, so rough: ID
  Token 30, JWT validation 23, discovery 18, DPoP 15, JWKS 11, Authorization Code + PKCE 8,
  introspection 7, UserInfo 6, client credentials 4, token exchange 3, other 51 (the web
  framework package, the FAPI validators, caches).
- **The tracker:** 250 closed issues, 236 closed as completed; 77 of those are titled as a
  fix or labelled `bug`; 9 of the 77 name a spec in the title. The commits are the better
  source: most fixes cite their spec in the commit, not in an issue.

Examples:

- `fix(go)!: reject untrusted additional ID Token audiences`, with a Rust commit of the same
  title: one bug, two languages.
- `fix(py)!`, `fix(go)!` and `fix(rust)!`: refuse a client credentials grant without a
  client secret (RFC 6749 §4.4). All three reverse cleanly at the pin.
- `fix(go)!: never verify signatures with use=enc keys` (RFC 7517 §4.2).
- `fix(go): compare the exact UserInfo sub key, not a case-folded field`. Reverses cleanly.
- `fix(py)!: require exp and iat on access tokens (RFC 9068 §2.2)`.

What the counts say:

- Python has seeds to spare. Go and Rust have few, and most no longer reverse by `git apply`
  because later commits moved the code. Those are reversed by hand from the fix commit; the
  admission check above is what makes a hand reversal trustworthy.
- Checking out the fix's parent works for all 176 but gives every seed its own tree, its own
  index and one seed per audit, and no two audits see the same code. Recommended against.
- A pilot of 15 trees needs 15 to 45 seeds. The five recommended sections are the ones where
  Go and Rust history has them.

Candidates for the pilot's five sections, out of the 176, with those that reverse cleanly at
the pin in parentheses. The split is by words in the subject and paths, so a commit can sit
in a neighbouring row: several key-selection fixes land under JWT validation, not JWKS.

| Section | Python | Go | Rust |
| --- | ---: | ---: | ---: |
| ID Token Validation | 13 (2) | 8 (1) | 9 (1) |
| JWT Validation | 13 (0) | 5 (3) | 5 (0) |
| JWKS | 8 (0) | 4 (1) | 1 (0) |
| Client Credentials | 2 (1) | 1 (1) | 1 (1) |
| Token Exchange | 1 (1) | 1 (0) | 1 (0) |

The next rows by supply: Discovery 14 (1), 4 (2), 1 (0); Authorization Code + PKCE 6 (2),
2 (1), 0; UserInfo 4 (1), 2 (1), 0. Introspection and DPoP have almost none outside Python,
and Token Revocation has none.

What follows for the pilot:

- Every one of the 15 trees has at least one candidate, but Client Credentials and Token
  Exchange have one or two per language, and a candidate is not a seed until it passes the
  admission check and the leak check.
- A tree whose candidates all fail runs with no seed, as said under Scoring. Its recall has
  no denominator and is shown as "no seed", never as 0.
- A section with fewer than two seeded languages after prep is swapped for the next row by
  supply, Discovery first, before the batch runs. The swap is recorded in the summary.
- With the two thin sections the pilot may hold under 20 seeds. Five seeds caught by one
  arm alone is the least the sign test can call, so the pilot may end with numbers and no
  call.

### Keeping the answer out of reach

The fix, its issue and its test all name the answer. So:

- **No network.** The sandbox reaches the model and nothing else: no tracker, no `gh`, no
  package index. Reproductions build from dependencies already in the image.
- **No history.** The tree is an export of the seeded commit with no `.git`.
- **No tests, vectors, contract files, capability matrix, docs or changelogs.** Each records
  fixed behaviour or known gaps. Both arms lose them alike.
- **A leak check at prep.** The seeded tree is searched for the fix's issue number and for
  the error names the fix added; a hit drops the seed.
- **One sandbox per audit.** No shared scratch directory, no sight of another audit's
  report or of the other arm.
- **Seed ids stay with the harness.** They reach the results only after the agent exits,
  and never reach a sandbox that replays a reproduction.
- **Two directories with distinct names.** The library's own `spec/` is removed. The spec
  documents are added as text under `spec-text/`.

### The verdict table

One JSON line per rule per audit, in `verdicts.jsonl`, so two runs diff with a plain join.

| Field | Holds |
| --- | --- |
| `section` | The worklist row's id, such as `id-token-validation` |
| `rule` | The frozen rule's id: document, section and ordinal, such as `oidc-core-3.1.3.7#3`. A row the agent adds takes `added:<document>-<section>#<n>`, numbered within the audit, such as `added:rfc7519-4.1.4#1` |
| `citation` | The rule's citation as codecite writes it |
| `language` | `py`, `go` or `rust` |
| `arm`, `repeat`, `run` | `baseline` or `codecite`; the repeat number; the batch's id |
| `verdict` | `met`, `not_met`, `partly`, `not_applicable` or `cant_tell` |
| `evidence` | A list of `path:line` or `path:line-line`, relative to the tree |
| `finding` | The finding's id, or null |
| `added` | True for a row the agent added to the frozen list; its `rule` then starts `added:` |

The key is `section`, `rule`, `language`, `arm`, `repeat`. A diff of two runs is the rows
whose `verdict` differs.

- **Duplicate keys are refused.** A file with two rows for one key is not scored until it
  has one.
- **Added rows are reported apart.** Their ids are the agent's own and mean nothing in
  another audit, so they are left out of the join and of every verdict count, and listed
  per audit by citation. The `added:` prefix keeps them from colliding with a frozen id.

Two more files per batch:

- `findings.jsonl`: id, section, language, arm, repeat, rules, one-line summary, input,
  reproduction path, evidence, confidence, and the harness's outcome (`seed:<id>`, `live`,
  `false_alarm`, `repro_error`, `read_only`) with the judgment when sampled.
- `runs.jsonl`: one line per audit: model, arm, pin, codecite version, wall seconds, tool
  calls by tool, codecite calls by command, tokens, whether it hit the time limit.

The agent writes the table as JSON. The tool log stays prose, in the audit's report. What
the harness does with a faulty file:

| Fault | The harness |
| --- | --- |
| A verdict outside the five, or a duplicate key | Refuses the file |
| A frozen rule missing, in an audit that finished in time | Refuses the file |
| A frozen rule missing, in an audit that ran over time | Fills the row as `cant_tell` with no evidence and marks it `filled`, so a slow audit is scored on what it left, in either arm |

**`codecite requirements` against the frozen list** (the amendment under decision 4). At
prep, once per section, the harness runs `codecite requirements` on the section's citations
and writes `requirements-diff.json`: frozen rules the command does not list, rules it
splits or merges, and rows it lists that the frozen list lacks. No agent takes part, both
arms still get the frozen list, and the diff scores nothing. It is reported per section
and diffed between codecite versions.

### Budget

- **One audit:** at most 10 minutes, the agent eval's own 600 s limit. Past it, what the
  agent left is scored, missing rules filled as `cant_tell` (The verdict table), and the
  audit is marked as over time.
- **One batch:** at most 30 minutes of wall clock.

The pilot, one repeat:

- 5 sections × 3 languages × 2 arms = 30 audits.
- At the cap: 30 × 10 = 300 audit-minutes. With 10 sandboxes at once that is 3 waves of 10
  minutes: 30 minutes.
- Expected, from the trials' 3 to 7 minutes: about 150 audit-minutes, so about 15 minutes.
- Two repeats are two batches: at most 60 minutes, on one day or two.

Limits that bear on it:

- The machine runs 14 sandboxes by default, one Docker network each
  (`evals/agent-eval.md`, Concurrency). Where a sandbox takes two networks the limit is 7;
  then a batch is 3 sections (18 audits) or the plan gives the sandbox one network.
- Past what the CPUs carry, audits wait on one another and the wait counts in their time.
  Both arms run in the same batch, interleaved, so the load falls on both alike.
- Building the trees, the indexes and the image, checking seeds, and replaying
  reproductions sit outside the 30 minutes. The plan times each and caps the replay at 15
  minutes.
- The full worklist is 66 audits per repeat: three batches.

### Where results live

`experiments/spec-audit/`, laid out like the other experiments:

- `README.md`: what it measures, how to run it, the latest summary.
- `worklist.json`: the 11 rows, their sections and the frozen rule lists.
- `requirements-diff.json`: what `codecite requirements` returns against the frozen lists.
- `seeds/`: per seed, the fix commit, the rules it enforces, the reversing patch and the
  test that admits it.
- `prompt.md` and the tool paragraph.
- A `uv` project with Click commands for prep, run and score.
- `results/<run>/`: `verdicts.jsonl`, `findings.jsonl`, `runs.jsonl`, each audit's report
  and reproductions, the judged sample, and `summary.md`.

Every report is committed, the losing ones too. Codecite problems from the tool logs become
issues by hand, as the trials' did.

## How it relates to the other measurements

It sits beside them and replaces none.

| Measurement | What it asks | Relation |
| --- | --- | --- |
| Retrieval and history benchmarks | Does codecite rank a labelled answer, the same on every run? | Unchanged; they stay the gate. An audit where the codecite arm fell back to `rg` to find a rule's code is a candidate retrieval query |
| Real-work questions (#498) | Per job, does each tool's query return the labelled lines? No model | Complementary. #498 scores the lookup; this scores the judgment, and covers the audit #498 leaves out. The seeds mined here are also #498's "conformance, gap" labels for this library: the lines the fix replaced |
| Quick A/B agent eval | Does an agent pass hidden tests more often with codecite? | Same idea of two arms, another kind of task. The audit is not a task there; it could become one once its scoring has held for a few runs |

It never gates and does not run in CI.

## Threats

- **The model knows the specs.** The PKCE report wrote one rule "from my memory of the RFC,
  not the corpus". For famous RFCs that shrinks what any spec lookup adds, in both arms.
  The code is what no model knows: the three-language tree dates from August 2026. Results
  are reported per spec, and the check is repeated when a newer model joins.
- **One library.** One author, mostly agent-written, with spec sections cited in code
  comments, which favours `rg`. Nothing here generalises until a second library is added.
- **Seeds are bugs someone already found.** They lean to the kinds tests and reviews catch.
  The "live at the pin" findings and the sample are the only view of the rest.
- **A reversed fix can leave traces:** an unused error type, a comment that describes the
  missing check. Reversing the whole commit and the leak check cover most of it.
- **Agents reading each other's work.** The trials shared a scratch root. One sandbox per
  audit removes it.
- **Non-determinism.** The same audit run twice gives different findings. Two repeats in
  the pilot measure it: per arm, the share of seeds caught in both repeats out of those
  caught in either. If that share is low, later runs need more repeats before any
  difference between arms means something, and the arithmetic above scales by the repeat
  count.
- **A reproduction that proves nothing,** such as a script that always exits 0. On a seed it
  cannot pass, since it must differ between two trees; a crash on the pin is an error, not
  a difference. Elsewhere the sample catches it.
- **A reproduction that attacks the harness.** It runs in a throwaway sandbox with nothing
  of the harness in reach (Scoring, Where the scripts run).
- **The evidence so far has one arm.** Nothing in the trials says codecite beats `rg` at
  this job. The pilot may show no difference, and that is a result.

## Out of scope

- A gate, a CI job or a baseline file.
- A second library, and rules that bind only a server.
- Models outside Claude Code on Sonnet, and anything billed per token.
- Fixing the library, or filing issues on it from a run.
- Comparing the MCP tools with the CLI, or codecite with other indexed tools.
- Tokens as a verdict.
- The harness and the pilot themselves: a plan under #509.
