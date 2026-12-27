"""The docs section: generated from the results, spliced between markers, checked for drift."""

import json
import math
from pathlib import Path

import pytest

from search_speed import docs, paired, results

ROOT = Path(__file__).resolve().parents[3]
RESULTS = Path(__file__).resolve().parents[1] / 'results'

MACHINE = dict(cpu='CPU', threads=2, memory_gb=4, os='Linux 6')
QUESTIONS = [(f'q{i}', 'exact-symbol') for i in range(6)] + [('q6', 'rare-term')]
# Per (state, tool): ms on every question. codecite search is 80 ms behind rg warm; cold it
# is ahead on half the questions and behind on the other half.
TIMES = {
    'warm': {'codecite-search': 20.0, 'codecite-def': 4.0, 'rg-l': 100.0, 'git-grep-l': 1300.5,
             'zoekt': 30.0},
    'cold': {'codecite-search': 500.0, 'codecite-def': 30.0, 'rg-l': 500.0, 'git-grep-l': 800.0,
             'zoekt': 90.0},
    'server': {'codecite-search': 15.0, 'codecite-def': 1.0, 'zoekt': 9.0},
}


def calls(repo='linux', rounds=2):
    rows = []
    for state, tools in TIMES.items():
        for rnd in range(0 if state != 'cold' else 1, rounds + 1):
            for i, (qid, cls) in enumerate(QUESTIONS):
                for tool, ms in tools.items():
                    if tool == 'codecite-def' and cls == 'rare-term':
                        continue
                    if state == 'cold' and tool == 'codecite-search':
                        ms += 50 if i % 2 else -50
                    # Round 0 is untimed and never counts.
                    rows.append(dict(repo=repo, id=qid, tool=tool, state=state, round=rnd,
                                     ms=99999.0 if rnd == 0 else ms, bytes=10, error=None,
                                     **{'class': cls}))
    return rows


def meta(repo='linux', rounds=2):
    return dict(plan='full', limit_seconds=1800, seconds=812.4,
                measured_at='2026-12-21T06:00:00+00:00', seed=42,
                order=['rg-l', 'zoekt', 'codecite-def', 'git-grep-l', 'codecite-search'],
                steps=[dict(repo=repo, state=state, rounds=rounds, seconds=12.5,
                            load_before=[0.1, 0.2, 0.3], load_after=[1.1, 0.4, 0.3])
                       for state in ('warm', 'server', 'cold')],
                load_start=[0.25, 0.2, 0.1], load_end=[2.5, 1.0, 0.5],
                pins=[dict(repo=repo, commit='c')],
                versions={'codecite': 'codecite 0.0.1', 'rg': 'ripgrep 15.1.0',
                          'git': 'git version 2.34.1', 'zoekt': 'zoekt v1'},
                machine=MACHINE, server_peak_rss_kb={})


def scored():
    rows = []
    for tool in results.TOOLS:
        rows.append(dict(repo='linux', id='s1', tool=tool, files=3, bytes=120, error=None,
                         rank=1 if tool.startswith('codecite') else 3,
                         **{'class': 'exact-symbol'}))
        rows.append(dict(repo='linux', id='m1', tool=tool, rank=None, bytes=0, error=None,
                         files=0, **{'class': 'miss'}))
        if tool != 'codecite-def':
            rows.append(dict(repo='linux', id='r1', tool=tool, files=2, bytes=40, rank=1,
                             error=None, **{'class': 'rare-term'}))
    rows.append(dict(repo='linux', id='s2', tool='zoekt', files=None, bytes=None, rank=None,
                     error='exit 2: boom', **{'class': 'exact-symbol'}))
    return rows


def write_results(out, rows=None, run_meta=None):
    """A results directory with a 30-minute run and a score pass, as the commands write them."""
    from search_speed import score
    results.write_run(out / 'full', calls() if rows is None else rows, run_meta or meta())
    results.write_jsonl(out / 'score' / 'score.jsonl', scored())
    results.write_json(out / 'score' / 'metadata.json', {'versions': {'rg': 'ripgrep 15.1.0'}})
    score.write_summary(out / 'score')
    return out


def section(tmp_path, **kwargs):
    return docs.section(write_results(tmp_path / 'results', **kwargs))


def row(text, start):
    return next(line for line in text.splitlines() if line.startswith(start))


def test_section_names_machine_date_versions_plan_and_seed(tmp_path):
    text = section(tmp_path)
    assert 'Measured 2026-12-21 (UTC) on CPU, 2 threads, 4 GB of memory, Linux 6' in text
    assert 'codecite 0.0.1, ripgrep 15.1.0, git version 2.34.1, zoekt v1' in text
    assert 'it took 812 s of its 1,800 s limit' in text
    assert 'the 1-minute load was 0.25 at the start and 2.50 at the end' in text
    assert ('Every step has a multiple of 8 timed rounds, over which, on every question, each '
            'program runs in each position equally often and directly follows each other '
            'program equally often (the tools were drawn as `rg -l`, `zoekt`, `codecite def`, '
            '`git grep -l`, `codecite search`; seed 42)') in text
    assert 'seed 42' in text
    assert ('`cd experiments/search-speed && uv run search-speed run --full`, then '
            '`uv run search-speed score && uv run search-speed docs`;') in text
    assert text.endswith('\n') and not text.endswith('\n\n')


def test_differences_are_paired_with_an_interval_and_a_verdict(tmp_path):
    text = section(tmp_path)
    warm = row(text, '| Linux | warm | `codecite search` |')
    assert warm.split(' | ')[3] == '7'
    assert '**faster**: −80.0 (−80.0 to −80.0)' in warm
    assert '**faster**: −1,280.5' in warm and '**faster**: −10.0' in warm
    # `codecite def` takes no rare term, so it rests on one question fewer.
    assert row(text, '| Linux | warm | `codecite def` |').split(' | ')[3] == '6'
    # Ahead on half the questions and behind on the other half: the interval spans zero.
    cold = row(text, '| Linux | cold | `codecite search` |')
    assert 'no difference: −50.0 (−50.0 to +50.0)' in cold
    assert '**slower**' in cold  # against zoekt, 90 ms


def test_each_tools_own_median_shows_its_questions_and_rounds(tmp_path):
    text = section(tmp_path)
    assert row(text, '| Linux | warm | 2 |') == (
        '| Linux | warm | 2 | 20.0 (7) | 4.0 (6) | 100.0 (7) | 1,300.5 (7) | 30.0 (7) | 0 |')


def test_a_failure_in_the_untimed_round_shows_in_every_table(tmp_path):
    rows = calls()
    for state in ('warm', 'server'):
        first = next(r for r in rows if r['round'] == 0 and r['state'] == state
                     and r['tool'] == 'zoekt')
        first.update(ms=None, error='exit 2: boom')
    write_results(tmp_path, rows=rows)
    text = docs.section(tmp_path)
    # Two rows of the paired table (search and def against zoekt), the medians and the servers.
    assert text.count('| 0 (+1 untimed) |') == 4


def test_the_server_state_is_its_own_table_compared_only_with_zoekt(tmp_path):
    text = section(tmp_path)
    server = row(text, '| Linux | 2 | 15.0 (7)')
    assert server == ('| Linux | 2 | 15.0 (7) | 1.0 (6) | 9.0 (7) | **slower**: +6.0 '
                      '(+6.0 to +6.0) | **faster**: −8.0 (−8.0 to −8.0) | 0 |')
    # No server row in the tables of the tools that start a process per call.
    assert '| Linux | server |' not in text
    assert 'a server is compared only with a server' in text


def test_a_failed_call_is_shown_as_a_failure_in_every_table(tmp_path):
    rows = calls()
    for r in rows:
        if r['tool'] == 'rg-l' and r['id'] == 'q0' and r['round'] > 0:
            r.update(ms=None, error='exit 2: boom')
    text = section(tmp_path, rows=rows)
    # Its question drops out of the pair and of rg's median; the failures are counted.
    assert row(text, '| Linux | warm | `codecite search` |').endswith('| 2 |')
    assert row(text, '| Linux | warm | 2 |').endswith('| 100.0 (6) | 1,300.5 (7) | 30.0 (7) '
                                                       '| 2 |')
    assert row(text, '| Linux | 2 | 15.0 (7)').endswith('| 0 |')
    summary = (tmp_path / 'results' / 'full' / 'summary.md').read_text()
    assert '| rg -l | 6 | 12 | 2 | 100.0 |' in summary
    assert '- rg -l, q0, round 1: exit 2: boom' in summary


def test_the_answers_come_from_the_score_pass_with_own_output_classes_apart(tmp_path):
    text = section(tmp_path)
    head, apart = text.split('Rare and broad terms are left out of that table')
    # zoekt: one answered at rank 3, one failed and left out of the mean.
    assert '| zoekt | 2 | 1 | 0.33 | 100% | 3 | 120 |' in head
    assert '| codecite search | 1 | 0 | 1.00 | 100% | 3 | 120 |' in head
    assert '| git grep -l | 1 | 0 | 1.00 | 100% | 2 | 40 |' in apart
    assert "`git grep -l -w -F`'s own output" in apart
    assert '| rg -l | 1 | 0 | 1 |' in apart  # the miss, answered with no file


def test_no_score_pass_adds_no_answers_table(tmp_path):
    out = write_results(tmp_path / 'results')
    (out / 'score' / 'score.jsonl').unlink()
    assert 'Are the answers there?' not in docs.section(out)


def test_index_cost_shows_the_five_tools_only(tmp_path):
    out = write_results(tmp_path / 'results')
    results.write_json(out / 'index.json', {'linux': {
        'codecite-search': dict(seconds=120.4, cpu_seconds=300, peak_rss_kb=2048000,
                                bytes=3_500_000_000),
        'zoekt': dict(error='killed', seconds=600, cpu_seconds=600, peak_rss_kb=1),
        'semble': dict(seconds=9, cpu_seconds=9, peak_rss_kb=1, bytes=1)}})
    text = docs.section(out)
    assert '| `codecite search` | 120 s · 3,500 MB · 2,000 MB RSS |' in text
    assert '| `zoekt` | failed |' in text and 'semble' not in text


def test_no_full_run_is_refused_rather_than_writing_empty_tables(tmp_path):
    # A mistyped --results directory must not replace the page's numbers.
    with pytest.raises(docs.DocsError, match='no 30-minute run'):
        docs.section(tmp_path)


def test_unknown_threads_or_memory_are_left_out_not_printed_as_none():
    assert docs.machine_text(dict(cpu='CPU', threads=None, memory_gb=None, os='Linux 6')) == (
        'CPU, Linux 6')


def test_splice_replaces_only_between_the_markers():
    doc = f'before\n{docs.BEGIN}\nold\n{docs.END}\nafter\n'
    assert docs.splice(doc, 'new\n') == f'before\n{docs.BEGIN}\nnew\n{docs.END}\nafter\n'


@pytest.mark.parametrize('doc', ['no markers\n', f'{docs.BEGIN}\nonly a start\n',
                                 f'{docs.BEGIN}\n{docs.END}\n{docs.BEGIN}\n{docs.END}\n'])
def test_splice_refuses_missing_or_repeated_markers(doc):
    with pytest.raises(docs.DocsError):
        docs.splice(doc, 'x\n')


def test_splice_refuses_markers_in_reverse_order():
    with pytest.raises(docs.DocsError, match='before'):
        docs.splice(f'{docs.END}\nx\n{docs.BEGIN}\n', 'y\n')


def test_the_site_numbers_are_each_tools_median_and_questions_warm_and_cold(tmp_path):
    data = json.loads(docs.site(write_results(tmp_path / 'results')))
    assert set(data) == {'linux'} and set(data['linux']) == {'warm', 'cold'}  # no server
    assert data['linux']['warm']['codecite-search'] == dict(median_ms=20.0, questions=7)
    assert data['linux']['warm']['codecite-def'] == dict(median_ms=4.0, questions=6)
    assert data['linux']['cold']['zoekt'] == dict(median_ms=90.0, questions=7)


def test_the_site_numbers_need_a_full_run(tmp_path):
    with pytest.raises(docs.DocsError, match='run --full'):
        docs.site(tmp_path)


def test_the_committed_site_numbers_match_the_committed_results():
    # The landing page reads this file; a rerun without `search-speed docs` fails here.
    assert (ROOT / 'website/src/data/search-speed.json').read_text() == docs.site(RESULTS), (
        'run `uv run search-speed docs` in experiments/search-speed')


def quoted_figures():
    """The committed 30-minute run's numbers that prose outside the generated block quotes:
    each tool's median ms per repository and state, its questions, and codecite search's
    verdict against each other tool."""
    rows, _meta = results.read_run(RESULTS / 'full')

    def line(repo, state, tool):
        return paired.tool_line(results.timed(rows, repo, state), tool)

    def ms(repo, state, tool, digits=0):
        # From the published one-decimal median, half up, as the landing page rounds it.
        shown = round(line(repo, state, tool)['median_ms'], 1)
        return f'{shown:.1f}' if digits else str(math.floor(shown + 0.5))

    def verdict(repo, state, theirs):
        return paired.difference(results.timed(rows, repo, state), 'codecite-search',
                                 theirs)['verdict']

    def p95(repo, kind):
        times = sorted(row['ms'] for row in results.timed(rows, repo, 'warm')
                       if row['tool'] == 'codecite-search' and row['class'] == kind
                       and row['error'] is None)
        assert times, f'no timed {kind} searches on {repo}'
        return f'{times[math.ceil(0.95 * len(times)) - 1]:.0f}'
    return line, ms, verdict, p95


def prose():
    """Every sentence in a hand-written doc that quotes a search-speed figure, built from the
    committed results, with the verdict its wording rests on."""
    line, ms, verdict, p95 = quoted_figures()
    warm, cold = ms('linux', 'warm', 'codecite-search'), ms('linux', 'cold', 'codecite-search')
    assert (line('linux', 'cold', 'codecite-search')['median_ms']
            > line('linux', 'cold', 'zoekt')['median_ms']), (
        "codecite search's cold Linux median is no longer above zoekt's: reword \"Cold on Linux "
        'it ties zoekt: its median is higher" in README.md and docs/why.md')
    cold_zoekt = (f"ties zoekt: its median is higher ({cold} ms against "
                  f"{ms('linux', 'cold', 'zoekt')} ms), but question by question neither is "
                  'clearly faster.')
    small_cold = (f"({ms('codecite', 'cold', 'rg-l')} ms and "
                  f"{ms('codecite', 'cold', 'git-grep-l')} ms against "
                  f"{ms('codecite', 'cold', 'codecite-search')} ms)")
    cold_s = f"{line('linux', 'cold', 'codecite-search')['median_ms'] / 1000:.1f}"
    sentences = {
        'README.md': [
            f'there `codecite search` takes {warm} ms warm on Linux.',
            f'`rg -l` and `git grep -l` beat `codecite search` {small_cold}',
            f"as a running server, zoekt beats it there ({ms('codecite', 'server', 'zoekt', 1)} "
            f"ms against {ms('codecite', 'server', 'codecite-search', 1)} ms).",
            f'Warm there it is no faster than either grep. Cold on Linux it {cold_zoekt}',
        ],
        'docs/why.md': [
            f'Cold on Linux, `codecite search` {cold_zoekt}',
            f'`rg` and `git grep` beat it {small_cold}.',
        ],
        'docs/how-it-works.md': [
            f"Over {line('linux', 'warm', 'codecite-search')['questions']} questions, a search "
            f'takes {warm} ms at the median with the file in the page cache and {cold} ms with '
            'the cache evicted',
            f"Over its {line('linux', 'warm', 'codecite-def')['questions']} questions, "
            f"`codecite def` takes {ms('linux', 'warm', 'codecite-def')} ms and "
            f"{ms('linux', 'cold', 'codecite-def')} ms",
            f'takes about {cold_s} s with a cold page cache',
        ],
        'docs/roadmap.md': [
            f'takes about {warm} ms with the corpus in the page cache and about {cold_s} s '
            'without it',
        ],
        'docs/design.md': [
            f"warm p95 is {p95('linux', 'exact-symbol')} ms for exact-symbol searches and "
            f"{p95('linux', 'natural-language')} ms for plain-English ones",
        ],
    }
    verdicts = {('linux', 'cold', 'zoekt'): 'no difference',
                ('codecite', 'warm', 'rg-l'): 'no difference',
                ('codecite', 'warm', 'git-grep-l'): 'no difference',
                ('codecite', 'cold', 'rg-l'): 'slower',
                ('codecite', 'cold', 'git-grep-l'): 'slower',
                ('codecite', 'server', 'zoekt'): 'slower'}
    return sentences, {key: (verdict(*key), want) for key, want in verdicts.items()}


@pytest.mark.parametrize('doc', ['README.md', 'docs/why.md', 'docs/how-it-works.md',
                                 'docs/roadmap.md', 'docs/design.md'])
def test_prose_that_quotes_a_figure_agrees_with_the_committed_results(doc):
    # A rerun that moves a figure fails here until the sentence is updated by hand.
    text = ' '.join((ROOT / doc).read_text().split())
    for sentence in prose()[0][doc]:
        assert sentence in text, f'{doc} should say: {sentence}'


def test_prose_verdicts_are_the_committed_results_verdicts():
    # "beats", "ties": the wording above rests on these. A flipped verdict needs new wording.
    for key, (got, want) in prose()[1].items():
        assert got == want, f'codecite search against {key}: {got}, the docs say {want}'


def test_the_committed_page_matches_the_committed_results():
    # A rerun that changes results/ without `search-speed docs` fails here.
    page = (ROOT / 'docs/comparison.md').read_text()
    assert page == docs.splice(page, docs.section(RESULTS)), (
        'run `uv run search-speed docs` in experiments/search-speed')


@pytest.mark.parametrize('plan', results.PLANS)
def test_each_committed_summary_matches_its_committed_calls(plan):
    rows, run_meta = results.read_run(RESULTS / plan)
    assert rows and run_meta['plan'] == plan
    assert (RESULTS / plan / 'summary.md').read_text() == results.summarize(rows, run_meta)


@pytest.mark.parametrize('plan, limit', [('quick', 300), ('full', 1800)])
def test_each_committed_run_is_its_whole_plan_inside_its_limit(plan, limit):
    from search_speed import bench
    rows, run_meta = results.read_run(RESULTS / plan)
    want = bench.QUICK if plan == 'quick' else bench.FULL
    assert run_meta['seconds'] < run_meta['limit_seconds'] == limit
    assert [(s['repo'], s['state'], s['rounds']) for s in run_meta['steps']] == list(want.steps)
    assert run_meta['order'] == bench.tool_order(run_meta['seed'])
    # Every tool was called once per question per round.
    seen = {}
    for r in rows:
        key = (r['repo'], r['state'], r['round'], r['id'], r['tool'])
        seen[key] = seen.get(key, 0) + 1
    assert set(seen.values()) == {1}
    for repo, state, rounds in want.steps:
        timed = {r['round'] for r in results.timed(rows, repo, state)}
        assert timed == set(range(1, rounds + 1)), (repo, state)
