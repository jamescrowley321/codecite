"""Transcripts: one question, each tool's exact command and the first lines it printed.

The questions are picked by rule, from round 0's calls, unless named:

1. A symbol lookup: the first generic-symbol question (by id) of class `exact` that
   `codecite def` answered first.
2. A plain-English question: the first describe question (by id) that codecite search
   answered in its ten while at least half the other tools that took it did not.
3. One where codecite loses: the describe or generic-plain question where codecite search
   has no answer in its ten and the most other tools do (ties by id).
4. Then one for every repository not yet shown: the question on which the tools that took it
   split most evenly between an answer in their ten and none (ties by id).

Paths in the tree that a tool printed in full are shown relative to it, as an agent at the
tree's root would read them.
"""

import html
import re
from pathlib import Path

from side_by_side import score, tools

LINES = 10
WIDTH = 150


def round0(rows):
    """{id: {tool: row}} for every scored call."""
    found = {}
    for row in rows:
        if row.get('round') == 0:
            found.setdefault(row['id'], {})[row['tool']] = row
    return found


def ranks(calls, q):
    return {tool: (score.rank(row.get('files') or [], q.answers)
                   if not row.get('error') else None)
            for tool, row in calls.items()}


def pick(rows, questions, every_repo=True):
    """[(label, id)] by the rule in the module docstring; rules 1 to 3 only unless
    `every_repo`."""
    by_id = round0(rows)
    picked = []

    def candidates(sets, classes=None):
        for qid in sorted(by_id):
            q = questions.get(qid)
            if q and q.set in sets and (classes is None or q.cls in classes):
                yield q, ranks(by_id[qid], q)

    for q, r in candidates({'generic-symbol'}, {'exact'}):
        if r.get('codecite-def') == 1:
            picked.append(('A symbol lookup', q.id))
            break
    for q, r in candidates({'describe'}):
        others = [t for t in r if not t.startswith('codecite')]
        missed = [t for t in others if not r[t]]
        if r.get('codecite-search') and others and len(missed) * 2 >= len(others):
            picked.append(('A plain-English question', q.id))
            break
    best = None
    for q, r in candidates({'describe', 'generic-plain'}):
        if 'codecite-search' not in r or r['codecite-search']:
            continue
        hits = sum(1 for t, v in r.items() if v and not t.startswith('codecite'))
        if hits and (best is None or hits > best[0]):
            best = (hits, q.id)
    if best:
        picked.append(('Where codecite loses', best[1]))
    if not every_repo:
        return picked
    shown = {questions[i].repo for _label, i in picked}
    split = {}
    for qid in sorted(by_id):
        q = questions.get(qid)
        if q is None or q.repo in shown:
            continue
        r = ranks(by_id[qid], q)
        found = sum(1 for v in r.values() if v)
        evenness = min(found, len(r) - found)
        if q.repo not in split or evenness > split[q.repo][0]:
            split[q.repo] = (evenness, qid)
    picked += [(f'From {repo}', split[repo][1]) for repo in sorted(split)]
    return picked


# A tree path as a run recorded it: under $RUN, or under any user's run directory.
TREE_PATH = r'(?:\$RUN|/[^\s"\']*?/side-by-side)/trees/{repo}/'


def relative_paths(line, repo):
    return re.sub(TREE_PATH.format(repo=re.escape(repo)), '', line)


def verdict(row, q):
    if row.get('error'):
        error = row['error'].splitlines()[0][:120]
        cap = getattr(tools.ADAPTERS.get(row['tool']), 'memory_limit', None)
        if error.startswith('exit -9') and cap:
            error = f'killed at its {cap >> 30} GiB memory cap'
        return f'failed: {error}'
    r = score.rank(row.get('files') or [], q.answers)
    n = row.get('files_total', len(row.get('files') or []))
    if r:
        return f'answer at {r} of {min(n, score.TOP)} files'
    if row.get('answer_at') or set(row.get('files') or []) & set(q.answers):
        return f'answer listed past the first {score.TOP} of {n} files'
    return f'no answer in {n} file{"s" if n != 1 else ""}'


def clip(line):
    return line if len(line) <= WIDTH else line[:WIDTH - 1] + '…'


def render(label, q, calls, lines=LINES, level='###', fold=False):
    """One question's transcript as Markdown; with `fold`, each tool's output sits in a
    <details> block whose summary is the tool and its verdict."""
    out = [f'{level} {label}: {q.repo}, `{q.id}`', '',
           f'> {q.text.strip().splitlines()[0]}', '',
           'Answer: ' + ', '.join(f'`{a}`' for a in q.answers[:5])
           + (f' and {len(q.answers) - 5} more' if len(q.answers) > 5 else ''), '']
    for tool in score.ORDER:
        row = calls.get(tool)
        if row is None:
            continue
        said = f'{verdict(row, q)}, {row.get("bytes", 0):,} bytes'
        if fold:
            out += ['<details>', f'<summary><code>{tool}</code>: {html.escape(said)}</summary>',
                    '']
        else:
            out += [f'**{tool}**: {said}', '']
        out += ['```console', f'$ {row.get("command", "")}']
        head = row.get('head') or []
        out += [clip(relative_paths(line, q.repo)) for line in head[:lines]]
        if len(head) > lines or row.get('bytes', 0) > sum(len(x) + 1 for x in head[:lines]):
            out.append('…')
        out += ['```', '']
        if fold:
            out += ['</details>', '']
    return '\n'.join(out)


def build(rows, questions, ids=None, lines=LINES, level='###', every_repo=True, fold=False):
    by_id = round0(rows)
    chosen = [('Question', i) for i in ids] if ids else pick(rows, questions, every_repo)
    parts = []
    for label, qid in chosen:
        if qid in by_id and qid in questions:
            parts.append(render(label, questions[qid], by_id[qid], lines, level, fold))
    return parts, chosen


def write(out, ids=None):
    out = Path(out)
    parts, _ = build(score.read_calls(out), score.answers_by_id(), ids)
    text = ('# Side-by-side transcripts\n\nGenerated by `uv run side-by-side transcripts`; do '
            'not edit. Each tool\'s exact command, run at the repository root, and the first '
            f'{LINES} lines it printed.\n\n' + '\n'.join(parts))
    (out / 'transcripts.md').write_text(text, encoding='utf-8')
    return out / 'transcripts.md'
