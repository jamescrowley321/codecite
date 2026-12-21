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
def test_measure_reports_failures_cleanly(monkeypatch, tmp_path, error):
    def boom(*args, **kwargs):
        raise error

    monkeypatch.setattr(cli, 'do_measure', boom)
    result = CliRunner().invoke(cli.main, ['measure', '--run-dir', str(tmp_path),
                                           '--quiet-seconds', '0'])
    assert result.exit_code == 1
    assert result.output.startswith('Error: ') and 'Traceback' not in result.output


def test_validate_checks_the_binary(tmp_path):
    result = CliRunner().invoke(cli.main, ['validate', '--run-dir', str(tmp_path),
                                           '--binary', str(tmp_path / 'nope')])
    assert result.exit_code == 1
    assert 'cargo build --release' in result.output


def test_the_budget_options_reach_prepare_and_measure(monkeypatch, tmp_path):
    seen = {}
    monkeypatch.setattr(cli.bench, 'resolve_tools', lambda binary: {})
    monkeypatch.setattr(cli.bench, 'load_questions', lambda: {})
    monkeypatch.setattr(cli.bench, 'prepare', lambda *a, **k: seen.update(prepare=k))
    monkeypatch.setattr(cli.bench, 'measure', lambda *a, **k: seen.update(measure=k))
    run_dir = ['--run-dir', str(tmp_path / 'r')]
    result = CliRunner().invoke(cli.main, ['prepare', *run_dir, '--repo', 'codecite',
                                           '--index-timeout', '7', '--index-memory', '2'])
    assert result.exit_code == 0, result.output
    assert seen['prepare']['index_timeout'] == 7
    assert seen['prepare']['index_memory'] == 2 << 30
    result = CliRunner().invoke(cli.main, ['measure', *run_dir, '--repo', 'codecite',
                                           '--quiet-seconds', '0', '--call-timeout', '5',
                                           '--budget', '9'])
    assert result.exit_code == 0, result.output
    assert seen['measure']['call_timeout'] == 5 and seen['measure']['budget'] == 9
    assert seen['measure']['limit'].seconds == 1800 and seen['measure']['quiet'] is None


def test_detach_refuses_pid_0(monkeypatch, tmp_path):
    monkeypatch.setattr(cli, 'detach_process', lambda log: 0)
    result = CliRunner().invoke(cli.main, ['run', '--run-dir', str(tmp_path / 'r'), '--detach'])
    assert result.exit_code == 1
    assert 'did not start' in result.output


def test_docs_writes_then_checks_the_page(tmp_path):
    from search_speed import docs
    out = tmp_path / 'results'
    out.mkdir()
    (out / 'calls-codecite.jsonl').write_text(json.dumps(dict(
        repo='codecite', id='q', tool='codecite-def', state='warm', round=1, ms=3.0, bytes=9,
        lines=1, exit=0, **{'class': 'exact-symbol'})) + '\n')
    (out / 'metadata.json').write_text(json.dumps({'repos': {'codecite': dict(
        commit='c', measured_at='2026-12-03T00:00:00+00:00', versions={'rg': 'ripgrep 15.1.0'},
        machine=dict(cpu='CPU', threads=2, memory_gb=4, os='Linux 6'))}}))
    page = tmp_path / 'page.md'
    page.write_text(f'# Page\n{docs.BEGIN}\n{docs.END}\n')
    args = ['docs', '--results', str(out), '--page', str(page)]
    stale = CliRunner().invoke(cli.main, [*args, '--check'])
    assert stale.exit_code == 1 and 'out of date' in stale.output
    assert CliRunner().invoke(cli.main, args).exit_code == 0
    assert 'CPU, 2 threads' in page.read_text()
    assert CliRunner().invoke(cli.main, [*args, '--check']).exit_code == 0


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


def test_compare_needs_both_binaries(tmp_path):
    result = CliRunner().invoke(cli.main, ['compare', '--run-dir', str(tmp_path),
                                           '--base', str(tmp_path / 'nope'),
                                           '--head', str(tmp_path / 'nope')])
    assert result.exit_code != 0


def fake_run(monkeypatch, unmeasured=()):
    """`run` with every step faked: returns the order the steps ran in and what each got."""
    order, seen = [], {}
    monkeypatch.setattr(cli.bench, 'resolve_tools', lambda binary: {})
    monkeypatch.setattr(cli.bench, 'load_questions', lambda: {})
    record = dict(quiet=True, waited_seconds=30, load_at_start=[0.1, 0.1, 0.1])
    monkeypatch.setattr(cli.bench.quiet, 'wait_quiet', lambda **kwargs: (
        order.append('quiet'), seen.update(quiet=kwargs), record)[2])
    monkeypatch.setattr(cli.bench, 'prepare', lambda *a, **k: order.append('prepare'))
    monkeypatch.setattr(cli.bench, 'ensure_indexes', lambda *a, **k: (
        order.append('indexes'), seen.update(indexes=k), {'codecite': {'semble': 'no index'}})[2])
    monkeypatch.setattr(cli, 'do_validate', lambda *a: order.append('validate'))

    def measure(run_dir, data, repos, programs, rounds, states, **kwargs):
        order.append('measure')
        seen.update(measure=kwargs, rounds=rounds, repos=repos, states=states)
        return list(unmeasured)

    monkeypatch.setattr(cli.bench, 'measure', measure)
    monkeypatch.setattr(cli.results, 'write_summary', lambda out: order.append('summary'))
    return order, seen


def test_run_checks_quiet_once_reuses_indexes_and_measures_inside_one_limit(monkeypatch,
                                                                            tmp_path):
    order, seen = fake_run(monkeypatch)
    result = CliRunner().invoke(cli.main, ['run', '--run-dir', str(tmp_path / 'r')])
    assert result.exit_code == 0, result.output
    # One quiet check, at the start; no index build of every tool (prepare's job).
    assert order == ['quiet', 'indexes', 'validate', 'measure', 'summary']
    limit = seen['measure']['limit']
    assert limit.seconds == 1800 and seen['indexes']['limit'] is limit
    # The check is short, and never waits past the limit.
    assert seen['quiet']['seconds'] == 30 and seen['quiet']['timeout'] <= 300
    assert seen['measure']['quiet']['waited_seconds'] == 30
    assert seen['measure']['index_skips'] == {'codecite': {'semble': 'no index'}}
    assert seen['measure']['budget'] == 600 and seen['measure']['call_timeout'] == 60
    assert seen['repos'] == list(cli.bench.REPOS) and seen['states'] == list(cli.bench.STATES)
    # The caps on rounds: 5 warm, 5 hot, 3 cold, 1 cold on Linux.
    assert seen['rounds']['keycloak'] == dict(warm=5, hot=5, cold=3)
    assert seen['rounds']['linux'] == dict(warm=5, hot=5, cold=1)
    assert 'finished in' in result.output and 'of its 1800 s' in result.output


def test_run_takes_its_time_limit_and_caps(monkeypatch, tmp_path):
    order, seen = fake_run(monkeypatch)
    result = CliRunner().invoke(cli.main, [
        'run', '--run-dir', str(tmp_path / 'r'), '--time-limit', '120', '--quiet-timeout',
        '900', '--rounds', '2', '--repo', 'codecite', '--index-timeout', '50',
        '--index-memory', '2'])
    assert result.exit_code == 0, result.output
    assert seen['measure']['limit'].seconds == 120
    assert seen['quiet']['timeout'] <= 120
    assert seen['rounds'] == dict(codecite=dict(warm=2, hot=5, cold=3))
    assert seen['indexes']['index_timeout'] == 50 and seen['indexes']['index_memory'] == 2 << 30


def test_run_says_what_it_had_no_time_for(monkeypatch, tmp_path):
    order, seen = fake_run(monkeypatch, unmeasured=['linux'])
    result = CliRunner().invoke(cli.main, ['run', '--run-dir', str(tmp_path / 'r')])
    assert result.exit_code == 1
    assert 'time limit was spent before linux' in result.output
    assert order[-1] == 'summary'


def test_run_no_longer_builds_every_index(monkeypatch, tmp_path):
    order, seen = fake_run(monkeypatch)
    result = CliRunner().invoke(cli.main, ['run', '--run-dir', str(tmp_path / 'r'), '--index'])
    assert result.exit_code == 2 and 'search-speed prepare' in result.output
    assert order == []
    # --no-index asked for what run now does, so an old command line still works.
    result = CliRunner().invoke(cli.main, ['run', '--run-dir', str(tmp_path / 'r'), '--no-index'])
    assert result.exit_code == 0, result.output
    assert 'prepare' not in order


def test_prepare_still_builds_and_times_every_index(monkeypatch, tmp_path):
    seen = {}
    monkeypatch.setattr(cli.bench, 'resolve_tools', lambda binary: {'rg': '/rg'})
    monkeypatch.setattr(cli.bench, 'load_questions', lambda: {})
    monkeypatch.setattr(cli.bench, 'prepare', lambda *a, **k: seen.update(k, repos=a[2]))
    result = CliRunner().invoke(cli.main, ['prepare', '--run-dir', str(tmp_path / 'r')])
    assert result.exit_code == 0, result.output
    assert seen['index'] is True and seen['tool_names'] is None
    assert seen['repos'] == list(cli.bench.REPOS) and seen['index_timeout'] == 600


def test_run_end_to_end_on_a_fake_clock_stays_inside_its_limit(monkeypatch, tmp_path):
    """Quiet check, an index rebuild, validate and measure through `run`, every one of them
    slow, on one fake clock: the whole run ends inside --time-limit."""
    from search_speed import bench

    class Clock:
        now = 0.0

        def __call__(self):
            return self.now

    clock = Clock()
    real_limit = bench.Limit
    monkeypatch.setattr(bench, 'Limit', lambda seconds: real_limit(seconds, clock))
    programs = dict(rg='/opt/rg', git='/usr/bin/git', codecite='/opt/codecite',
                    semble='/opt/semble')
    monkeypatch.setattr(bench, 'resolve_tools', lambda binary: programs)
    monkeypatch.setattr(bench, 'versions', lambda programs: {'rg': 'ripgrep 15.1.0'})
    question = dict(id='q', text='a', rule='definition', answers=['lib.rs'],
                    **{'class': 'exact-symbol'})
    monkeypatch.setattr(bench, 'load_questions', lambda: {'repos': {
        r: dict(source='local', commit='c', questions=[]) for r in bench.REPOS}})
    monkeypatch.setattr(bench, 'repo_questions', lambda data, repo, table, load: [question])
    monkeypatch.setattr(bench.labels, 'read', lambda: {})

    def make_tree(clone, run, repo, commit, left=None):
        bench.tree_dir(run, repo).mkdir(parents=True, exist_ok=True)
        return bench.tree_dir(run, repo)

    monkeypatch.setattr(bench, 'make_tree', make_tree)
    monkeypatch.setattr(bench, 'git', lambda *args, cwd: '')
    monkeypatch.setattr(bench, 'evict_files', lambda paths, expired=None: 0)
    monkeypatch.setattr(bench, 'runtime_files', lambda exe: [])

    def wait_quiet(max_load, seconds, timeout):
        clock.now += 45  # a machine that takes a while to settle
        return dict(quiet=True, waited_seconds=45, load_at_start=[0.1, 0.1, 0.1])

    monkeypatch.setattr(bench.quiet, 'wait_quiet', wait_quiet)
    built = []

    def index_repo(ctx, names, where, timeout=None, memory=None):
        built.append((ctx.corpus, names[0], timeout))
        if names[0] == 'codecite-search':
            clock.now += 20
            return {}
        clock.now += timeout  # semble's build never finishes: killed at its timeout
        return {names[0]: f'index failed: did not finish in {timeout} s'}

    monkeypatch.setattr(bench.side_run, 'index_repo', index_repo)
    monkeypatch.setattr(cli, 'do_validate', lambda *args: setattr(clock, 'now', clock.now + 60))

    def measured(cmd, cwd, env, timeout=None):
        took = 30.0  # every call is slow: no step reaches its cap
        timed_out = timeout is not None and took > timeout
        clock.now += timeout if timed_out else took
        return bench.side_run.Measured(0, b'', b'', took * 1000, 1.0, 1, timed_out)

    monkeypatch.setattr(bench.side_run, 'measured', measured)
    out = tmp_path / 'out'
    out.mkdir()
    result = CliRunner().invoke(cli.main, [
        'run', '--run-dir', str(tmp_path / 'r'), '--results', str(out), '--time-limit', '600',
        '--repo', 'codecite', '--repo', 'keycloak', '--state', 'warm', '--state', 'cold',
        '--tool', 'rg-l', '--tool', 'semble'])
    assert result.exit_code == 0, result.output
    # Quiet 45 s; then rebuilds inside half of the 555 s left, with half of that kept for
    # codecite: semble's first build is killed, its second not started, codecite's two built.
    assert [(repo, tool) for repo, tool, _timeout in built] == [
        ('codecite', 'semble'), ('codecite', 'codecite-search'), ('keycloak', 'codecite-search')]
    assert clock.now <= 600 - bench.TAIL_SECONDS
    meta = json.loads((out / 'metadata.json').read_text())['repos']
    for repo in ('codecite', 'keycloak'):
        assert meta[repo]['time_limit'] == 600 and meta[repo]['quiet']['waited_seconds'] == 45
        assert 'semble' in meta[repo]['skipped']
        for state in ('warm', 'cold'):
            step = meta[repo]['steps'][state]
            assert step['timed_calls'] >= 1 and step['stopped']
    assert 'search-speed run finished in' in result.output
    assert (out / 'summary.md').read_text().count('Timed rounds, completed of the most') == 2
