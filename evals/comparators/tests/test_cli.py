"""The report a comparator run writes: codecite-bench's `--json` shape, scored as it scores."""

import json
from pathlib import Path

from side_by_side import questions, tools

from codecite_comparators import cli


def q(id_, cls='history-title'):
    return questions.Question('history', 'r', id_, cls, f'text {id_}', ('a.py',))


def test_a_rank_counts_only_inside_the_first_ten_and_only_for_a_clean_call():
    assert cli.rank(dict(answer_at=1, error=None)) == 1
    assert cli.rank(dict(answer_at=10, error=None)) == 10
    assert cli.rank(dict(answer_at=11, error=None)) is None
    assert cli.rank(dict(answer_at=None, error=None)) is None
    assert cli.rank(dict(answer_at=1, error='exit 2: boom')) is None


def test_scores_match_codecite_bench():
    outcomes = [dict(rank=1), dict(rank=2), dict(rank=None), dict(rank=None)]
    assert cli.scores(outcomes) == dict(
        queries=4, recall_at_1=0.25, recall_at_10=0.5, mrr=(1 + 0.5) / 4
    )
    assert cli.scores([])['queries'] == 0


def test_the_report_has_the_bench_shape_and_says_where_it_came_from():
    outcomes = [
        cli.outcome(q('x'), dict(answer_at=2, error=None, files=['b.py', 'a.py'])),
        cli.outcome(q('y', 'history-issue'), None),
    ]
    assert outcomes[0] == {
        'id': 'x',
        'class': 'history-title',
        'text': 'text x',
        'rank': 2,
        'top': 'b.py',
    }
    assert outcomes[1]['rank'] is None and outcomes[1]['top'] is None
    data = cli.report(
        'zoekt', 'zoekt v0', 'history', 'r', 'abc1234', 'f' * 64, outcomes, 0, '2026-12-12'
    )
    assert data['engine'] == 'zoekt'
    assert sorted(data['classes']) == ['history-issue', 'history-title']
    assert data['groups']['history']['queries'] == 2
    assert data['all']['recall_at_10'] == 0.5
    assert {'version', 'date', 'commit', 'queries_sha256'} <= data.keys()
    json.dumps(data)


def test_comparator_names_split_cleanly_from_the_repository_in_a_file_name():
    assert {'zoekt', 'semble'} <= set(cli.TOOLS)
    assert not any(t.startswith('codecite') or '-' in t for t in cli.TOOLS)
    assert set(cli.TOOLS) <= set(tools.ADAPTERS)


def test_reports_go_beside_each_benchmarks_own_results():
    history, describe = cli.BENCHES['history'], cli.BENCHES['describe']
    assert (history[0] / 'blind-peer-review' / 'queries.toml').is_file()
    assert history[1] == Path(history[0]) / 'results'
    # Not describe/results: codecite-bench reads every JSON there as its own report.
    assert describe[1].name == 'comparators'
