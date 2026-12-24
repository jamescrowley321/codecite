"""The score pass: one deterministic call per tool and question, scored by rank."""

import subprocess
from pathlib import Path

import pytest
from side_by_side import tools
from test_docs import scored

from search_speed import bench, results, score

PROGRAMS = {'rg': '/opt/rg', 'git': '/usr/bin/git', 'codecite': '/opt/codecite',
            'zoekt': '/opt/zoekt'}
CTX = tools.Context(tree=Path('/w/fx'), corpus='fx', run=Path('/r'), programs=PROGRAMS)


def q(cls='exact-symbol', rule='definition'):
    return {'id': 'q', 'text': 'parse_config', 'class': cls, 'rule': rule}


def fake(monkeypatch, stdout=b'', code=0, stderr=b'', seen=None):
    def run(cmd, **kwargs):
        if seen is not None:
            seen.append(cmd)
        return subprocess.CompletedProcess(cmd, code, stdout, stderr)

    monkeypatch.setattr(score.subprocess, 'run', run)


def test_a_call_is_scored_by_the_rank_of_the_first_answer_file(monkeypatch):
    seen = []
    fake(monkeypatch, b'a.rs\nb.rs\nb.rs\nc.rs\n', seen=seen)
    row = score.score_call('rg-l', q(), CTX, {'c.rs', 'z.rs'})
    assert row == dict(files=3, rank=3, bytes=20, error=None)
    # rg prints in a fixed order here, unlike its timed call.
    assert seen[0][:3] == ['/opt/rg', '--sort', 'path']


def test_the_rank_is_not_cut_at_ten(monkeypatch):
    fake(monkeypatch, ''.join(f'f{i:02}.rs\n' for i in range(40)).encode())
    assert score.score_call('git-grep-l', q(), CTX, {'f24.rs'})['rank'] == 25


def test_no_answer_in_the_list_is_no_rank(monkeypatch):
    fake(monkeypatch, b'a.rs\n')
    assert score.score_call('rg-l', q(), CTX, {'z.rs'}) == dict(files=1, rank=None, bytes=5,
                                                               error=None)


def test_a_miss_has_no_rank_and_counts_the_files_that_came_back(monkeypatch):
    fake(monkeypatch, b'', code=1)
    assert score.score_call('rg-l', q('miss', 'none'), CTX, set()) == dict(
        files=0, rank=None, bytes=0, error=None)


@pytest.mark.parametrize('tool, code, stderr, error', [
    ('rg-l', 2, b'regex parse error', 'exit 2: regex parse error'),
    ('codecite-def', 1, b'Error: the corpus is locked', 'exit 1: Error: the corpus is locked'),
])
def test_a_failed_call_is_a_failure_with_no_score(monkeypatch, tool, code, stderr, error):
    fake(monkeypatch, b'a.rs\n', code=code, stderr=stderr)
    row = score.score_call(tool, q(), CTX, {'a.rs'})
    assert row['error'].startswith(error)
    assert (row['files'], row['rank'], row['bytes']) == (None, None, None)


def test_def_finding_no_symbol_is_a_wrong_answer_not_a_failed_call(monkeypatch):
    fake(monkeypatch, b'', code=1, stderr=b'Error: the corpus defines no symbol `x`')
    row = score.score_call('codecite-def', q(), CTX, {'a.rs'})
    assert row == dict(files=0, rank=None, bytes=0, error=None)
    # It counts in the mean, as 0: one found first and one not found is 0.5, not 1.0.
    rows = [dict(row, tool='codecite-def', **{'class': 'exact-symbol'}),
            dict(row, tool='codecite-def', files=1, rank=1, **{'class': 'exact-symbol'})]
    line = score.line(rows, 'codecite-def')
    assert (line['questions'], line['failed'], line['mrr']) == (2, 0, 0.5)


def test_a_call_that_cannot_run_or_hangs_is_a_failure(monkeypatch):
    def missing(cmd, **kwargs):
        raise FileNotFoundError('rg')

    def hang(cmd, **kwargs):
        raise subprocess.TimeoutExpired(cmd, kwargs['timeout'])

    monkeypatch.setattr(score.subprocess, 'run', missing)
    assert score.score_call('rg-l', q(), CTX, set())['error'].startswith('could not run')
    monkeypatch.setattr(score.subprocess, 'run', hang)
    assert score.score_call('rg-l', q(), CTX, set())['error'] == 'timed out after 300 s'


def test_a_tools_line_leaves_failures_out_of_its_means():
    line = score.line([r for r in scored() if r['class'] == 'exact-symbol'], 'zoekt')
    assert (line['questions'], line['failed']) == (2, 1)
    assert line['mrr'] == pytest.approx(1 / 3) and line['top10'] == 1.0
    assert (line['files'], line['bytes']) == (3, 120)
    assert score.line(scored(), 'ag') is None


def test_an_answer_past_the_tenth_file_scores_its_rank_but_is_not_in_the_first_ten():
    rows = [dict(tool='rg-l', files=40, bytes=9, rank=rank, error=None,
                 **{'class': 'exact-symbol'}) for rank in (1, 20, None)]
    line = score.line(rows, 'rg-l')
    assert line['mrr'] == pytest.approx((1 + 1 / 20 + 0) / 3)
    assert line['top10'] == pytest.approx(1 / 3)


def test_every_call_failed_shows_dashes_not_zeros():
    rows = [dict(tool='rg-l', files=None, bytes=None, rank=None, error='exit 2',
                 **{'class': 'exact-symbol'})]
    assert score.rank_table(rows, score.HEADLINE)[2] == '| rg -l | 1 | 1 | — | — | — | — |'


def test_the_summary_keeps_own_output_classes_and_misses_out_of_the_headline():
    text = score.summarize(scored(), {'versions': {'rg': 'ripgrep 15.1.0'}})
    head, rest = text.split('## Shown apart: rare and broad terms')
    assert '## Headline: symbols and natural-language questions' in head
    # The rare term is not in the headline: one symbol question each, two for zoekt.
    assert '| git grep -l | 1 | 0 | 0.33 | 100% | 3 | 120 |' in head
    assert '| zoekt | 2 | 1 | 0.33 | 100% | 3 | 120 |' in head
    assert '| git grep -l | 1 | 0 | 1.00 | 100% | 2 | 40 |' in rest
    misses = rest.split('## Shown apart: misses')[1]
    assert '| codecite def | 1 | 0 | 1 |' in misses
    assert rest.rstrip().endswith('- zoekt, s2: exit 2: boom')
    assert score.HEADLINE == ('exact-symbol', 'ambiguous-symbol', 'natural-language')


def test_no_failed_call_says_none():
    rows = [r for r in scored() if not r['error']]
    assert score.summarize(rows, {}).rstrip().endswith('## Failed calls\n\nNone.')


def test_two_passes_write_the_same_bytes(monkeypatch, tmp_path):
    data = {'repos': {'fx': {'commit': 'c' * 40, 'questions': [
        dict(id='s1', text='parse_config', **{'class': 'exact-symbol'}),
        dict(id='r1', text='abandon', **{'class': 'rare-term'}),
        dict(id='m1', text='zz', **{'class': 'miss'})]}}}
    table = {'s1': {'rule': 'definition', 'answers': ['b.rs']},
             'r1': {'rule': 'mentions', 'answers': ['a.rs'], 'files': 1},
             'm1': {'rule': 'none', 'answers': []}}
    checked = []
    monkeypatch.setattr(bench, 'check_ready',
                        lambda run, data, repo, programs: checked.append(repo))
    monkeypatch.setattr(bench.labels, 'read', lambda: table)
    monkeypatch.setattr(bench, 'versions', lambda programs: {'rg': 'ripgrep 15.1.0'})
    monkeypatch.setattr(bench, 'natural_questions', lambda entry, repo, load: [])
    fake(monkeypatch, b'a.rs\nb.rs\n')
    out = {}
    for name in ('one', 'two'):
        path = score.score(tmp_path, data, ['fx'], PROGRAMS, out=tmp_path / name)
        assert path == tmp_path / name / 'score' / 'summary.md'
        out[name] = {p.name: p.read_bytes() for p in sorted(path.parent.iterdir())}
    assert out['one'] == out['two'] and checked == ['fx', 'fx']
    assert set(out['one']) == {'score.jsonl', 'metadata.json', 'summary.md'}
    rows, meta = score.read(tmp_path / 'one')
    # One row per tool and question, in the tools' table order; def takes no rare term.
    assert [(r['id'], r['tool']) for r in rows] == [
        (qid, tool) for qid in ('s1', 'r1', 'm1') for tool in results.TOOLS
        if not (qid == 'r1' and tool == 'codecite-def')]
    assert rows[2]['rank'] == 2 and rows[2]['repo'] == 'fx'  # rg -l: b.rs is second
    assert meta == {'pins': [{'repo': 'fx', 'commit': 'c' * 40}],
                    'versions': {'rg': 'ripgrep 15.1.0'}}
    assert 'date' not in ''.join(meta) and all('ms' not in r for r in rows)
