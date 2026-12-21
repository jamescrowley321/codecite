"""Unit tests for the per-repository merges and the summary tables."""

import json

from search_speed import results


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


def test_merge_metadata_keeps_the_skip_reasons_of_states_not_measured_now(tmp_path):
    path = tmp_path / 'metadata.json'
    first = dict(rounds={'warm': 2, 'cold': 2}, skipped={
        'ck': 'index failed', 'semble (warm)': 'stopped at round 1: over its 600 s budget',
        'semble (cold)': 'stopped at round 0: a call timed out after 60 s'})
    results.merge_metadata(path, 'fx', first, ['warm', 'cold'])
    # Cold alone, measured again: its reasons are this run's, warm's stay with warm's rows.
    results.merge_metadata(path, 'fx', dict(rounds={'cold': 2}, skipped={}), ['cold'])
    assert json.loads(path.read_text())['repos']['fx']['skipped'] == {
        'semble (warm)': 'stopped at round 1: over its 600 s budget'}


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


# Scored calls (#427).
def scored(tool, cls, state, ms, right, error=None, repo='fx'):
    return dict(call(tool, cls, state, ms, repo=repo), right=right, answer_at=1 if right else None,
                files=1, error=error)


def test_replace_calls_keeps_tools_not_measured(tmp_path):
    results.replace_calls(tmp_path, 'fx', ['warm'], [call('rg-n', 'miss', 'warm', 1.0),
                                                     call('zoekt', 'miss', 'warm', 2.0)])
    results.replace_calls(tmp_path, 'fx', ['warm'], [call('zoekt', 'miss', 'warm', 3.0)],
                          ['zoekt'])
    rows = results.read_jsonl(tmp_path / 'calls-fx.jsonl')
    assert sorted((r['tool'], r['ms']) for r in rows) == [('rg-n', 1.0), ('zoekt', 3.0)]


def test_headline_table_shows_the_share_right_and_leaves_failures_out_of_latency():
    mine = [scored('zoekt', 'miss', 'warm', 2.0, True),
            scored('zoekt', 'miss', 'warm', 4.0, False),
            scored('codanna', 'natural-language', 'warm', 900.0, False, error='exit 2'),
            scored('codanna', 'natural-language', 'warm', 100.0, True)]
    lines = results.headline_table(mine)
    assert lines[0].endswith('| right | failed |')
    assert '| zoekt | warm | 2 | 3.0 | 4.0 | 100 | 50% | 0 |' in lines
    assert '| codanna | warm | 2 | 100.0 | 100.0 | 100 | 50% | 1 |' in lines


def test_unscored_results_keep_their_old_tables():
    lines = results.headline_table([call('rg-n', 'miss', 'warm', 1.0)])
    assert lines[0] == '| tool | state | calls | p50 ms | p95 ms | median bytes |'


def test_right_table_per_class():
    mine = [scored('rg-n', 'exact-symbol', 'warm', 1.0, True),
            scored('rg-n', 'natural-language', 'cold', 1.0, False),
            scored('codecite-search', 'natural-language', 'warm', 1.0, True)]
    lines = results.right_table(mine)
    assert lines[0] == '| class | rg-n | codecite-search |'
    assert '| exact-symbol | 100% | — |' in lines
    assert '| natural-language | 0% | 100% |' in lines


def test_summary_has_index_cost_and_share_right(tmp_path):
    results.replace_calls(tmp_path, 'fx', ['warm'], [scored('zoekt', 'miss', 'warm', 2.0, True)])
    (tmp_path / 'index.json').write_text(json.dumps({'fx': {
        'zoekt': dict(seconds=1.5, cpu_seconds=3.0, peak_rss_kb=204800, bytes=2_500_000),
        'codanna': dict(seconds=0.0, cpu_seconds=0.0, peak_rss_kb=0, error='exit 1: no glibc')}}))
    text = results.write_summary(tmp_path).read_text()
    assert '### Share right by question class' in text
    assert '| zoekt | 1.5 | 3 | 200 | 2.5 |' in text
    assert '| codanna | failed: exit 1: no glibc | | | |' in text


def test_merge_metadata_of_a_tool_subset_keeps_the_other_tools(tmp_path):
    path = tmp_path / 'metadata.json'
    full = dict(commit='a', measured_at='t1', rounds={'hot': 2},
                versions={'codecite': '1', 'codegraph': '2', 'zoekt': '3'},
                skipped={'codanna': 'not installed: codanna', 'zoekt (hot)': 'not installed'},
                server_peak_rss_kb={'codecite': 100, 'codegraph': 200})
    results.merge_metadata(path, 'fx', full, ['hot'])
    subset = dict(commit='a', measured_at='t2', rounds={'hot': 2}, versions={'zoekt': '4'},
                  skipped={}, server_peak_rss_kb={'zoekt': 50})
    results.merge_metadata(path, 'fx', subset, ['hot'], tools=['zoekt'])
    meta = json.loads(path.read_text())['repos']['fx']
    assert meta['versions'] == {'codecite': '1', 'codegraph': '2', 'zoekt': '4'}
    assert meta['skipped'] == {'codanna': 'not installed: codanna'}
    assert meta['server_peak_rss_kb'] == {'codecite': 100, 'codegraph': 200, 'zoekt': 50}
    assert meta['measured_at'] == 't2'
    # A run without the hot state started no server: the peak RSS stays.
    results.merge_metadata(path, 'fx', dict(subset, rounds={'warm': 1}, server_peak_rss_kb={}),
                           ['warm'])
    assert json.loads(path.read_text())['repos']['fx']['server_peak_rss_kb']['codecite'] == 100


def test_summary_names_the_tools_skipped_or_stopped_early(tmp_path):
    # semble stopped in the untimed round 0, so it has no timed row: the summary still says so.
    rows = [call('rg-n', 'miss', 'warm', 1.0),
            dict(call('semble', 'miss', 'warm', None), round=0, error='timed out after 60 s')]
    results.write_jsonl(tmp_path / 'calls-fx.jsonl', rows)
    results.merge_metadata(tmp_path / 'metadata.json', 'fx', dict(rounds={'warm': 1}, skipped={
        'semble (warm)': 'stopped at round 0: a call timed out after 60 s'}), ['warm'])
    text = results.write_summary(tmp_path).read_text()
    assert '| semble |' not in text
    assert ('Skipped or stopped early:\n\n'
            '- semble (warm): stopped at round 0: a call timed out after 60 s') in text


def test_headline_table_with_failed_hot_calls():
    failed = dict(call('codegraph-explore', 'exact-symbol', 'hot', None), bytes=None,
                  error='server call failed', right=False)
    lines = results.headline_table([failed, dict(failed, round=2)])
    assert lines[2].startswith('| codegraph-explore | hot | 2 | — | — | — |')
    mixed = results.headline_table([failed, call('codegraph-explore', 'exact-symbol', 'hot',
                                                 3.0, bytes_=40)])
    assert '| 40 |' in mixed[2]


def test_metadata_keeps_the_steps_of_states_not_measured_now(tmp_path):
    path = tmp_path / 'metadata.json'
    warm = dict(rounds=5, completed=5, timed_calls=60, seconds=20.0, share_seconds=70.0)
    cold = dict(rounds=3, completed=1, timed_calls=17, seconds=70.0, share_seconds=70.0,
                stopped='stopped in round 2 of 3: its 70 s share of the time limit was spent')
    results.merge_metadata(path, 'fx', dict(rounds={'warm': 5, 'cold': 3}, time_limit=1800,
                                            steps={'warm': warm, 'cold': cold}),
                           ['warm', 'cold'])
    again = dict(cold, completed=3, timed_calls=36)
    results.merge_metadata(path, 'fx', dict(rounds={'cold': 3}, steps={'cold': again}), ['cold'])
    assert json.loads(path.read_text())['repos']['fx']['steps'] == {'warm': warm, 'cold': again}


def test_summary_says_how_far_each_step_got_and_what_each_number_rests_on(tmp_path):
    rows = [call('rg-n', 'miss', 'warm', 1.0, rnd=r) for r in (0, 1, 2)]
    rows += [call('rg-n', 'miss', 'cold', 9.0)]
    results.write_jsonl(tmp_path / 'calls-fx.jsonl', rows)
    results.merge_metadata(tmp_path / 'metadata.json', 'fx', dict(
        rounds={'warm': 5, 'cold': 3}, time_limit=1800, steps={
            'warm': dict(rounds=5, completed=2, timed_calls=2, seconds=70.0, share_seconds=70.0,
                         stopped='stopped in round 3 of 5: its 70 s share of the time limit '
                                 'was spent'),
            'cold': dict(rounds=3, completed=3, timed_calls=1, seconds=12.5,
                         share_seconds=80.0, tools=['rg-n'])}), ['warm', 'cold'])
    text = results.write_summary(tmp_path).read_text()
    # The table counts the timed calls behind each number: two warm (round 0 is untimed).
    assert '| rg-n | warm | 2 | 1.0 |' in text and '| rg-n | cold | 1 | 9.0 |' in text
    assert ('Timed rounds, completed of the most allowed (the run had a 1800 s time limit, '
            'shared among its steps):\n\n'
            '- warm: 2 of 5, 2 timed calls in 70 of 70 s; stopped in round 3 of 5: its 70 s '
            'share of the time limit was spent\n'
            '- cold: 3 of 3, 1 timed calls in 12.5 of 80 s (rg-n only)\n') in text


def test_results_from_before_the_time_limit_still_summarize(tmp_path):
    results.write_jsonl(tmp_path / 'calls-fx.jsonl', [call('rg-n', 'miss', 'warm', 1.0)])
    results.merge_metadata(tmp_path / 'metadata.json', 'fx', dict(rounds={'warm': 10}), ['warm'])
    text = results.write_summary(tmp_path).read_text()
    assert '| rg-n | warm | 1 | 1.0 |' in text and 'Timed rounds' not in text
    assert results.read_steps(tmp_path) == {}
