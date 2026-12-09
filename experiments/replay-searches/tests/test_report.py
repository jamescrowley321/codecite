"""The scorecard from per-intent results."""

import json

from replay_searches import report


def row(kind, agent, codecite, grep, arm='baseline', pattern='p'):
    return dict(task='replay-x', model='m', arm=arm, kind=kind, pattern=pattern, paths=[''],
                labels=['a.py'], agent_rank=agent, codecite_rank=codecite, grep_rank=grep,
                agent_files=3)


def test_better_counts_only_the_top_ten():
    assert report.better(1, 2) == 1
    assert report.better(11, None) == 0
    assert report.better(None, 3) == -1


def test_scorecard_pools_searches_apart_from_reads(tmp_path):
    rows = [row('grep', 5, 1, None), row('grep', 5, 1, None), row('bash-find', 1, None, 2),
            row('read', 1, 1, 1)]
    (tmp_path / 'replay-x.jsonl').write_text(''.join(json.dumps(r) + '\n' for r in rows))
    card = report.scorecard(tmp_path)
    assert '| all arms | 3 | 0.33 | 1.00 |' in card
    assert '| distinct intents | 2 |' in card
    assert '| 1.00 | 3 |' in card
    assert "| agent's tool (rg) | 2 | 1 | 0 | 0 |" in card
    assert '| read | 1 |' in card


def test_grouped_sorts_none_after_strings():
    rows = [dict(arm=None), dict(arm='baseline'), dict(arm='assist')]
    assert [k for k, _ in report.grouped(rows, lambda r: r['arm'])] == [
        'assist', 'baseline', None]
