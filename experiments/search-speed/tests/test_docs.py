"""The docs section: generated from the results, spliced between markers, checked for drift."""

from pathlib import Path

import pytest

from search_speed import docs, results

ROOT = Path(__file__).resolve().parents[3]
RESULTS = Path(__file__).resolve().parents[1] / 'results'

MACHINE = dict(cpu='Test CPU 9000', threads=8, memory_gb=32, os='Linux 6.0')


def call(repo, tool, cls, state, ms, bytes_=100, rnd=1):
    return dict(repo=repo, id='q', tool=tool, state=state, round=rnd, ms=ms, bytes=bytes_,
                lines=1, exit=0, **{'class': cls})


def meta(*repos, machine=MACHINE, when='2026-12-03T06:00:00+00:00'):
    return {'repos': {r: dict(commit='c', measured_at=when, machine=machine,
                              versions={'rg': 'ripgrep 15.1.0', 'git': 'git version 2.34.1'})
                      for r in repos}}


def fixture_calls():
    rows = []
    for state, (d, rg, gg, s, g) in {'warm': (3.5, 96.0, 300.0, 50.0, 400.0),
                                     'hot': (1.2, None, None, 1.5, 2.0),
                                     'cold': (28.0, 1030.5, 788.0, 1800.0, 13600.0)}.items():
        for cls in ('exact-symbol', 'miss', 'broad-term'):
            if cls != 'broad-term':
                rows.append(call('linux', 'codecite-def', cls, state, d, bytes_=250))
            rows.append(call('linux', 'codecite-search', cls, state, s, bytes_=700))
            rows.append(call('linux', 'codecite-grep', cls, state, g, bytes_=600))
            if rg is not None:
                rows.append(call('linux', 'rg-n', cls, state, rg, bytes_=18000))
                rows.append(call('linux', 'rg-l', cls, state, rg, bytes_=900))
                rows.append(call('linux', 'git-grep', cls, state, gg, bytes_=18000))
    for state, (d, s, gg, rg) in {'warm': (3.1, 4.3, 4.0, 5.6),
                                  'cold': (17.6, 23.9, 11.8, 16.4)}.items():
        for cls in ('exact-symbol', 'miss'):
            rows.append(call('codecite', 'codecite-def', cls, state, d))
            rows.append(call('codecite', 'codecite-search', cls, state, s))
            rows.append(call('codecite', 'git-grep', cls, state, gg))
            rows.append(call('codecite', 'rg-n', cls, state, rg))
    # Round 0 is untimed and never counts.
    rows.append(call('linux', 'codecite-def', 'exact-symbol', 'warm', 99999.0, rnd=0))
    return rows


def test_section_names_machine_date_versions_and_the_command():
    text = docs.section(fixture_calls(), meta('linux', 'codecite'))
    assert 'Test CPU 9000, 8 threads, 32 GB of memory, Linux 6.0' in text
    assert '2026-12-03' in text
    assert 'ripgrep 15.1.0' in text and 'git version 2.34.1' in text
    assert 'uv run search-speed docs' in text


def test_definition_table_shows_large_repos_with_thousands_separators():
    text = docs.section(fixture_calls(), meta('linux', 'codecite'))
    row = next(line for line in text.splitlines() if line.startswith('| Linux |')
               and '28.0' in line)
    assert row == '| Linux | 3.5 | 1.2 | 28.0 | 96.0 | 1,030.5 | 788.0 |'
    assert '99999' not in text and '99,999' not in text


def test_losses_sit_in_the_same_section_as_the_wins():
    text = docs.section(fixture_calls(), meta('linux', 'codecite'))
    wins = text.index('Finding a definition')
    losses = text.index('Where codecite loses')
    assert wins < losses
    loss_text = text[losses:]
    # Cold search on a large repository, cold anything on a small one, and grep against rg.
    assert '| Linux | 1,800.0 | 1,030.5 | 788.0 |' in loss_text
    assert '| codecite | 17.6 | 23.9 | 11.8 | 16.4 |' in loss_text
    assert '| Linux | 400.0 | 13,600.0 | 96.0 | 1,030.5 |' in loss_text


def test_output_size_table_covers_every_repo_measured():
    text = docs.section(fixture_calls(), meta('linux', 'codecite'))
    assert '| Linux | 700 | 250 | 18,000 | 900 |' in text
    assert '| codecite | 100 | 100 | 100 | — |' in text


def test_two_machines_are_both_named():
    m = meta('linux')
    m['repos'].update(meta('codecite', machine=dict(MACHINE, cpu='Other CPU'))['repos'])
    text = docs.section(fixture_calls(), m)
    assert 'Test CPU 9000' in text and 'Other CPU' in text


def test_a_repo_without_a_machine_is_refused():
    m = meta('linux')
    del m['repos']['linux']['machine']
    with pytest.raises(docs.DocsError, match='machine'):
        docs.section(fixture_calls(), m)


def test_splice_replaces_only_between_the_markers():
    doc = f'before\n{docs.BEGIN}\nold\n{docs.END}\nafter\n'
    assert docs.splice(doc, 'new\n') == f'before\n{docs.BEGIN}\nnew\n{docs.END}\nafter\n'


@pytest.mark.parametrize('doc', ['no markers\n', f'{docs.BEGIN}\nonly a start\n',
                                 f'{docs.BEGIN}\n{docs.END}\n{docs.BEGIN}\n{docs.END}\n'])
def test_splice_refuses_missing_or_repeated_markers(doc):
    with pytest.raises(docs.DocsError):
        docs.splice(doc, 'x\n')


def test_the_committed_page_matches_the_committed_results():
    # A rerun that changes results/ without `search-speed docs` fails here.
    page = (ROOT / 'docs/comparison.md').read_text()
    want = docs.splice(page, docs.section(results.read_calls(RESULTS),
                                          docs.read_meta(RESULTS)))
    assert page == want, 'run `uv run search-speed docs` in experiments/search-speed'


def test_no_timed_calls_is_refused_rather_than_writing_empty_tables():
    # A mistyped --results directory must not replace the page's numbers.
    with pytest.raises(docs.DocsError, match='no timed calls'):
        docs.section([], {'repos': {}})


def test_splice_refuses_markers_in_reverse_order():
    with pytest.raises(docs.DocsError, match='before'):
        docs.splice(f'{docs.END}\nx\n{docs.BEGIN}\n', 'y\n')


def test_a_repo_without_a_measured_date_is_refused():
    m = meta('linux', 'codecite')
    del m['repos']['linux']['measured_at']
    with pytest.raises(docs.DocsError, match='date'):
        docs.section(fixture_calls(), m)


def test_a_repo_without_tool_versions_is_refused():
    m = meta('linux', 'codecite')
    for entry in m['repos'].values():
        entry['versions'] = {}
    with pytest.raises(docs.DocsError, match='version'):
        docs.section(fixture_calls(), m)


def test_malformed_metadata_is_a_docs_error(tmp_path):
    (tmp_path / 'metadata.json').write_text('{not json')
    with pytest.raises(docs.DocsError, match='metadata.json'):
        docs.read_meta(tmp_path)


def test_unknown_threads_or_memory_are_left_out_not_printed_as_none():
    text = docs.machine_text(dict(MACHINE, threads=None, memory_gb=None))
    assert 'None' not in text
    assert text == 'Test CPU 9000, Linux 6.0'


def test_three_dates_read_as_a_range():
    m = meta('linux', when='2026-12-01T06:00:00+00:00')
    m['repos'].update(meta('codecite', when='2026-12-03T06:00:00+00:00')['repos'])
    m['repos'].update(meta('keycloak', when='2026-12-02T06:00:00+00:00')['repos'])
    calls = fixture_calls() + [call('keycloak', 'rg-n', 'miss', 'warm', 50.0)]
    text = docs.section(calls, m)
    assert 'Measured 2026-12-01 to 2026-12-03' in text


def test_two_machines_say_which_repository_ran_on_which():
    m = meta('linux')
    m['repos'].update(meta('codecite', machine=dict(MACHINE, cpu='Other CPU'))['repos'])
    text = docs.section(fixture_calls(), m)
    assert 'Test CPU 9000, 8 threads, 32 GB of memory, Linux 6.0 (Linux)' in text
    assert 'Other CPU, 8 threads, 32 GB of memory, Linux 6.0 (codecite)' in text


# Correctness beside time (#427).
def scored_calls():
    rows = []
    for repo in ('linux', 'codecite'):
        for state, ms in (('warm', 5.0), ('cold', 50.0), ('hot', 1.0)):
            for cls, right in (('exact-symbol', True), ('natural-language', False)):
                for tool in ('codecite-search', 'zoekt', 'rg-n'):
                    if state == 'hot' and tool == 'rg-n':
                        continue
                    rows.append(dict(call(repo, tool, cls, state, ms), right=right,
                                     answer_at=1 if right else None, files=1, error=None))
    return rows


def test_unscored_results_add_no_correctness_table():
    text = docs.section(fixture_calls(), meta('linux', 'codecite'))
    assert 'right, and how fast' not in text and 'Building the index' not in text


def test_scored_results_show_the_share_right_beside_the_time():
    index = {'linux': {'zoekt': dict(seconds=120.0, cpu_seconds=900.0, peak_rss_kb=1048576,
                                     bytes=3_000_000_000)}}
    text = docs.section(scored_calls(), meta('linux', 'codecite'), index)
    assert '**One-token questions: right, and how fast.**' in text
    assert '| tool | Linux | 1 small, pooled |' in text
    assert '| `zoekt` | 100% · 5.0 | 100% · 5.0 |' in text
    assert '**Natural-language questions: right, and how fast.**' in text
    assert '| `codecite-search` | 0% · 5.0 | 0% · 5.0 |' in text
    assert '| `zoekt` | 50.0 / 5.0 / 1.0 |' in text
    assert '| `zoekt` | 120 s · 3,000 MB · 1,024 MB RSS |' in text


def test_median_bytes_skips_calls_that_never_ran():
    rows = [dict(repo='fx', tool='codanna', state='warm', bytes=None),
            dict(repo='fx', tool='codanna', state='warm', bytes=40)]
    assert docs.median_bytes(rows, 'fx', 'codanna') == 40
    assert docs.median_bytes(rows[:1], 'fx', 'codanna') is None


def test_results_from_before_the_time_limit_keep_their_sentence():
    text = docs.section(fixture_calls(), meta('linux', 'codecite'))
    assert 'each repository after a quiet wait' in text
    assert 'Each number is the p50 of the timed rounds: cold evicts' in text


def test_a_time_limited_run_claims_no_fixed_number_of_rounds():
    data = meta('linux', 'codecite')
    stopped = 'stopped in round 2 of 5: its 70 s share of the time limit was spent'
    data['repos']['linux'].update(time_limit=1800, steps={
        'warm': dict(rounds=5, completed=1, timed_calls=40, stopped=stopped),
        'cold': dict(rounds=1, completed=0, timed_calls=9, stopped=stopped)})
    data['repos']['codecite'].update(time_limit=1800, steps={
        'warm': dict(rounds=5, completed=5, timed_calls=60)})
    text = docs.section(fixture_calls(), data)
    assert 'after one quiet-machine check per run' in text
    assert 'each repository after a quiet wait' not in text
    assert 'p50 of the timed rounds' not in text
    assert ('The run was held to 1800 s, shared among its repository-and-state steps, so a '
            'step stops when its share is spent: 2 of 3 steps stopped before their cap, and a '
            'step completed 0 to 5 timed rounds. Each number is the p50 of the timed calls its '
            'step made, counted in the `calls` column of `summary.md`; cold evicts') in text


def test_mixed_results_name_which_repositories_follow_which_method():
    # Linux remeasured under the time limit on top of older results for codecite.
    data = meta('linux', 'codecite')
    data['repos']['linux'].update(time_limit=1800, steps={
        'warm': dict(rounds=5, completed=2, timed_calls=40,
                     stopped='stopped in round 3 of 5: its 70 s share of the time limit was '
                             'spent'),
        'cold': dict(rounds=1, completed=1, timed_calls=20)})
    text = docs.section(fixture_calls(), data)
    assert ('Linux after one quiet-machine check per run and codecite each after a quiet '
            'wait, against') in text
    assert ('For Linux: the run was held to 1800 s, shared among its repository-and-state '
            'steps, so a step stops when its share is spent: 1 of 2 steps stopped before their '
            'cap, and a step completed 1 to 2 timed rounds, so each number is the p50 of the '
            'timed calls its step made, counted in the `calls` column of `summary.md`. For '
            'codecite, measured before runs had a time limit, each number is the p50 of a '
            'fixed number of timed rounds. In every case cold evicts') in text
