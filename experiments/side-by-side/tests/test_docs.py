"""The comparison page's block leads with a verdict and a summary table, then the method,
then the detail; recall is never pooled across question sets."""

from test_score import QS, row, write_results

from side_by_side import docs, score, transcripts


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
