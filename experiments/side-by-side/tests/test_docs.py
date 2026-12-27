"""The comparison page's block leads with a verdict and a summary table, then the method,
then the detail; recall is never pooled across question sets."""

from pathlib import Path

import pytest
from click.testing import CliRunner
from test_score import QS, row, write_results

from side_by_side import cli, docs, score, transcripts


def results(tmp_path, monkeypatch):
    monkeypatch.setattr(score, 'answers_by_id', lambda: QS)
    zoekt = [row('d1', 'zoekt', ['a.py']), row('d2', 'zoekt', ['b.py']),
             row('d1', 'zoekt', rnd=1, ms=20.0)]
    return write_results(tmp_path / 'results', extra=zoekt)


def test_section_order_is_verdict_summary_method_then_detail(tmp_path, monkeypatch):
    text = docs.section(results(tmp_path, monkeypatch))
    at = {h: text.index(h) for h in ('## Verdict', '## Summary', '## Method',
                                     '## Correctness by repository size', '## Transcripts')}
    assert list(at) == sorted(at, key=at.get)


def test_verdict_names_the_tool_that_finds_more_per_question_set(tmp_path, monkeypatch):
    verdict = docs.summary(results(tmp_path, monkeypatch)).split('## Summary')[0]
    assert "- **describe (plain English):** `zoekt` finds more, 1.00 against codecite's 0.50." \
        in verdict
    assert '- **generic, symbols:** codecite 1.00' in verdict
    assert 'pooled' not in verdict.lower() and 'all questions' not in verdict


def test_summary_table_has_one_recall_column_per_set_and_the_six_tools(tmp_path, monkeypatch):
    table = docs.summary(results(tmp_path, monkeypatch)).split('## Summary')[1]
    header = next(line for line in table.splitlines() if line.startswith('| tool |'))
    assert 'describe (plain English)' in header and 'generic, symbols' in header
    assert 'warm' in header
    rows = [line.split('|')[1].strip() for line in table.splitlines()
            if line.startswith('| `')]
    assert rows == ['`codecite-search`', '`codecite-def`', '`semble`', '`zoekt`', '`rg-l`']


def test_method_is_a_list_and_transcripts_fold(tmp_path, monkeypatch):
    text = docs.section(results(tmp_path, monkeypatch))
    method = text.split('## Method')[1].split('\n## ')[0]
    assert '- Measured 2026-12-11 on Test CPU, 8 threads, 32 GB of memory, Linux 6' in method
    assert '- To reproduce it:' in method
    transcripts = text.split('## Transcripts')[1]
    assert '<details>' in transcripts and '</details>' in transcripts
    assert transcripts.count('<details>') == transcripts.count('</details>')


def test_verdict_calls_a_tie_level_and_names_codecites_best_tool(tmp_path, monkeypatch):
    monkeypatch.setattr(score, 'answers_by_id', lambda: QS)
    tie = [row('d1', 'zoekt', ['a.py']), row('d2', 'zoekt', ['z.py'])]  # 0.50, as codecite
    verdict = docs.summary(write_results(tmp_path / 'results', extra=tie)).split('## Summary')[0]
    assert "- **describe (plain English):** codecite 0.50 (`codecite-search`), level with " \
        "`rg-l`, `zoekt`, `semble` 0.50." in verdict
    assert '- **generic, symbols:** codecite 1.00 (`codecite-search`)' in verdict


def test_transcripts_intro_counts_the_questions_shown(tmp_path, monkeypatch):
    out = results(tmp_path, monkeypatch)
    real = transcripts.build

    def two(*args, **kwargs):
        parts, chosen = real(*args, **kwargs)
        return parts[:2], chosen

    monkeypatch.setattr(transcripts, 'build', two)
    assert 'printed, on two questions;' in docs.section(out)
    monkeypatch.setattr(transcripts, 'build', lambda *a, **k: (real(*a, **k)[0][:1], []))
    assert 'printed, on one question;' in docs.section(out)


def test_verdict_compares_recall_as_printed():
    card = [dict(set='describe', tool='codecite-search', r10=0.5001),
            dict(set='describe', tool='zoekt', r10=0.4999)]
    lines = docs.verdict_lines([], {}, card, {})
    assert "- **describe (plain English):** codecite 0.50 (`codecite-search`), level with " \
        "`zoekt` 0.50." in lines


ROOT = Path(__file__).resolve().parents[3]


def table_rows(text):
    return [[c.strip() for c in line.strip('|').split('|')] for line in text.splitlines()
            if line.startswith('|')]


def test_readme_table_has_a_column_per_question_type_and_never_pools(tmp_path, monkeypatch):
    text = docs.readme(results(tmp_path, monkeypatch))
    header, _rule, *rows = table_rows(text)
    # The fixture has no history questions, so the table has no such column.
    assert header == ['Tool', 'Symbol lookups (1)', 'Plain-English questions (2)',
                      'Warm, small repo', 'Warm, Linux']
    assert [r[0] for r in rows] == ['**`codecite search`**', 'Semble', 'zoekt',
                                    "`rg -l` (agent's keywords)"]
    assert text.startswith(docs.README_NOTE)


def test_readme_table_bolds_the_best_recall_of_each_column_as_printed(tmp_path, monkeypatch):
    _header, _rule, *rows = table_rows(docs.readme(results(tmp_path, monkeypatch)))
    plain = {r[0]: r[2] for r in rows}
    assert plain['zoekt'] == '**1.00**' and plain['**`codecite search`**'] == '0.50'
    symbols = {r[0]: r[1] for r in rows}
    # A tie is bold in both rows; a tool that took no such question has none.
    assert symbols['**`codecite search`**'] == "**1.00**" == symbols["`rg -l` (agent's keywords)"]
    assert symbols['zoekt'] == '—'


@pytest.mark.parametrize('value, text', [
    (None, '—'), (8.24, '8.2 ms'), (29.94, '29.9 ms'), (29.96, '30 ms'), (43.6, '44 ms'),
    (812.4, '812 ms'), (9999.4, '9,999 ms'), (9999.6, '10.0 s'), (14272.0, '14.3 s')])
def test_readme_times_are_short(value, text):
    assert docs.short_time(value) == text


def test_the_two_blocks_have_their_own_markers():
    page = f'a\n{docs.README_BEGIN}\nold\n{docs.README_END}\nb\n'
    assert docs.splice(page, 'new', docs.README_BEGIN, docs.README_END) == \
        f'a\n{docs.README_BEGIN}\nnew\n{docs.README_END}\nb\n'
    with pytest.raises(docs.DocsError, match='side-by-side:begin'):
        docs.splice(page, 'new')


def test_docs_readme_writes_the_readme_block_and_check_reports_drift(tmp_path, monkeypatch):
    out, page = results(tmp_path, monkeypatch), tmp_path / 'README.md'
    page.write_text(f'top\n{docs.README_BEGIN}\n{docs.README_END}\nend\n')
    args = ['docs', '--readme', '--results', str(out), '--page', str(page)]
    stale = CliRunner().invoke(cli.main, [*args, '--check'])
    assert stale.exit_code == 1 and 'uv run side-by-side docs --readme' in stale.output
    assert page.read_text() == f'top\n{docs.README_BEGIN}\n{docs.README_END}\nend\n'
    assert CliRunner().invoke(cli.main, args).exit_code == 0
    text = page.read_text()
    assert text.startswith('top\n') and text.endswith('end\n') and '| zoekt |' in text
    assert CliRunner().invoke(cli.main, [*args, '--check']).exit_code == 0


@pytest.mark.parametrize('flags, page', [([], 'docs/comparison.md'), (['--readme'], 'README.md')])
def test_the_committed_page_matches_the_committed_results(flags, page):
    # A rerun that changes results/ without `side-by-side docs` fails here.
    done = CliRunner().invoke(cli.main, ['docs', *flags, '--check'])
    assert done.exit_code == 0, done.output
    assert str(ROOT / page) in done.output


def measured(day, *runs):
    """A repository's metadata: its latest run, then every run as (day, tools)."""
    return dict(measured_at=f'{day}T08:00:00+00:00',
                runs=[dict(measured_at=f'{d}T08:00:00+00:00', tools=list(t)) for d, t in runs])


def test_the_readme_gives_one_date_when_both_time_columns_share_it():
    # Another repository's date is not in the table's time columns, so it doesn't count.
    meta = {'codecite': measured('2026-12-12'), 'linux': measured('2026-12-12'),
            'django': measured('2026-12-20')}
    assert docs.times_line(meta) == 'The times are from the 2026-12-12 run.'


def test_the_readme_gives_both_dates_when_the_time_columns_differ():
    meta = {'codecite': measured('2026-12-12'), 'linux': measured('2026-12-20')}
    assert docs.times_line(meta) == ('The small-repo times are from the 2026-12-12 run, and the '
                                     'Linux times from the 2026-12-20 run.')


def test_the_readme_names_every_date_of_a_column_measured_on_two_days():
    meta = {'codecite': measured('2026-12-12'), 'identity-model': measured('2026-12-13'),
            'linux': measured('2026-12-13')}
    assert docs.times_line(meta) == ('The small-repo times are from the 2026-12-12 and '
                                     '2026-12-13 runs, and the Linux times from the 2026-12-13 '
                                     'run.')


def test_a_rerun_dates_only_the_tools_it_timed():
    every = [t for t, _name in docs.README_TOOLS]
    meta = {'codecite': measured('2026-12-20', ('2026-12-12', every), ('2026-12-20', ['probe'])),
            'linux': measured('2026-12-12')}
    # Probe is not in the README's table, so its rerun moves no date.
    assert docs.times_line(meta) == 'The times are from the 2026-12-12 run.'
    meta['codecite'] = measured('2026-12-20', ('2026-12-12', every), ('2026-12-20', every))
    assert docs.times_line(meta).startswith('The small-repo times are from the 2026-12-20 run,')


def test_the_readme_block_ends_with_the_date_of_its_times(tmp_path, monkeypatch):
    out = results(tmp_path, monkeypatch)
    monkeypatch.setattr(score, 'read_meta', lambda _out: {'linux': measured('2026-12-12')})
    assert docs.readme(out).endswith(' |\n\nThe times are from the 2026-12-12 run.\n')
