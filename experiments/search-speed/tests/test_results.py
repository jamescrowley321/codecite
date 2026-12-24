"""One run's directory and its summary tables."""

from pathlib import Path

import pytest
from test_docs import calls, meta

from search_speed import results


def test_a_run_is_written_and_read_back_whole(tmp_path):
    path = results.write_run(tmp_path / 'full', calls(), meta())
    assert path == tmp_path / 'full' / 'summary.md'
    rows, run_meta = results.read_run(tmp_path / 'full')
    assert rows == calls() and run_meta == meta()
    # Writing again replaces the directory's files; nothing is merged.
    results.write_run(tmp_path / 'full', calls()[:3], meta())
    assert len(results.read_run(tmp_path / 'full')[0]) == 3


def test_a_run_that_cannot_be_written_whole_leaves_the_old_one(tmp_path, monkeypatch):
    results.write_run(tmp_path / 'full', calls(), meta())
    before = {p.name: p.read_bytes() for p in (tmp_path / 'full').iterdir()}
    monkeypatch.setattr(results, 'summarize', lambda rows, meta: 1 / 0)
    with pytest.raises(ZeroDivisionError):
        results.write_run(tmp_path / 'full', calls()[:3], meta())
    assert {p.name: p.read_bytes() for p in (tmp_path / 'full').iterdir()} == before
    # A crash between two files leaves the old directory too, and no temporary beside it
    # once the next run is written.
    monkeypatch.undo()
    real = Path.write_text

    def fail_on_metadata(path, text):
        if path.name == 'metadata.json':
            raise OSError('disk full')
        return real(path, text)

    monkeypatch.setattr(Path, 'write_text', fail_on_metadata)
    with pytest.raises(OSError):
        results.write_run(tmp_path / 'full', calls()[:3], meta())
    assert {p.name: p.read_bytes() for p in (tmp_path / 'full').iterdir()} == before
    monkeypatch.undo()
    results.write_run(tmp_path / 'full', calls()[:3], meta())
    assert [p.name for p in tmp_path.iterdir()] == ['full']


def test_a_crash_between_the_two_renames_is_put_right_by_the_next_write(tmp_path, monkeypatch):
    results.write_run(tmp_path / 'full', calls(), meta())
    before = {p.name: p.read_bytes() for p in (tmp_path / 'full').iterdir()}
    # The old directory moved aside and the new one not yet in place.
    (tmp_path / 'full').rename(tmp_path / '.full.old')
    assert results.read_run(tmp_path / 'full') == ([], None)
    # The next write puts the old run back before anything else, so even one that fails
    # leaves it there.
    monkeypatch.setattr(Path, 'write_text', lambda path, text: 1 / 0)
    with pytest.raises(ZeroDivisionError):
        results.write_dir(tmp_path / 'full', {'calls.jsonl': ''})
    monkeypatch.undo()
    assert {p.name: p.read_bytes() for p in (tmp_path / 'full').iterdir()} == before
    results.write_run(tmp_path / 'full', calls()[:3], meta())
    assert [p.name for p in tmp_path.iterdir()] == ['full']


def test_one_file_is_replaced_whole(tmp_path):
    results.write_json(tmp_path / 'a' / 'index.json', {'x': 1})
    results.write_json(tmp_path / 'a' / 'index.json', {'x': 2})
    assert results.read_json(tmp_path / 'a' / 'index.json') == {'x': 2}
    assert [p.name for p in (tmp_path / 'a').iterdir()] == ['index.json']


def test_a_failure_in_the_untimed_round_is_listed_and_counted_apart():
    rows = calls()
    first = next(r for r in rows if r['round'] == 0 and r['state'] == 'warm')
    first.update(ms=None, error='exit 2: boom')
    warm = results.summarize(rows, meta()).split('## linux, warm')[1].split('## ')[0]
    assert f"- {results.LABELS[first['tool']]}, {first['id']}, round 0 (untimed): exit 2: boom" \
        in warm
    assert results.untimed_failed(results.step_rows(rows, 'linux', 'warm')) == 1
    # The step's own tables count it too: that tool's line, and each pair it is in.
    label = results.LABELS[first['tool']]
    line = next(text for text in warm.splitlines() if text.startswith(f'| {label} | 7 | 14 |'))
    assert '| 0 (+1 untimed) |' in line
    assert warm.count('| 0 (+1 untimed) |') == (4 if first['tool'].startswith('codecite')
                                                else 3)
    assert results.fmt_failed(0, 1) == '0 (+1 untimed)' and results.fmt_failed(2, 0) == '2'


def test_reading_no_run_gives_nothing(tmp_path):
    assert results.read_run(tmp_path / 'full') == ([], None)
    assert results.summarize([], None) == ''
    assert results.read_index(tmp_path) == {}


def test_round_zero_is_untimed():
    timed = results.timed(calls(), 'linux', 'warm')
    assert timed and all(r['round'] > 0 and r['state'] == 'warm' for r in timed)


def test_the_summary_header_says_what_the_run_was():
    text = results.summarize(calls(), meta())
    assert text.startswith('# search-speed: the 30-minute plan (`full`)')
    assert '2026-12-21T06:00:00+00:00, in 812.4 s of its 1800 s limit' in text
    assert ('**Tool order:** a Williams design over the programs, drawn as rg -l, zoekt, '
            'codecite def, git grep -l, codecite search, the next sequence for every question '
            'and every round; codecite\'s two commands run back to back and take turns to go '
            'first; seed 42.') in text
    assert '0.25, 0.20, 0.10 at the start, 2.50, 1.00, 0.50 at the end' in text
    assert 'does not wait for a quiet machine' in text


def test_each_step_has_a_tool_table_and_a_paired_table():
    text = results.summarize(calls(), meta())
    warm = text.split('## linux, warm')[1].split('## ')[0]
    assert '2 timed rounds in 12.5 s; load 0.10, 0.20, 0.30 before, 1.10, 0.40, 0.30 after.' \
        in warm
    assert '| codecite search | 7 | 14 | 0 | 20.0 |' in warm
    assert '| codecite def | 6 | 12 | 0 | 4.0 |' in warm
    assert '| codecite search | rg -l | 7 | 0 | −80.0 | −80.0 to −80.0 | faster |' in warm
    assert '| codecite def | git grep -l | 6 | 0 | −1,296.5 | −1,296.5 to −1,296.5 | faster |' \
        in warm
    cold = text.split('## linux, cold')[1]
    assert '| codecite search | rg -l | 7 | 0 | −50.0 | −50.0 to +50.0 | no difference |' in cold
    assert 'Failed calls' not in text


def test_the_server_step_sets_codecite_against_zoekt_alone():
    server = results.summarize(calls(), meta()).split('## linux, server')[1].split('## ')[0]
    assert '| codecite search | zoekt | 7 | 0 | +6.0 | +6.0 to +6.0 | slower |' in server
    assert '| rg -l |' not in server and '| git grep -l |' not in server


def test_signed_numbers_keep_a_small_differences_sign():
    assert results.fmt_signed(-0.44) == '−0.4'
    assert results.fmt_signed(12.0) == '+12.0'
    assert results.fmt_signed(-0.04) == '−0.04'
    # An interval end under 0.005 still says which side of zero it is on.
    assert results.fmt_signed(-0.004) == '−<0.01' and results.fmt_signed(0.004) == '+<0.01'
    assert results.fmt_signed(0.0) == '0.0'
    assert results.fmt_signed(None) == '—'
