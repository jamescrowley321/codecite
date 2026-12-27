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
RESULTS = Path(__file__).resolve().parents[1] / 'results'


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


def test_the_readme_dates_the_run_its_times_come_from():
    dates = {m['measured_at'][:10] for m in score.read_meta(RESULTS).values()}
    assert len(dates) == 1
    assert f'The times are from the {dates.pop()} run.' in (ROOT / 'README.md').read_text()
