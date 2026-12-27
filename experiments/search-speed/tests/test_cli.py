"""The CLI turns every expected failure into one clean error line."""

import json
import subprocess

import pytest
from click.testing import CliRunner
from side_by_side import run as side_run

from search_speed import cli, mcp


@pytest.mark.parametrize('error', [
    subprocess.CalledProcessError(128, ['git', 'clone']),
    mcp.McpError('initialize failed'),
    json.JSONDecodeError('Expecting value', '', 0),
    side_run.RunError('git status failed'),  # settle, through prepare and compare
])
def test_prepare_reports_failures_cleanly(monkeypatch, tmp_path, error):
    def boom(*args, **kwargs):
        raise error

    monkeypatch.setattr(cli.bench, 'resolve_tools', boom)
    result = CliRunner().invoke(cli.main, ['prepare', '--run-dir', str(tmp_path)])
    assert result.exit_code == 1
    assert result.output.startswith('Error: ') and 'Traceback' not in result.output


def test_validate_checks_the_binary(tmp_path):
    result = CliRunner().invoke(cli.main, ['validate', '--run-dir', str(tmp_path),
                                           '--binary', str(tmp_path / 'nope')])
    assert result.exit_code == 1
    assert 'cargo build --release' in result.output


def test_prepare_takes_its_limits_and_tools(monkeypatch, tmp_path):
    seen = {}
    monkeypatch.setattr(cli.bench, 'resolve_tools', lambda binary: {})
    monkeypatch.setattr(cli.bench, 'load_questions', lambda: {})
    monkeypatch.setattr(cli.bench, 'prepare', lambda *a, **k: seen.update(k, repos=a[2]))
    result = CliRunner().invoke(cli.main, ['prepare', '--run-dir', str(tmp_path / 'r'),
                                           '--repo', 'codecite', '--tool', 'zoekt',
                                           '--index-timeout', '7', '--index-memory', '2'])
    assert result.exit_code == 0, result.output
    assert seen['repos'] == ['codecite'] and seen['tool_names'] == ['zoekt']
    assert seen['index_timeout'] == 7 and seen['index_memory'] == 2 << 30


@pytest.mark.parametrize('tool', ['rg-n', 'git-grep', 'codecite-grep', 'codegraph-query',
                                  'semble', 'codanna', 'probe'])
def test_prepare_refuses_a_removed_tool(tmp_path, tool):
    result = CliRunner().invoke(cli.main, ['prepare', '--run-dir', str(tmp_path), '--tool',
                                           tool])
    assert result.exit_code == 2 and 'is not one of' in result.output


def test_detach_refuses_pid_0(monkeypatch, tmp_path):
    monkeypatch.setattr(cli, 'detach_process', lambda log: 0)
    result = CliRunner().invoke(cli.main, ['run', '--run-dir', str(tmp_path / 'r'), '--detach'])
    assert result.exit_code == 1
    assert 'did not start' in result.output


def test_docs_writes_then_checks_the_page(tmp_path):
    from test_docs import write_results

    from search_speed import docs
    out = write_results(tmp_path / 'results')
    page = tmp_path / 'page.md'
    page.write_text(f'# Page\n{docs.BEGIN}\n{docs.END}\n')
    site = tmp_path / 'search-speed.json'
    args = ['docs', '--results', str(out), '--page', str(page), '--site', str(site)]
    stale = CliRunner().invoke(cli.main, [*args, '--check'])
    assert stale.exit_code == 1 and 'out of date' in stale.output
    assert not site.exists()
    assert CliRunner().invoke(cli.main, args).exit_code == 0
    assert 'CPU, 2 threads' in page.read_text()
    assert site.read_text() == docs.site(out)
    assert CliRunner().invoke(cli.main, [*args, '--check']).exit_code == 0
    # The landing page's numbers alone going stale fails the check too.
    site.write_text('{}\n')
    stale = CliRunner().invoke(cli.main, [*args, '--check'])
    assert stale.exit_code == 1 and 'search-speed.json' in stale.output


def test_docs_that_cannot_write_one_file_writes_neither(tmp_path):
    from test_docs import write_results

    from search_speed import docs
    out = write_results(tmp_path / 'results')
    page = tmp_path / 'page.md'
    before = f'# Page\n{docs.BEGIN}\n{docs.END}\n'
    page.write_text(before)
    site = tmp_path / 'no-such-directory' / 'search-speed.json'
    result = CliRunner().invoke(cli.main, ['docs', '--results', str(out), '--page', str(page),
                                           '--site', str(site)])
    assert result.exit_code == 1 and 'no-such-directory' in result.output
    assert not isinstance(result.exception, OSError)  # one error line, not a traceback
    assert page.read_text() == before and not site.exists()
    assert sorted(p.name for p in tmp_path.iterdir()) == ['page.md', 'results']


def test_docs_without_a_full_run_says_which_command_to_run(tmp_path):
    from search_speed import docs
    page = tmp_path / 'page.md'
    page.write_text(f'{docs.BEGIN}\n{docs.END}\n')
    result = CliRunner().invoke(cli.main, ['docs', '--results', str(tmp_path), '--page',
                                           str(page), '--site', str(tmp_path / 'site.json')])
    assert result.exit_code == 1 and 'uv run search-speed run --full' in result.output


def test_machine_names_cpu_threads_memory_and_os():
    from search_speed import bench
    m = bench.machine()
    assert set(m) == {'cpu', 'threads', 'memory_gb', 'os'}
    assert m['threads'] >= 1 and m['os']


def test_machine_reads_memory_even_without_cpuinfo(monkeypatch):
    from search_speed import bench
    real = bench.Path.read_text

    def read_text(self, *args, **kwargs):
        if str(self) == '/proc/cpuinfo':
            raise OSError('no cpuinfo')
        return real(self, *args, **kwargs)

    monkeypatch.setattr(bench.Path, 'read_text', read_text)
    m = bench.machine()
    assert m['memory_gb'] is not None and m['cpu']


def test_compare_passes_its_options_and_prints_the_report(monkeypatch, tmp_path):
    seen = {}
    report = tmp_path / 'out' / 'report.md'

    def compare(run, base, head, out, **kwargs):
        seen.update(run=run, base=base, head=head, out=out, **kwargs)
        report.parent.mkdir(parents=True)
        report.write_text('# the report\n')
        return report

    monkeypatch.setattr(cli.compare, 'compare', compare)
    for name in ('a', 'b'):
        (tmp_path / name).write_text('')
    result = CliRunner().invoke(cli.main, [
        'compare', '--run-dir', str(tmp_path / 'r'), '--base', str(tmp_path / 'a'),
        '--head', str(tmp_path / 'b'), '--out', str(tmp_path / 'out'), '--repo', 'keycloak',
        '--state', 'warm', '--rounds', '3', '--budget', '120'])
    assert result.exit_code == 0, result.output
    assert '# the report' in result.output
    assert seen['repos'] == ['keycloak'] and seen['states'] == ['warm']
    assert seen['rounds'] == 3 and seen['budget'] == 120
    assert seen['base'] == tmp_path / 'a' and seen['head'] == tmp_path / 'b'


def test_compare_fails_when_a_line_has_too_few_pairs_for_a_verdict(monkeypatch, tmp_path):
    report = tmp_path / 'out' / 'report.md'

    def compare(run, base, head, out, **kwargs):
        report.parent.mkdir(parents=True)
        report.write_text('# the report\n')
        (report.parent / 'metadata.json').write_text(
            '{"too_few_pairs": ["small warm codecite-def (10)"]}')
        return report

    monkeypatch.setattr(cli.compare, 'compare', compare)
    for name in ('a', 'b'):
        (tmp_path / name).write_text('')
    result = CliRunner().invoke(cli.main, [
        'compare', '--run-dir', str(tmp_path / 'r'), '--base', str(tmp_path / 'a'),
        '--head', str(tmp_path / 'b'), '--out', str(tmp_path / 'out')])
    # The report is still printed; the exit says it is not a whole answer.
    assert result.exit_code == 1 and '# the report' in result.output
    assert ('no verdict on 1 line(s), too few pairs: small warm codecite-def (10); run more '
            'rounds or more repositories') in result.output


def test_compare_points_at_the_failed_calls_when_a_line_has_no_pairs(monkeypatch, tmp_path):
    report = tmp_path / 'report.md'
    report.write_text('# the report\n')
    (tmp_path / 'metadata.json').write_text(
        '{"too_few_pairs": [], "no_pairs": ["small warm codecite-def"], "unmeasured": []}')
    monkeypatch.setattr(cli.compare, 'compare', lambda *args, **kwargs: report)
    (tmp_path / 'a').write_text('')
    result = CliRunner().invoke(cli.main, [
        'compare', '--run-dir', str(tmp_path / 'r'), '--base', str(tmp_path / 'a'),
        '--head', str(tmp_path / 'a')])
    assert result.exit_code == 1
    assert ('no verdict on 1 line(s), no call worked with both binaries: small warm '
            f"codecite-def; see each error in {tmp_path / 'calls.jsonl'}") in result.output
    assert 'more rounds' not in result.output


def test_compare_fails_when_a_step_was_skipped_over_budget(monkeypatch, tmp_path):
    report = tmp_path / 'report.md'
    report.write_text('# the report\n')
    (tmp_path / 'metadata.json').write_text(
        '{"too_few_pairs": [], "unmeasured": [["kubernetes", "warm"], ["codecite", "cold"]]}')
    monkeypatch.setattr(cli.compare, 'compare', lambda *args, **kwargs: report)
    (tmp_path / 'a').write_text('')
    result = CliRunner().invoke(cli.main, [
        'compare', '--run-dir', str(tmp_path / 'r'), '--base', str(tmp_path / 'a'),
        '--head', str(tmp_path / 'a')])
    assert result.exit_code == 1 and '# the report' in result.output
    assert 'over budget, not measured: kubernetes warm, codecite cold' in result.output


def test_compare_needs_both_binaries(tmp_path):
    result = CliRunner().invoke(cli.main, ['compare', '--run-dir', str(tmp_path),
                                           '--base', str(tmp_path / 'nope'),
                                           '--head', str(tmp_path / 'nope')])
    assert result.exit_code != 0


def fake_run(monkeypatch, seen, error=None):
    def run_plan(run_dir, data, plan, programs, limit, out, seed):
        seen.update(plan=plan, limit=limit, out=out, seed=seed)
        if error:
            raise error
        return out / plan.name / 'summary.md'

    monkeypatch.setattr(cli.bench, 'resolve_tools', lambda binary: {})
    monkeypatch.setattr(cli.bench, 'load_questions', lambda: {})
    monkeypatch.setattr(cli.bench, 'run_plan', run_plan)


def test_run_is_the_five_minute_plan_and_full_the_thirty_minute_one(monkeypatch, tmp_path):
    seen = {}
    fake_run(monkeypatch, seen)
    args = ['run', '--run-dir', str(tmp_path / 'r'), '--results', str(tmp_path / 'out')]
    result = CliRunner().invoke(cli.main, args)
    assert result.exit_code == 0, result.output
    assert seen['plan'] is cli.bench.QUICK and seen['limit'].seconds == 300
    assert seen['seed'] is None
    assert 'finished in' in result.output
    result = CliRunner().invoke(cli.main, [*args, '--full', '--seed', '5'])
    assert result.exit_code == 0, result.output
    assert seen['plan'] is cli.bench.FULL and seen['limit'].seconds == 1800
    assert seen['seed'] == 5


def test_a_run_that_passes_its_limit_exits_1_and_names_the_step(monkeypatch, tmp_path):
    error = cli.bench.BenchError('passed its 300 s limit during keycloak warm, round 3 of 10; '
                                 'no results were written')
    fake_run(monkeypatch, {}, error)
    result = CliRunner().invoke(cli.main, ['run', '--run-dir', str(tmp_path / 'r')])
    assert result.exit_code == 1
    assert 'search-speed run failed: passed its 300 s limit during keycloak warm' in (
        result.output + (result.stderr if result.stderr_bytes else ''))


@pytest.mark.parametrize('option', ['--time-limit', '--budget', '--rounds', '--cold-rounds',
                                    '--tool', '--repo', '--state', '--index', '--no-index',
                                    '--quiet-seconds', '--allow-busy', '--call-timeout'])
def test_run_has_no_knob_that_changes_the_plan(tmp_path, option):
    result = CliRunner().invoke(cli.main, ['run', '--run-dir', str(tmp_path), option, '1'])
    assert result.exit_code == 2 and 'No such option' in result.output


def test_score_validates_then_scores_every_repository(monkeypatch, tmp_path):
    seen = []
    monkeypatch.setattr(cli, 'do_validate', lambda run_dir, binary, out: seen.append('validate'))
    monkeypatch.setattr(cli.bench, 'resolve_tools', lambda binary: {})
    monkeypatch.setattr(cli.score, 'score',
                        lambda run_dir, data, repos, programs, out:
                        seen.append(repos) or out / 'score' / 'summary.md')
    result = CliRunner().invoke(cli.main, ['score', '--run-dir', str(tmp_path / 'r'),
                                           '--results', str(tmp_path / 'out')])
    assert result.exit_code == 0, result.output
    assert seen == ['validate', list(cli.bench.REPOS)]


def test_summarize_writes_each_committed_summary_again(tmp_path):
    from test_docs import write_results
    out = write_results(tmp_path / 'results')
    for name in ('full', 'score'):
        (out / name / 'summary.md').unlink()
    result = CliRunner().invoke(cli.main, ['summarize', '--results', str(out)])
    assert result.exit_code == 0, result.output
    assert (out / 'full' / 'summary.md').read_text().startswith('# search-speed: the 30-minute')
    assert (out / 'score' / 'summary.md').read_text().startswith('# search-speed: the score')
    assert not (out / 'quick').exists()
