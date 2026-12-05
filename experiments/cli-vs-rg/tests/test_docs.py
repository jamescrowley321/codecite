"""The docs section: generated from the results, spliced between markers, checked for drift."""

from pathlib import Path

import pytest

from cli_vs_rg import docs, results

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
    assert 'uv run cli-vs-rg docs' in text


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
    # A rerun that changes results/ without `cli-vs-rg docs` fails here.
    page = (ROOT / 'docs/how-it-works.md').read_text()
    want = docs.splice(page, docs.section(results.read_calls(RESULTS),
                                          docs.read_meta(RESULTS)))
    assert page == want, 'run `uv run cli-vs-rg docs` in experiments/cli-vs-rg'
