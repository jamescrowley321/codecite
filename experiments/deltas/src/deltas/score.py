"""Score the replay: per tool, its update cost, fresh-hit and stale-hit rates before and after
its update, and its search time on an updated index against a fresh one.

- fresh hit: an `added` or `moved` question whose answer (a file defining the symbol now) is
  among the first ten files the tool returned.
- stale hit: any question for which the tool returned, among its first ten, a file that no
  longer holds the symbol (a `removed` question's old files, a `moved` question's old path)
  or a path that does not exist in the tree when it answered.
- warned: before its update, the tool said on stderr that its index was stale.

A call that failed is a miss, and never a stale hit; failures are counted beside the rates.
"""

import json
import statistics
from pathlib import Path

from side_by_side.score import ORDER

from deltas import labels as lb
from deltas import updates as up

FRESH_KINDS = ('added', 'moved')
# The status run.py gives a tool past the practical budget; any other status (not installed,
# index failed) is a failure, not a size limit.
PRACTICAL = 'not practical at this size'


def read_rows(out):
    rows = []
    for path in sorted(Path(out).glob('calls-*.jsonl')):
        rows += [json.loads(ln) for ln in path.read_text().splitlines() if ln.strip()]
    return rows


def read_json(path):
    path = Path(path)
    return json.loads(path.read_text()) if path.exists() else {}


def by_id(data):
    return {q['id']: q for entry in data.values() for q in lb.questions(entry)}


def judge(row, question):
    """(fresh, stale) for one query row: fresh is None for a question with no answer to find."""
    found = row.get('files') or []
    if row.get('error'):
        found = []
    fresh = None
    if question['kind'] in FRESH_KINDS:
        fresh = bool(set(found) & set(question['answers']))
    stale = bool(set(found) & set(question['stale'])) or bool(row.get('missing')) \
        if found else False
    return fresh, stale


def p50(values):
    values = [v for v in values if v is not None]
    return statistics.median(values) if values else None


def p90(values):
    values = sorted(v for v in values if v is not None)
    if not values:
        return None
    return values[min(len(values) - 1, int(round(0.9 * (len(values) - 1))))]


def rate(flags):
    flags = [f for f in flags if f is not None]
    return (sum(flags) / len(flags), len(flags)) if flags else (None, 0)


def summarise(rows, questions, meta=None):
    """One dict per tool, in ORDER, pooled over every repository in `rows`."""
    meta = meta or {}
    out = []
    for tool in ORDER:
        mine = [r for r in rows if r.get('tool') == tool]
        base = up.base(tool)
        updates = [r for r in rows if r.get('type') == 'update' and r.get('tool') == base]
        if not mine and not updates:
            continue
        rec = dict(tool=tool, update=up.update_for(tool).kind)
        for phase in ('pre', 'post'):
            qrows = [r for r in mine if r.get('type') == 'query' and r.get('phase') == phase
                     and r['id'] in questions]
            judged = [judge(r, questions[r['id']]) for r in qrows]
            rec[f'{phase}_fresh'] = rate([j[0] for j in judged])
            rec[f'{phase}_stale'] = rate([j[1] for j in judged])
            rec[f'{phase}_failed'] = sum(1 for r in qrows if r.get('error'))
            rec[f'{phase}_ms'] = p50([r.get('ms') for r in qrows if not r.get('error')])
            if phase == 'pre':
                # warned: the share of every call before the update that said the index was
                # stale; stale_unwarned: the stale calls among them that said nothing.
                stale_calls = [r for r, j in zip(qrows, judged, strict=True) if j[1]]
                rec['warned'] = rate([bool(r.get('warned')) for r in qrows])
                rec['stale_unwarned'] = sum(1 for r in stale_calls if not r.get('warned'))
        rec['update_ms'] = p50([r['ms'] for r in updates if not r.get('error')])
        rec['update_p90_ms'] = p90([r['ms'] for r in updates if not r.get('error')])
        rec['update_rss_kb'] = max((r.get('rss_kb') or 0 for r in updates), default=None)
        rec['update_failed'] = sum(1 for r in updates if r.get('error'))
        rec['updates'] = len(updates)
        for state in ('pin', 'deltas', 'fresh'):
            rec[f'speed_{state}_ms'] = p50([r['ms'] for r in mine if r.get('type') == 'speed'
                                            and r.get('state') == state
                                            and not r.get('error')])
        why_not = sorted({f'{repo}: {why}' for repo, m in meta.items()
                          for t, why in (m.get('tools') or {}).items() if t == tool and why})
        rec['not_practical'] = [w for w in why_not if PRACTICAL in w]
        rec['failed'] = [w for w in why_not if PRACTICAL not in w]
        out.append(rec)
    return out


def pct(value):
    v, n = value
    return '–' if v is None else f'{v:.0%} ({n})'


def ms(value):
    if value is None:
        return '–'
    return f'{value:,.0f}' if value >= 100 else f'{value:.1f}'


def mb(kb):
    return '–' if not kb else f'{kb / 1024:,.0f}'


HEADLINE = ('| tool | update | update p50 ms | fresh hit | stale hit | before update: fresh / '
            'stale / warned | search p50 ms after deltas | on a fresh index |')


def headline(summary):
    lines = [HEADLINE, '| --- | --- | ---: | ---: | ---: | --- | ---: | ---: |']
    for r in summary:
        before = f"{pct(r['pre_fresh'])} / {pct(r['pre_stale'])} / {pct(r['warned'])}"
        upd = '–' if r['update'] == 'none' else ms(r['update_ms'])
        lines.append(f"| `{r['tool']}` | {r['update']} | {upd} | {pct(r['post_fresh'])} | "
                     f"{pct(r['post_stale'])} | {before} | {ms(r['speed_deltas_ms'])} | "
                     f"{ms(r['speed_fresh_ms'])} |")
    return lines


def details(summary):
    lines = ['| tool | update p90 ms | update peak RSS MB | failed updates | failed calls '
             'before / after | search p50 ms at the pin | stale hits with no warning |',
             '| --- | ---: | ---: | ---: | ---: | ---: | ---: |']
    for r in summary:
        lines.append(f"| `{r['tool']}` | {ms(r['update_p90_ms'])} | {mb(r['update_rss_kb'])} "
                     f"| {r['update_failed']} of {r['updates']} | {r['pre_failed']} / "
                     f"{r['post_failed']} | {ms(r['speed_pin_ms'])} | {r['stale_unwarned']} |")
    return lines


def not_practical(summary, key='not_practical'):
    out = []
    for r in summary:
        out += [f"- `{r['tool']}`, {why}" for why in r[key]]
    return out


def failed(summary):
    return not_practical(summary, 'failed')


def markdown(out, data=None):
    data = lb.read() if data is None else data
    questions = by_id(data)
    rows = read_rows(out)
    meta = read_json(Path(out) / 'metadata.json')
    lines = ['# Deltas: update cost, freshness and search speed', '',
             'Generated by `uv run deltas score`; the rules are in `src/deltas/score.py`.', '']
    repos = sorted({r['repo'] for r in rows if 'repo' in r})
    for scope, picked in [('all repositories', repos)] + [(r, [r]) for r in repos]:
        sub = [r for r in rows if r.get('repo') in picked]
        summary = summarise(sub, questions, {k: v for k, v in meta.items() if k in picked})
        n = sum(1 for q in questions.values() if q['id'].split('/')[0] in picked)
        lines += [f'## {scope}', '', f'{n} questions over '
                  f"{sum(len(data[p]['deltas']) for p in picked if p in data)} deltas.", '']
        lines += headline(summary) + [''] + details(summary) + ['']
        lines += not_practical(summary) + ['']
        gone = failed(summary)
        if gone:
            lines += ['Failed or not run:', ''] + gone + ['']
    return '\n'.join(lines).rstrip() + '\n'


def write(out):
    path = Path(out) / 'summary.md'
    path.write_text(markdown(out))
    return path
