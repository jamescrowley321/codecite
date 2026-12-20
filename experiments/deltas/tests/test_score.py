import json

import pytest

from deltas import docs, score

ADDED = dict(id='r/c1/added/new_fn', kind='added', symbol='new_fn', answers=['a.py'], stale=[])
REMOVED = dict(id='r/e3/removed/old_fn', kind='removed', symbol='old_fn', answers=[],
               stale=['gone.py', 'b.py'])
MOVED = dict(id='r/e4/moved/m_fn', kind='moved', symbol='m_fn', answers=['moved_m.py'],
             stale=['m.py'])
QUESTIONS = {q['id']: q for q in (ADDED, REMOVED, MOVED)}
DATA = {'r': dict(pin='p', tip='t', deltas=[
    dict(id='r/c1', kind='commit', questions=[ADDED]),
    dict(id='r/e3', kind='edit', questions=[REMOVED]),
    dict(id='r/e4', kind='edit', questions=[MOVED])])}


@pytest.mark.parametrize('row, question, want', [
    (dict(files=['x.py', 'a.py']), ADDED, (True, False)),
    (dict(files=['x.py']), ADDED, (False, False)),
    (dict(files=['x.py'], missing=['x.py']), ADDED, (False, True)),
    (dict(files=['b.py']), REMOVED, (None, True)),
    (dict(files=[]), REMOVED, (None, False)),
    (dict(files=['m.py', 'moved_m.py']), MOVED, (True, True)),
    (dict(files=['moved_m.py']), MOVED, (True, False)),
    # A failed call is a miss, never a stale hit.
    (dict(files=['m.py'], error='exit 2'), MOVED, (False, False)),
])
def test_judge(row, question, want):
    assert score.judge(row, question) == want


def test_p50_p90_rate():
    assert score.p50([3, None, 1, 2]) == 2
    assert score.p50([None]) is None
    assert score.p90(list(range(1, 11))) == 9
    assert score.rate([True, False, None, True]) == (2 / 3, 3)
    assert score.rate([]) == (None, 0)


def rows():
    q = dict(type='query', repo='r')
    return [
        dict(q, tool='codecite-search', id=ADDED['id'], kind='added', phase='pre', files=[],
             warned=True, ms=10),
        dict(q, tool='codecite-search', id=REMOVED['id'], kind='removed', phase='pre',
             files=['gone.py'], missing=['gone.py'], warned=True, ms=12),
        dict(q, tool='codecite-search', id=ADDED['id'], kind='added', phase='post',
             files=['a.py'], ms=8),
        dict(q, tool='codecite-search', id=REMOVED['id'], kind='removed', phase='post',
             files=['c.py'], ms=9),
        dict(q, tool='rg-l', id=ADDED['id'], kind='added', phase='pre', files=['a.py'], ms=5),
        dict(q, tool='rg-l', id=ADDED['id'], kind='added', phase='post', files=['a.py'], ms=5),
        dict(q, tool='rg-l', id=REMOVED['id'], kind='removed', phase='post', files=[], ms=4),
        dict(type='update', repo='r', tool='codecite-search', ms=300.0, rss_kb=2048),
        dict(type='update', repo='r', tool='codecite-search', ms=500.0, rss_kb=4096),
        dict(type='update', repo='r', tool='codecite-search', ms=99.0, error='exit 1'),
        dict(type='speed', repo='r', tool='codecite-search', state='deltas', ms=7),
        dict(type='speed', repo='r', tool='codecite-search', state='fresh', ms=6),
        dict(type='speed', repo='r', tool='codecite-def', state='fresh', ms=3),
    ]


def test_summarise():
    meta = {'r': dict(tools={'zoekt': 'not practical at this size: first index over 600 s'})}
    got = {r['tool']: r for r in score.summarise(rows(), QUESTIONS, meta)}
    cc = got['codecite-search']
    assert cc['update'] == 'incremental'
    assert cc['pre_fresh'] == (0.0, 1) and cc['pre_stale'] == (0.5, 2)
    assert cc['warned'] == (1.0, 2) and cc['stale_unwarned'] == 0
    assert cc['post_fresh'] == (1.0, 1) and cc['post_stale'] == (0.0, 2)
    assert cc['update_ms'] == 400.0 and cc['update_rss_kb'] == 4096
    assert cc['update_failed'] == 1 and cc['updates'] == 3
    assert cc['speed_deltas_ms'] == 7 and cc['speed_fresh_ms'] == 6
    # codecite-def shares codecite-search's update.
    assert got['codecite-def']['update_ms'] == 400.0
    assert got['rg-l']['update'] == 'none' and got['rg-l']['pre_fresh'] == (1.0, 1)
    assert 'zoekt' not in got  # no rows


def test_headline_marks_tools_with_no_update():
    lines = score.headline(score.summarise(rows(), QUESTIONS))
    rg = next(ln for ln in lines if ln.startswith('| `rg-l`'))
    assert '| none | – |' in rg


def test_losses_say_where_codecite_is_worse():
    summary = score.summarise(rows(), QUESTIONS)
    said = ' '.join(docs.losses(summary))
    assert 'Before its update `codecite-search` returned stale files on 50%' in said


def test_section_and_splice(tmp_path):
    out = tmp_path / 'results'
    out.mkdir()
    (out / 'calls-r.jsonl').write_text(''.join(json.dumps(r) + '\n' for r in rows()))
    machine = dict(cpu='CPU', threads=4, memory_gb=8, os='Linux')
    (out / 'metadata.json').write_text(json.dumps({'r': dict(
        measured_at='2026-12-12T00:00:00+00:00', machine=machine, tools={},
        budgets=dict(index=600, update=60, call=60))}))
    (out / 'versions.json').write_text(json.dumps({'versions': {'rg': 'ripgrep 15.1.0',
                                                                    'semble': '0.9.0'}}))
    text = docs.section(out, DATA)
    assert text.startswith(docs.NOTE)
    assert 'ripgrep 15.1.0; semble 0.9.0.' in text
    assert '3 deltas, 3 questions' in text and score.HEADLINE in text
    # Verdict first, then the tables, then the method as a list.
    assert text.index('**In short.**') < text.index(score.HEADLINE) < text.index('**Method.**')
    assert '- Measured 2026-12-12 on CPU, 4 threads, 8 GB of memory, Linux' in text
    page = f'intro\n{docs.BEGIN}\nSTALE_BLOCK\n{docs.END}\nafter\n'
    new = docs.splice(page, text)
    assert 'STALE_BLOCK' not in new and new.endswith(f'{docs.END}\nafter\n')
    with pytest.raises(docs.DocsError):
        docs.splice('no markers', text)


def test_section_needs_results(tmp_path):
    with pytest.raises(docs.DocsError):
        docs.section(tmp_path, DATA)


def test_section_splits_not_practical_from_failed(tmp_path):
    out = tmp_path / 'results'
    out.mkdir()
    (out / 'calls-r.jsonl').write_text(''.join(json.dumps(r) + '\n' for r in rows()))
    machine = dict(cpu='CPU', threads=4, memory_gb=8, os='Linux')
    (out / 'metadata.json').write_text(json.dumps({'r': dict(
        measured_at='2026-12-12T00:00:00+00:00', machine=machine,
        tools={'codecite-search': 'index failed: exit 1', 'rg-l': 'not installed: rg',
               'codecite-def': 'not practical at this size: first index over 600 s'},
        budgets=dict(index=600, update=60, call=60))}))
    text = docs.section(out, DATA)
    practical, failed = text.split('**Failed or not run**')
    assert '`codecite-def`, r: not practical' in practical
    assert 'index failed' not in practical and 'not installed' not in practical
    assert '`codecite-search`, r: index failed' in failed
    assert '`rg-l`, r: not installed' in failed


def test_in_short_states_only_what_was_measured():
    me = dict(post_fresh=(0.9, 10), post_stale=(0.1, 10), update_ms=42.0)
    assert docs.in_short(me) == (
        '**In short.** After its update, `codecite-search` found 90% of new or moved '
        'definitions, returned a stale file on 10% of questions, and updated in 42.0 ms at the '
        'median.')
    # Every update failed: no update time, and no claim that it updated.
    failed = dict(post_fresh=(0.9, 10), post_stale=(None, 0), update_ms=None)
    assert docs.in_short(failed) == (
        "**In short.** No `codecite-search` update succeeded; with the index as it was, it "
        'found 90% of new or moved definitions.')
    assert docs.in_short(dict(post_fresh=(None, 0), post_stale=(None, 0), update_ms=None)) \
        is None
    assert docs.in_short(None) is None
