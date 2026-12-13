"""Scorecard, transcripts and the docs block, on fixture calls."""

import json

import pytest

from side_by_side import docs, score, transcripts
from side_by_side.questions import Question

QS = {
    'd1': Question('describe', 'r', 'd1', 'describe', 'where is x parsed', ('a.py',)),
    'd2': Question('describe', 'r', 'd2', 'describe', 'where is y kept', ('b.py',)),
    's1': Question('generic-symbol', 'g', 's1', 'exact', 'Thing', ('t.rs',), symbol=True),
}


def row(qid, tool, files=(), rnd=0, ms=10.0, bytes_=100, error=None, command='cmd'):
    q = QS[qid]
    r = dict(repo=q.repo, set=q.set, id=qid, tool=tool, round=rnd, ms=ms, bytes=bytes_,
             exit=0 if not error else 2, error=error)
    if rnd == 0:
        r.update(command=command, files=list(files), head=[f'{f}' for f in files], stderr=[])
    return r


def fixture():
    return [
        row('d1', 'codecite-search', ['a.py', 'z.py']),
        row('d2', 'codecite-search', ['z.py', 'q.py']),
        row('d1', 'codecite-search', rnd=1, ms=4.0),
        row('d1', 'codecite-search', rnd=2, ms=6.0),
        row('d1', 'rg-l', ['z.py'] * 0 + [f'f{i}.py' for i in range(12)] + ['a.py']),
        row('d2', 'rg-l', ['b.py']),
        row('d1', 'rg-l', rnd=1, ms=3.0),
        row('d1', 'semble', ['z.py', 'a.py']),
        row('d2', 'semble', [], error='exit 1: boom'),
        row('d1', 'semble', rnd=1, ms=900.0, error='exit 1: boom'),
        row('d1', 'semble', rnd=2, ms=1000.0),
        row('s1', 'codecite-def', ['t.rs']),
        row('s1', 'codecite-search', ['u.rs', 't.rs']),
        row('s1', 'rg-l', ['t.rs', 'u.rs']),
    ]


def card():
    return {(r['set'], r['tool']): r for r in score.scorecard(fixture(), QS)}


def test_rank_is_the_first_answer_in_the_first_ten():
    assert score.rank(['x', 'a', 'a'], {'a'}) == 2
    assert score.rank([f'f{i}' for i in range(10)] + ['a'], {'a'}) is None


def test_scorecard_metrics():
    c = card()
    cs = c[('describe', 'codecite-search')]
    assert (cs['n'], cs['r1'], cs['r10'], cs['mrr']) == (2, 0.5, 0.5, 0.5)
    assert cs['ms'] == 5.0 and cs['failures'] == 0
    rg = c[('describe', 'rg-l')]
    assert rg['r10'] == 0.5 and rg['listed'] == 1.0 and rg['files'] == 7.0
    sm = c[('describe', 'semble')]
    assert sm['failures'] == 1 and sm['r10'] == 0.5 and sm['mrr'] == 0.25
    assert sm['ms'] == 1000.0  # the failed timed call is left out
    assert c[('generic-symbol', 'codecite-def')]['r1'] == 1.0


def test_head_to_head_counts_split_questions():
    got = {(r['set'], r['tool']): r for r in score.head_to_head(fixture(), QS)}
    rg = got[('describe', 'rg-l')]
    assert (rg['n'], rg['only_base'], rg['only_other'], rg['both']) == (2, 1, 1, 0)


def test_markdown_has_every_section(tmp_path):
    meta = {'r': dict(tools={'ck': 'not installed: ck'})}
    text = score.markdown(fixture(), meta, QS)
    for part in ('## describe', '## generic-symbol', '## codecite search against each tool',
                 '## Recall@10 per repository', '## Tools that did not run',
                 '- ck, r: not installed: ck'):
        assert part in text


def test_transcript_pick_rule():
    picked = dict(transcripts.pick(fixture(), QS))
    assert picked['A symbol lookup'] == 's1'
    assert picked['A plain-English question'] == 'd1'
    assert picked['Where codecite loses'] == 'd2'


def test_transcript_render_shows_command_head_and_verdict():
    by_id = transcripts.round0(fixture())
    text = transcripts.render('Where codecite loses', QS['d2'], by_id['d2'])
    assert '**rg-l**: answer at 1 of 1 files' in text
    assert '**semble**: failed: exit 1: boom' in text
    assert '$ cmd' in text
    assert text.index('codecite-search') < text.index('rg-l') < text.index('semble')


def test_verdict_names_an_answer_past_the_ten():
    by_id = transcripts.round0(fixture())
    assert transcripts.verdict(by_id['d1']['rg-l'], QS['d1']) == \
        'answer listed past the first 10 of 13 files'


MACHINE = dict(cpu='Test CPU', threads=8, memory_gb=32, os='Linux 6')


def write_results(path, meta=None, extra=()):
    path.mkdir(exist_ok=True)
    rows = fixture() + list(extra)
    (path / 'calls-r.jsonl').write_text(''.join(json.dumps(r) + '\n' for r in rows))
    meta = meta or {'r': dict(measured_at='2026-12-11T00:00:00+00:00', machine=MACHINE,
                              quiet=dict(quiet=True), tools={'ck': 'not installed: ck'})}
    (path / 'metadata.json').write_text(json.dumps(meta))
    (path / 'versions.json').write_text(json.dumps({'versions': {'rg': 'ripgrep 15.1.0'}}))
    return path


def test_docs_section_and_splice(tmp_path, monkeypatch):
    monkeypatch.setattr(score, 'answers_by_id', lambda: QS)
    zoekt = [row('d1', 'zoekt', ['a.py']), row('d2', 'zoekt', ['b.py'])]
    text = docs.section(write_results(tmp_path / 'results', extra=zoekt))
    assert 'Test CPU, 8 threads, 32 GB of memory, Linux 6' in text
    assert 'ripgrep 15.1.0' in text and 'each after a quiet wait' in text
    assert 'Recall@10' in text and '| `codecite-search` | 0.50 (0.50) | 1.00 (0.00) |' in text
    assert "describe (plain English): codecite's best 0.50 against `zoekt` 1.00" in text
    assert '`semble` 1 of 2' in text
    assert '`ck` (not installed)' in text
    assert '#### Where codecite loses' in text
    page = f'intro\n{docs.BEGIN}\nold\n{docs.END}\nrest\n'
    new = docs.splice(page, text)
    assert new.startswith('intro\n') and new.endswith(f'{docs.END}\nrest\n')
    assert 'old' not in new.split(docs.END)[0]


def test_docs_refuse_missing_markers_and_machines(tmp_path, monkeypatch):
    with pytest.raises(docs.DocsError):
        docs.splice('no markers', 'x')
    monkeypatch.setattr(score, 'answers_by_id', lambda: QS)
    meta = {'r': dict(measured_at='2026-12-11T00:00:00+00:00', machine=None)}
    with pytest.raises(docs.DocsError):
        docs.section(write_results(tmp_path / 'results', meta))


def test_verdict_names_the_memory_cap():
    r = dict(tool='probe', error='exit -9: ', files=[])
    assert transcripts.verdict(r, QS['d1']) == 'failed: killed at its 8 GiB memory cap'


def test_cost_table_joins_index_and_calls():
    rows = [dict(fixture()[0], cpu_ms=5.0, rss_kb=2048), dict(fixture()[11], cpu_ms=1.0,
                                                               rss_kb=1024)]
    index = {'r': {'codecite-search': dict(seconds=2.0, cpu_seconds=3.0, peak_rss_kb=51200,
                                           bytes=1 << 20)},
             'g': {'ck': dict(error='did not finish in 10 s', seconds=10.0)}}
    got = {(c['repo'], c['tool']): c for c in score.cost(rows, index)}
    cs = got[('r', 'codecite-search')]
    assert cs['call_cpu_ms'] == 5.0 and cs['call_rss_kb'] == 2048
    assert score.index_cell(cs) == '2.0 s, 3.0 s CPU, 50 MB RSS, 1.0 MB'
    assert score.index_cell(got[('g', 'codecite-def')]) == "`codecite-search`'s"
    assert score.index_cell(got[('g', 'ck')]) == 'failed: did not finish in 10 s'
    text = score.markdown(rows, {}, QS, index)
    assert '## Cost per repository' in text


def test_by_size_pools_small_repositories_and_orders_by_size():
    qs_ = {
        'a': Question('describe', 'codecite', 'a', 'describe', 'q', ('a.py',)),
        'b': Question('describe', 'identity-model', 'b', 'describe', 'q', ('b.py',)),
        'l': Question('generic-plain', 'linux', 'l', 'behaviour', 'q', ('l.c',)),
        'k': Question('generic-plain', 'keycloak', 'k', 'behaviour', 'q', ('k.java',)),
    }
    rows = [dict(repo=q.repo, set=q.set, id=i, tool='rg-l', round=0, ms=1.0, bytes=1,
                 files=[f]) for i, q, f in (('a', qs_['a'], 'a.py'), ('b', qs_['b'], 'x.py'),
                                            ('l', qs_['l'], 'l.c'), ('k', qs_['k'], 'x'))]
    rows.append(dict(rows[2], round=1, ms=90.0))
    got = {(r['group'], r['tool']): r for r in score.by_size(rows, qs_)}
    assert [g for g, _t in got] == ['small', 'keycloak', 'linux']
    assert got[('small', 'rg-l')]['n'] == 2 and got[('small', 'rg-l')]['r10'] == 0.5
    assert got[('linux', 'rg-l')]['ms'] == 90.0 and got[('keycloak', 'rg-l')]['ms'] is None
    text = '\n'.join(score.size_tables(rows, qs_))
    assert '| tool | five small (2) | keycloak (1) | linux (1) |' in text
    assert 'Linux has only 16 questions' in text


def test_usable_names_index_cost_or_why_not():
    rows = [dict(repo='linux', tool='probe', round=0, error='timed out after 30 s', id='x'),
            dict(repo='linux', tool='rg-l', round=0, id='x'),
            dict(repo='linux', tool='codecite-def', round=0, id='x'),
            dict(repo='keycloak', tool='rg-l', round=0, id='y')]
    index = {'linux': {'codecite-search': dict(seconds=306.3, peak_rss_kb=172592),
                       'ck': dict(error='did not finish in 600 s', seconds=600.0)}}
    repos, table = score.usable(rows, index)
    assert repos == ['keycloak', 'linux']
    cells = {r['tool']: r['cells'] for r in table}
    assert cells['codecite-search']['linux'] == '5.1 min, 169 MB RSS'
    assert cells['codecite-search']['keycloak'] == 'not run'
    assert cells['codecite-def']['linux'] == "`codecite-search`'s index"
    assert cells['ck']['linux'] == 'did not finish in 10 min'
    assert cells['probe']['linux'] == 'failed: every call errored (timed out after 30 s)'
    assert cells['rg-l']['keycloak'] == 'no index'
