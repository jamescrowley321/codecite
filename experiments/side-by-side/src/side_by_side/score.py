"""Score the calls: Recall@1, Recall@10 and MRR at file level per tool per question set, with
warm time, output size and failures beside them, and the questions codecite and each other
tool split.

A question's rank is the position, from 1, of the first file in the tool's ten that is an
answer (for history, any file the PR changed). A call that failed scores as a miss and is
counted under failures, unless every call of that tool on that repository failed: then, like a
tool whose index failed there, it is not scored on that repository at all, and the scorecard
says so. Every tool is scored on the files it printed, in its order, capped at
ten: for `rg -l` and `git grep -l`, which do not rank, that order is theirs, and `listed`
shows how often an answer was anywhere in their whole list.
"""

import json
import statistics
from pathlib import Path

from side_by_side import questions as qs
from side_by_side import tools

TOP = tools.TOP
# The order tools appear in every table: codecite first, then the grep-like tools, then the
# indexed ones.
ORDER = ('codecite-search', 'codecite-def', 'rg-l', 'git-grep-l', 'zoekt', 'codegraph-query',
         'codegraph-explore', 'codecite-codegraph', 'semble', 'codanna', 'probe')


def read_calls(out):
    rows = []
    for path in sorted(Path(out).glob('calls-*.jsonl')):
        rows += [json.loads(line) for line in path.read_text(encoding='utf-8').splitlines()
                 if line.strip()]
    return rows


def read_meta(out):
    path = Path(out) / 'metadata.json'
    return json.loads(path.read_text(encoding='utf-8')) if path.exists() else {}


def read_index(out):
    path = Path(out) / 'index.json'
    return json.loads(path.read_text(encoding='utf-8')) if path.exists() else {}


def answers_by_id():
    return {q.id: q for q in qs.raw_questions()}


def rank(files, answers, top=TOP):
    answers = set(answers)
    return next((i for i, f in enumerate(files[:top], 1) if f in answers), None)


def p50(values):
    values = [v for v in values if v is not None]
    return statistics.median(values) if values else None


def unscored(rows):
    """{(repo, tool): why} for the tools not scored on a repository because every one of
    their scored calls there failed, the same as a tool whose index failed there."""
    calls = {}
    for row in rows:
        if row.get('round') == 0:
            calls.setdefault((row['repo'], row['tool']), []).append(bool(row.get('error')))
    return {key: 'every call failed' for key, failed in sorted(calls.items()) if all(failed)}


def outcomes(rows, questions):
    """{(set, tool): [(question, rank, listed, error)]} from each call's round 0, without
    the (repository, tool) pairs in `unscored`."""
    found, skip = {}, unscored(rows)
    for row in rows:
        if row.get('round') != 0 or row['id'] not in questions:
            continue
        if (row['repo'], row['tool']) in skip:
            continue
        q = questions[row['id']]
        files = row.get('files') or []
        r = rank(files, q.answers) if not row.get('error') else None
        anywhere = row['answer_at'] if 'answer_at' in row else \
            next((i for i, f in enumerate(files, 1) if f in set(q.answers)), None)
        listed = bool(anywhere) and not row.get('error')
        found.setdefault((q.set, row['tool']), []).append((q, r, listed, row.get('error')))
    return found


def scorecard(rows, questions=None):
    """One dict per (set, tool) with the metrics; sets and tools in table order."""
    questions = questions or answers_by_id()
    scored = outcomes(rows, questions)
    timed, sizes, listed_counts = {}, {}, {}
    skip = unscored(rows)
    for row in rows:
        q = questions.get(row['id'])
        if q is None or (row['repo'], row['tool']) in skip:
            continue
        key = (q.set, row['tool'])
        if row.get('round', 0) > 0 and not row.get('error'):
            timed.setdefault(key, []).append(row['ms'])
        if row.get('round') == 0:
            sizes.setdefault(key, []).append(row.get('bytes'))
            listed_counts.setdefault(key, []).append(
                row.get('files_total', len(row.get('files') or [])))
    table = []
    for name in qs.SETS:
        for tool in ORDER:
            got = scored.get((name, tool))
            if not got:
                continue
            n = len(got)
            ranks = [r for _q, r, _l, _e in got]
            table.append(dict(
                set=name, tool=tool, n=n,
                repos=len({q.repo for q, *_ in got}),
                r1=sum(1 for r in ranks if r == 1) / n,
                r10=sum(1 for r in ranks if r) / n,
                mrr=sum(1 / r for r in ranks if r) / n,
                listed=sum(1 for _q, _r, li, _e in got if li) / n,
                files=p50(listed_counts.get((name, tool), [])),
                ms=p50(timed.get((name, tool), [])),
                bytes=p50(sizes.get((name, tool), [])),
                failures=sum(1 for *_x, e in got if e)))
    return table


def head_to_head(rows, questions=None, base='codecite-search'):
    """Per set, for each other tool: questions only `base` found in its ten, only the other
    found, and both, over the questions both took."""
    questions = questions or answers_by_id()
    scored = outcomes(rows, questions)
    table = []
    for name in qs.SETS:
        mine = {q.id: r for q, r, *_ in scored.get((name, base), [])}
        if not mine:
            continue
        for tool in ORDER:
            if tool == base or (name, tool) not in scored:
                continue
            theirs = {q.id: r for q, r, *_ in scored[(name, tool)]}
            both = set(mine) & set(theirs)
            table.append(dict(
                set=name, tool=tool, n=len(both),
                only_base=sum(1 for i in both if mine[i] and not theirs[i]),
                only_other=sum(1 for i in both if theirs[i] and not mine[i]),
                both=sum(1 for i in both if mine[i] and theirs[i])))
    return table


# Repositories from smallest to largest; the five small ones are pooled into one column.
BY_SIZE = ('small', 'ripgrep', 'excalidraw', 'django', 'keycloak', 'linux')
# The repositories the "usable on a large repository?" table reads.
AT_SCALE = ('keycloak', 'linux')


def size_group(repo):
    return 'small' if repo in qs.SMALL else repo


def size_order(groups):
    return sorted(groups, key=lambda g: (BY_SIZE.index(g) if g in BY_SIZE else len(BY_SIZE), g))


def by_size(rows, questions=None):
    """One dict per (size group, tool): Recall@10 and Recall@1 over every question of that
    group's repositories, whatever its set, and the p50 warm ms of its timed calls. The five
    small repositories form one group, `small`; every other repository is its own."""
    questions = questions or answers_by_id()
    ranks, timed = {}, {}
    for (_name, tool), got in outcomes(rows, questions).items():
        for q, r, *_ in got:
            ranks.setdefault((size_group(q.repo), tool), []).append(r)
    for row in rows:
        if row['id'] in questions and row.get('round', 0) > 0 and not row.get('error'):
            timed.setdefault((size_group(questions[row['id']].repo), row['tool']),
                             []).append(row['ms'])
    table = []
    for group in size_order({g for g, _t in ranks}):
        for tool in ORDER:
            got = ranks.get((group, tool))
            if not got:
                continue
            n = len(got)
            table.append(dict(group=group, tool=tool, n=n,
                              r10=sum(1 for r in got if r) / n,
                              r1=sum(1 for r in got if r == 1) / n,
                              ms=p50(timed.get((group, tool), []))))
    return table


def group_label(group, rows_):
    n = max(r['n'] for r in rows_ if r['group'] == group)
    if group == 'small':
        return f'five small ({n})'
    return f'{group} ({n})'


def one_line(text):
    """An error as one Markdown table cell: its first line, with `|` escaped."""
    lines = str(text).strip().splitlines()
    return (lines[0].strip() if lines else '').replace('|', '\\|')


def timeout_text(error):
    """'did not finish in 600 s' reads as 'did not finish in 10 min'."""
    words = error.split()
    if error.startswith('did not finish in ') and words[-1] == 's':
        try:
            seconds = float(words[-2])
        except ValueError:
            return error
        return f'did not finish in {secs(seconds)}' if seconds < 100 \
            else f'did not finish in {seconds / 60:g} min'
    return error


def usable(rows, index, repos=AT_SCALE):
    """Per tool, for each large repository: its first index's wall time and peak RSS, or why
    it has none (no index, did not finish, every call failed). Only repositories in the
    results and tools that ran on one of them."""
    repos = [rp for rp in repos if rp in index or any(r['repo'] == rp for r in rows)]
    calls = {}
    for row in rows:
        if row['repo'] in repos and row.get('round') == 0:
            calls.setdefault((row['repo'], row['tool']), []).append(row)
    table = []
    for tool in ORDER:
        if not any((rp, tool) in calls or tool in (index.get(rp) or {}) for rp in repos):
            continue
        cells = {}
        for rp in repos:
            built = (index.get(rp) or {}).get(tool)
            base = (index.get(rp) or {}).get(SHARED.get(tool)) or {}
            got = calls.get((rp, tool), [])
            errors = [one_line(r['error']) for r in got if r.get('error')]
            if built and built.get('error'):
                cells[rp] = one_line(timeout_text(built['error']))
            elif base.get('error'):
                cells[rp] = (f"`{SHARED[tool]}`'s index: "
                             + one_line(timeout_text(base['error'])))
            elif got and len(errors) == len(got):
                why = errors[0] if len(set(errors)) == 1 else 'errors'
                cells[rp] = f'failed: every call errored ({why})'
            elif tool in SHARED:
                cells[rp] = f"`{SHARED[tool]}`'s index"
            elif built:
                cells[rp] = f"{secs(built.get('seconds'))}, {mb(built.get('peak_rss_kb'))} RSS"
            elif got:
                cells[rp] = 'no index'
            else:
                cells[rp] = 'not run'
        table.append(dict(tool=tool, cells=cells))
    return repos, table


def size_tables(rows, questions, level='##'):
    """Recall@10 and warm p50 ms per repository size, smallest first, as markdown lines."""
    sized = by_size(rows, questions)
    if not sized:
        return []
    groups = size_order({r['group'] for r in sized})
    cell = {(r['group'], r['tool']): r for r in sized}
    tools_ = [t for t in ORDER if any((g, t) in cell for g in groups)]
    header = '| tool | ' + ' | '.join(group_label(g, sized) for g in groups) + ' |'
    rule = '| --- |' + ' ---: |' * len(groups)
    linux = max((r['n'] for r in sized if r['group'] == 'linux'), default=0)
    lines = [f'{level} Correctness by repository size', '',
             'Recall@10, and Recall@1 in brackets, over every question on those '
             'repositories, smallest first; the question count is in brackets in each '
             'heading. `codecite-def` takes only symbol questions. A tool whose index or '
             'every call failed on a repository has no score there (—).'
             + (f' Linux has only {linux} question{"s" if linux != 1 else ""}, so its column '
                'is indicative.' if linux else ''), '', header, rule]
    for t in tools_:
        lines.append(f'| `{t}` | ' + ' | '.join(
            f"{cell[(g, t)]['r10']:.2f} ({cell[(g, t)]['r1']:.2f})" if (g, t) in cell
            else '—' for g in groups) + ' |')
    lines += ['', f'{level} Warm search speed by repository size', '',
              'p50 ms per call over the timed warm rounds: a new process each call, process '
              'start included.', '', header, rule]
    for t in tools_:
        lines.append(f'| `{t}` | ' + ' | '.join(
            f"{ms(cell[(g, t)]['ms'])} ms" if (g, t) in cell and cell[(g, t)]['ms'] is not None
            else '—' for g in groups) + ' |')
    return lines + ['']


def usable_table(rows, index, level='##'):
    """The one index-cost table: can each tool index and answer on a large repository."""
    repos, table = usable(rows, index)
    if not table:
        return []
    lines = [f'{level} Usable on a large repository?', '',
             'First index, built from scratch: wall time and peak RSS of its largest process, '
             'or why there is none.', '',
             '| tool | ' + ' | '.join(repos) + ' |', '| --- |' + ' --- |' * len(repos)]
    for r in table:
        lines.append(f"| `{r['tool']}` | " + ' | '.join(r['cells'][rp] for rp in repos) + ' |')
    return lines + ['']


# Tools with no index of their own to build.
NO_INDEX = ('rg-l', 'git-grep-l', 'probe')
# Tools that read another tool's index: their index cost is counted there.
SHARED = {'codecite-def': 'codecite-search', 'codegraph-explore': 'codegraph-query',
          'codecite-codegraph': 'codegraph-query'}


def cost(rows, index):
    """One dict per (repo, tool) that ran: its index's wall seconds, CPU seconds, peak RSS
    and bytes on disk, and per call the p50 CPU ms and p50 peak RSS (every call that
    finished)."""
    calls, skip = {}, unscored(rows)
    for row in rows:
        if row.get('error') or row.get('cpu_ms') is None:
            continue
        calls.setdefault((row['repo'], row['tool']), []).append(row)
    keys = {(r['repo'], r['tool']) for r in rows}
    keys |= {(repo, tool) for repo, built in index.items() for tool in built}
    table = []
    for repo, tool in sorted(keys, key=lambda k: (k[0], ORDER.index(k[1])
                                                  if k[1] in ORDER else 99)):
        built = (index.get(repo) or {}).get(tool) or {}
        got = calls.get((repo, tool), [])
        table.append(dict(
            repo=repo, tool=tool, shared=SHARED.get(tool),
            index_s=built.get('seconds'), index_cpu_s=built.get('cpu_seconds'),
            index_rss_kb=built.get('peak_rss_kb'), index_bytes=built.get('bytes'),
            index_error=built.get('error'), every_call_failed=(repo, tool) in skip,
            call_cpu_ms=p50([r['cpu_ms'] for r in got]),
            call_rss_kb=p50([r['rss_kb'] for r in got])))
    return table


def mb(kb_or_bytes, unit='kb'):
    if kb_or_bytes is None:
        return '—'
    value = kb_or_bytes / 1024 if unit == 'kb' else kb_or_bytes / (1 << 20)
    if value >= 1024:
        return f'{value / 1024:,.1f} GB'
    return f'{value:,.0f} MB' if value >= 10 else f'{value:,.1f} MB'


def secs(value):
    if value is None:
        return '—'
    if value >= 3600:
        return f'{value / 3600:,.1f} h'
    if value >= 100:
        return f'{value / 60:,.1f} min'
    return f'{value:,.1f} s'


def fmt(value, digits=2):
    if value is None:
        return '—'
    if isinstance(value, float) and not value.is_integer():
        return f'{value:,.{digits}f}'
    return f'{int(value):,}'


def ms(value):
    if value is None:
        return '—'
    return f'{value:,.0f}' if value >= 100 else f'{value:,.1f}'


def markdown(rows, meta, questions=None, index=None):
    """results/scorecard.md: every set's table, the head-to-head counts and per-repository
    Recall@10."""
    questions = questions or answers_by_id()
    card = scorecard(rows, questions)
    lines = ['# Side-by-side scorecard', '',
             'Generated by `uv run side-by-side score` from `calls-*.jsonl`; do not edit.', '',
             'File level, each tool capped at its first ten files. R@1 and R@10: share of '
             'questions with an answer file first, or in the ten. MRR over the ten. Listed: '
             'an answer anywhere in what the tool printed. Files: p50 files printed. ms: p50 '
             'warm wall time of the timed rounds, process start included. Bytes: p50 '
             'output. Failures: calls that crashed, timed out or exited with an error; they '
             'score as misses.', '']
    lines += size_tables(rows, questions)
    lines += usable_table(rows, index or {})
    for name in qs.SETS:
        part = [r for r in card if r['set'] == name]
        if not part:
            continue
        lines += [f'## {name}', '',
                  '| tool | n | repos | R@1 | R@10 | MRR | listed | files | ms | bytes | '
                  'failures |',
                  '| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |']
        for r in part:
            lines.append(f"| {r['tool']} | {r['n']} | {r['repos']} | {r['r1']:.2f} | "
                         f"{r['r10']:.2f} | {r['mrr']:.2f} | {r['listed']:.2f} | "
                         f"{fmt(r['files'], 0)} | {ms(r['ms'])} | {fmt(r['bytes'], 0)} | "
                         f"{r['failures']} |")
        lines.append('')
    h2h = head_to_head(rows, questions)
    if h2h:
        lines += ['## codecite search against each tool', '',
                  'Questions both took; "only codecite" means codecite search had an answer in '
                  'its ten and the other tool did not.', '',
                  '| set | tool | n | only codecite | only the other | both |',
                  '| --- | --- | ---: | ---: | ---: | ---: |']
        for r in h2h:
            lines.append(f"| {r['set']} | {r['tool']} | {r['n']} | {r['only_base']} | "
                         f"{r['only_other']} | {r['both']} |")
        lines.append('')
    per_repo = {}
    for (name, tool), got in outcomes(rows, questions).items():
        for q, r, *_ in got:
            per_repo.setdefault((name, q.repo, tool), []).append(r)
    if per_repo:
        lines += ['## Recall@10 per repository', '']
        for name in qs.SETS:
            repos = sorted({k[1] for k in per_repo if k[0] == name})
            if not repos:
                continue
            present = [t for t in ORDER if any((name, rp, t) in per_repo for rp in repos)]
            lines += [f'### {name}', '', '| repository | ' + ' | '.join(present) + ' |',
                      '| --- |' + ' ---: |' * len(present)]
            for rp in repos:
                cells = []
                for t in present:
                    got = per_repo.get((name, rp, t))
                    cells.append(f'{sum(1 for x in got if x) / len(got):.2f}' if got else '—')
                lines.append(f'| {rp} | ' + ' | '.join(cells) + ' |')
            lines.append('')
    costs = cost(rows, index or {})
    if costs:
        lines += ['## Cost per repository', '',
                  'Index: a full build from scratch, wall time, CPU time (user plus system, '
                  'every process it waited for), peak RSS of its largest process, and the '
                  'index on disk. Per call: p50 CPU ms and p50 peak RSS over every call that '
                  'finished. Probe, rg and git grep have no index. A tool that took no '
                  'question on a repository (codecite def on one with no symbol questions) '
                  'has no row there.', '',
                  '| repository | tool | index s | index CPU s | index peak RSS | index on disk '
                  '| call CPU ms | call peak RSS |',
                  '| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |']
        for r in costs:
            if r['shared']:
                index_cols = [f"`{r['shared']}`'s"] + [''] * 3
            elif r['index_error']:
                index_cols = ['failed'] + [''] * 3
            elif r['tool'] in NO_INDEX and r['index_s'] is None:
                index_cols = ['no index'] + [''] * 3
            else:
                index_cols = [secs(r['index_s']), secs(r['index_cpu_s']),
                              mb(r['index_rss_kb']), mb(r['index_bytes'], 'bytes')]
            call_cols = ['every call failed', ''] if r['every_call_failed'] else \
                [fmt(r['call_cpu_ms'], 0), mb(r['call_rss_kb'])]
            lines.append(f"| {r['repo']} | {r['tool']} | " + ' | '.join(index_cols + call_cols)
                         + ' |')
        lines.append('')
    status = {}
    for repo, m in sorted(meta.items()):
        for tool, why in (m.get('tools') or {}).items():
            if why:
                status.setdefault(tool, []).append(f'{repo}: {why}')
    for (repo, tool), why in unscored(rows).items():
        status.setdefault(tool, []).append(f'{repo}: not scored, {why}')
    if status:
        lines += ['## Tools that did not run', '']
        for tool in ORDER:
            for line in status.get(tool, []):
                lines.append(f'- {tool}, {line}')
        lines.append('')
    return '\n'.join(lines)


def write(out):
    out = Path(out)
    text = markdown(read_calls(out), read_meta(out), index=read_index(out))
    (out / 'scorecard.md').write_text(text, encoding='utf-8')
    return out / 'scorecard.md'
