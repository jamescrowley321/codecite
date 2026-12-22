"""One run's directory and its summary tables."""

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
    assert ('**Tool order:** rg -l, zoekt, codecite def, git grep -l, codecite search, rotated '
            'by one for every question and every round; seed 42.') in text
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
    assert results.fmt_signed(0.0) == '0.0'
    assert results.fmt_signed(None) == '—'
