"""Unit tests for the per-repository merges and the summary tables."""

import json

from cli_vs_rg import results


def call(tool, cls, state, ms, rnd=1, bytes_=100, repo='fx', qid='q'):
    return dict(repo=repo, id=qid, tool=tool, state=state, round=rnd, ms=ms, bytes=bytes_,
                lines=1, exit=0, **{'class': cls})


# Statistics.
def test_p95_nearest_rank():
    assert results.p95(list(range(1, 21))) == 19
    assert results.p95([5.0]) == 5.0
    assert results.p95([3, 1, 2]) == 3


def test_p50_median():
    assert results.p50([1, 3, 2]) == 2
    assert results.p50([1, 2, 3, 4]) == 2.5


# Per-repository merges.
def test_merge_jsonl_replaces_only_the_named_repos(tmp_path):
    path = tmp_path / 'index.jsonl'
    results.merge_jsonl(path, ['linux', 'codecite'], [{'repo': 'linux', 'n': 1},
                                                      {'repo': 'codecite', 'n': 1}])
    results.merge_jsonl(path, ['linux'], [{'repo': 'linux', 'n': 2}])
    rows = results.read_jsonl(path)
    # Ordered as REPOS: codecite before linux.
    assert rows == [{'repo': 'codecite', 'n': 1}, {'repo': 'linux', 'n': 2}]


def test_merge_json_list(tmp_path):
    path = tmp_path / 'questions-check.json'
    results.merge_json_list(path, ['keycloak', 'linux'], [{'repo': 'keycloak', 'id': 'a'},
                                                          {'repo': 'linux', 'id': 'b'}])
    results.merge_json_list(path, ['keycloak'], [{'repo': 'keycloak', 'id': 'c'}])
    assert json.loads(path.read_text()) == [{'repo': 'keycloak', 'id': 'c'},
                                            {'repo': 'linux', 'id': 'b'}]


def test_replace_calls_keeps_states_not_measured(tmp_path):
    results.replace_calls(tmp_path, 'fx', ['warm', 'cold'],
                          [call('rg-n', 'miss', 'warm', 1.0), call('rg-n', 'miss', 'cold', 9.0)])
    results.replace_calls(tmp_path, 'fx', ['cold'], [call('rg-n', 'miss', 'cold', 7.0)])
    rows = results.read_jsonl(tmp_path / 'calls-fx.jsonl')
    assert [(r['state'], r['ms']) for r in rows] == [('warm', 1.0), ('cold', 7.0)]


def test_a_subset_run_leaves_other_repos_calls(tmp_path):
    results.replace_calls(tmp_path, 'codecite', ['warm'], [call('rg-n', 'miss', 'warm', 1.0,
                                                                repo='codecite')])
    results.replace_calls(tmp_path, 'linux', ['warm'], [call('rg-n', 'miss', 'warm', 50.0,
                                                             repo='linux')])
    results.replace_calls(tmp_path, 'linux', ['warm'], [call('rg-n', 'miss', 'warm', 60.0,
                                                             repo='linux')])
    calls = results.read_calls(tmp_path)
    assert sorted((c['repo'], c['ms']) for c in calls) == [('codecite', 1.0), ('linux', 60.0)]
    text = results.write_summary(tmp_path).read_text()
    assert '## codecite' in text and '| rg-n | warm | 1 | 60.0 | 60.0 | 100 |' in text


def test_merge_metadata_per_repo(tmp_path):
    path = tmp_path / 'metadata.json'
    results.merge_metadata(path, 'linux', {'commit': 'a', 'rounds': {'warm': 10, 'cold': 3}},
                           ['warm', 'cold'])
    results.merge_metadata(path, 'codecite', {'commit': 'b', 'rounds': {'warm': 10}}, ['warm'])
    # Remeasuring Linux cold keeps its warm rounds.
    results.merge_metadata(path, 'linux', {'commit': 'c', 'rounds': {'cold': 2}}, ['cold'])
    meta = json.loads(path.read_text())
    assert list(meta['repos']) == ['codecite', 'linux']
    assert meta['repos']['linux'] == {'commit': 'c', 'rounds': {'warm': 10, 'cold': 2}}
    assert meta['repos']['codecite']['commit'] == 'b'


def test_read_calls_reads_only_jsonl(tmp_path):
    results.write_jsonl(tmp_path / 'calls-fx.jsonl', [call('rg-n', 'miss', 'warm', 1.0)])
    (tmp_path / 'calls-fx.jsonl.gz').write_bytes(b'not read')
    assert len(results.read_calls(tmp_path)) == 1


# Summary tables.
CALLS = [
    call('rg-n', 'exact-symbol', 'warm', 4.0, bytes_=50),
    call('codecite-search', 'exact-symbol', 'warm', 9.0, bytes_=400),
    call('codecite-def', 'exact-symbol', 'warm', 6.0, bytes_=80),
    # Round 0 is untimed: never in a summary.
    call('rg-n', 'exact-symbol', 'warm', 900.0, rnd=0),
]


def test_table_and_rg_wins():
    assert results.summarize_calls(CALLS) == '\n'.join([
        '## fx',
        '',
        '| tool | state | calls | p50 ms | p95 ms | median bytes |',
        '| --- | --- | ---: | ---: | ---: | ---: |',
        '| rg-n | warm | 1 | 4.0 | 4.0 | 50 |',
        '| codecite-search | warm | 1 | 9.0 | 9.0 | 400 |',
        '| codecite-def | warm | 1 | 6.0 | 6.0 | 80 |',
        '',
        'Where rg or git grep has a lower p50 than every codecite command:',
        '',
        '- exact-symbol, warm: rg-n 4.0 ms; best codecite codecite-def 6.0 ms',
        '',
    ])


def test_no_wins():
    text = results.summarize_calls([call('rg-n', 'miss', 'cold', 8.0),
                                    call('codecite-grep', 'miss', 'cold', 5.0)])
    assert '| rg-n | cold | 1 | 8.0 | 8.0 | 100 |' in text
    assert 'Where rg or git grep has a lower p50 than every codecite command: none.' in text


def test_hot_codecite_is_held_to_warm_grep():
    calls = [call('rg-n', 'miss', 'warm', 4.0), call('codecite-def', 'miss', 'warm', 9.0),
             call('codecite-def', 'miss', 'hot', 3.0), call('codecite-grep', 'miss', 'hot', 5.0)]
    wins = results.grep_wins(calls)
    assert wins == ['- miss, warm: rg-n 4.0 ms; best codecite codecite-def 9.0 ms']
    calls[2] = call('codecite-def', 'miss', 'hot', 4.5)
    calls[3] = call('codecite-grep', 'miss', 'hot', 4.6)
    assert results.grep_wins(calls)[1] == (
        '- miss, hot (rg and git grep warm): rg-n 4.0 ms; best codecite codecite-def 4.5 ms')


def test_repos_in_bench_order_and_states_warm_hot_cold():
    calls = [call('codecite-def', 'miss', 'cold', 2.0, repo='linux'),
             call('codecite-def', 'miss', 'hot', 1.0, repo='linux'),
             call('codecite-def', 'miss', 'warm', 1.0, repo='linux'),
             call('rg-n', 'miss', 'warm', 1.0, repo='codecite')]
    text = results.summarize_calls(calls)
    assert text.index('## codecite') < text.index('## linux')
    linux = text.index('## linux')
    warm = text.index('| codecite-def | warm |', linux)
    hot = text.index('| codecite-def | hot |', linux)
    cold = text.index('| codecite-def | cold |', linux)
    assert warm < hot < cold


def test_class_table_only_for_large_repos():
    calls = [call('rg-n', 'miss', 'warm', 110.0, repo='linux'),
             call('codecite-grep', 'miss', 'warm', 1968.0, repo='linux'),
             call('codecite-grep', 'miss', 'hot', 1500.0, repo='linux'),
             call('rg-n', 'broad-term', 'cold', 800.0, repo='linux'),
             call('rg-n', 'miss', 'warm', 5.0, repo='codecite')]
    text = results.summarize_calls(calls)
    small = text[:text.index('## linux')]
    assert 'by question class' not in small
    assert '\n'.join([
        '### p50 ms by question class',
        '',
        '| class | state | rg-n | codecite-grep |',
        '| --- | --- | ---: | ---: |',
        '| broad-term | cold | 800.0 | — |',
        '| miss | warm | 110.0 | 1968.0 |',
        '| miss | hot | — | 1500.0 |',
    ]) in text
