"""Runner pieces that need no tools: the memory cap, the timed sample, merged calls."""

import json
import os
import subprocess
from pathlib import Path

import pytest

from side_by_side import run, tools
from side_by_side.questions import Question


def test_capped_wraps_only_when_asked(monkeypatch):
    monkeypatch.setattr(run.shutil, 'which', lambda _n: '/usr/bin/systemd-run')
    assert run.capped(['probe', 'x'], None) == ['probe', 'x']
    cmd = run.capped(['probe', 'x'], 8 << 30)
    assert cmd[:4] == ['/usr/bin/systemd-run', '--user', '--scope', '--quiet']
    assert f'MemoryMax={8 << 30}' in cmd and cmd[-2:] == ['probe', 'x']
    monkeypatch.setattr(run.shutil, 'which', lambda _n: None)
    assert run.capped(['probe'], 1) == ['probe']


def test_timed_subset_is_per_set_and_stable():
    qs = [Question('history', 'r', f'h{i}', 'c', 't', ('a',)) for i in range(30)] + \
        [Question('describe', 'r', f'd{i}', 'c', 't', ('a',)) for i in range(5)]
    got = run.timed_subset(qs, 20)
    assert len(got) == 25 and got == run.timed_subset(qs, 20)
    assert run.timed_subset(qs, None) == {q.id for q in qs}


class Echo(tools.Adapter):
    name, program = 'echo', 'echo'

    def argv(self, query, ctx):
        return [ctx.program('echo'), 'a.py']


def test_measure_repo_replaces_only_its_tools_rows(tmp_path, monkeypatch):
    monkeypatch.setitem(tools.ADAPTERS, 'echo', Echo())
    out = tmp_path / 'out'
    out.mkdir()
    old = [dict(repo='r', set='describe', id='q', tool='other', round=0),
           dict(repo='r', set='describe', id='q', tool='echo', round=0, files=['old'])]
    (out / 'calls-r.jsonl').write_text(''.join(json.dumps(r) + '\n' for r in old))
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path,
                        programs=dict(echo='/bin/echo'))
    q = Question('describe', 'r', 'q', 'describe', 'text', ('a.py',))
    run.measure_repo(ctx, [q], ['echo'], 1, {}, out)
    rows = [json.loads(line) for line in (out / 'calls-r.jsonl').read_text().splitlines()]
    assert [r['tool'] for r in rows].count('other') == 1
    echo = [r for r in rows if r['tool'] == 'echo']
    assert len(echo) == 2 and echo[0]['files'] == ['a.py'] and echo[0]['command'] == 'echo a.py'
    meta = json.loads((out / 'metadata.json').read_text())['r']
    assert meta['tools'] == {'echo': None} and Path(out / 'metadata.json').exists()


def test_measured_reports_exit_output_cpu_and_rss(tmp_path):
    got = run.measured(['sh', '-c', 'echo hi; echo err >&2; exit 3'], tmp_path, None)
    assert (got.returncode, got.stdout, got.stderr) == (3, b'hi\n', b'err\n')
    assert got.ms > 0 and got.cpu_ms >= 0 and got.rss_kb > 0 and not got.timed_out


def test_measured_kills_past_its_timeout(tmp_path):
    got = run.measured(['sleep', '5'], tmp_path, None, timeout=0.2)
    assert got.timed_out and got.returncode == -9 and got.ms < 4000


def test_disk_bytes_and_remove_index(tmp_path):
    tree, rundir = tmp_path / 'tree', tmp_path / 'run'
    (tree / '.codanna' / 'index').mkdir(parents=True)
    (tree / '.codanna' / 'index' / 'x').write_bytes(b'a' * 10000)
    rundir.mkdir()
    ctx = tools.Context(tree=tree, corpus='tree', run=rundir, programs={})
    codanna = tools.ADAPTERS['codanna']
    assert run.disk_bytes(codanna.index_paths(ctx)) >= 10000
    assert run.disk_bytes([tmp_path / 'missing']) is None
    run.remove_index(ctx, codanna)
    assert not (tree / '.codanna' / 'index').exists()


def test_remove_index_refuses_paths_outside(tmp_path):
    class Bad(tools.Adapter):
        def index_paths(self, ctx):
            return [tmp_path.parent]
    ctx = tools.Context(tree=tmp_path / 't', corpus='t', run=tmp_path / 'r', programs={})
    try:
        run.remove_index(ctx, Bad())
    except run.RunError:
        return
    raise AssertionError('removed a path outside the tree and run directory')


def test_measure_repo_rerun_of_one_set_keeps_the_tools_other_sets(tmp_path, monkeypatch):
    monkeypatch.setitem(tools.ADAPTERS, 'echo', Echo())
    out = tmp_path / 'out'
    out.mkdir()
    old = [dict(repo='r', set='history', id='h', tool='echo', round=0, files=['old']),
           dict(repo='r', set='describe', id='q', tool='echo', round=0, files=['old'])]
    (out / 'calls-r.jsonl').write_text(''.join(json.dumps(r) + '\n' for r in old))
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path,
                        programs=dict(echo='/bin/echo'))
    q = Question('describe', 'r', 'q', 'describe', 'text', ('a.py',))
    run.measure_repo(ctx, [q], ['echo'], 0, {}, out)
    rows = [json.loads(line) for line in (out / 'calls-r.jsonl').read_text().splitlines()]
    assert {(r['set'], r['id'], tuple(r['files'])) for r in rows} == {
        ('history', 'h', ('old',)), ('describe', 'q', ('a.py',))}


def test_kept_call_hides_the_run_directory(tmp_path, monkeypatch):
    class Shout(tools.Adapter):
        name, program = 'shout', 'echo'

        def argv(self, query, ctx):
            return [ctx.program('echo'), f'{ctx.run}/trees/r/a.py']

        def parse(self, out, tree):
            return [tools.Hit('a.py')]
    ctx = tools.Context(tree=tmp_path / 'trees' / 'r', corpus='r', run=tmp_path,
                        programs=dict(echo='/bin/echo'))
    ctx.tree.mkdir(parents=True)
    q = Question('describe', 'r', 'q', 'describe', 'text', ('a.py',))
    row = run.call(Shout(), q, ctx, keep=True)
    assert row['head'] == ['a.py'] and str(tmp_path) not in json.dumps(row)


def test_versions_survive_a_missing_go_and_a_broken_binary(tmp_path, monkeypatch):
    monkeypatch.setattr(run.shutil, 'which', lambda _n: None)
    bad = tmp_path / 'bad'
    bad.write_text('not a program')
    bad.chmod(0o755)
    got = run.versions(dict(zoekt=str(tmp_path / 'zoekt'), rg=str(bad)))
    assert got['zoekt'] == 'zoekt (unknown version)'
    assert got['rg'].startswith('(no version:')


def test_versions_use_the_adapters_version_command(monkeypatch):
    seen = []

    def fake(cmd, **kwargs):
        seen.append(cmd)
        assert kwargs.get('timeout')
        return run.subprocess.CompletedProcess(cmd, 0, 'tool 1.0\n', '')
    monkeypatch.setattr(run.subprocess, 'run', fake)
    got = run.versions(dict(rg='/bin/rg'))
    assert got['rg'] == 'tool 1.0' and seen == [['/bin/rg', '--version']]


def test_index_repo_records_a_failed_removal_and_goes_on(tmp_path, monkeypatch):
    class Bad(tools.Adapter):
        name, program = 'bad', 'echo'

        def index_argv(self, ctx):
            return [[ctx.program('echo')]]

        def index_paths(self, ctx):
            return [tmp_path.parent]

    class Good(Bad):
        name = 'good'

        def index_paths(self, ctx):
            return []
    monkeypatch.setitem(tools.ADAPTERS, 'bad', Bad())
    monkeypatch.setitem(tools.ADAPTERS, 'good', Good())
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path / 'run',
                        programs=dict(echo='/bin/echo'))
    status = run.index_repo(ctx, ['bad', 'good'], tmp_path)
    assert status['bad'].startswith('index failed: refusing') and not status.get('good')


def test_index_repo_builds_a_shared_index_its_base_was_not_asked_for(tmp_path, monkeypatch):
    monkeypatch.setattr(run, 'settle', lambda tree: None)
    built = []
    monkeypatch.setattr(run, 'measured', lambda step, *a, **k: built.append(step) or
                        run.Measured(0, b'', b'', 1.0, 1.0, 1, False))
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path / 'run',
                        programs=dict(codecite='/bin/codecite', codegraph='/bin/codegraph'))
    run.index_repo(ctx, ['codecite-def', 'codegraph-explore'], tmp_path, fresh=False)
    assert any('/bin/codecite' in s for s in built) and any('/bin/codegraph' in s for s in built)


def test_index_repo_holds_each_build_to_the_memory_limit(tmp_path, monkeypatch):
    class Big(tools.Adapter):
        name, program = 'big', 'echo'

        def index_argv(self, ctx):
            return [[ctx.program('echo')]]

        def index_paths(self, ctx):
            return []
    monkeypatch.setitem(tools.ADAPTERS, 'big', Big())
    monkeypatch.setattr(run.shutil, 'which', lambda _n: '/usr/bin/systemd-run')
    monkeypatch.setattr(run, 'can_cap', lambda: True)
    ran = []
    monkeypatch.setattr(run, 'measured', lambda step, *a, **k: ran.append(step) or
                        run.Measured(-9, b'', b'', 1.0, 1.0, 1, False))
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path / 'run',
                        programs=dict(echo='/bin/echo'))
    status = run.index_repo(ctx, ['big'], tmp_path, memory=16 << 30)
    assert f'MemoryMax={16 << 30}' in ran[0] and ran[0][-1] == '/bin/echo'
    assert status == {'big': 'index failed: killed (SIGKILL) under the 16 GB memory limit'}
    record = json.loads((tmp_path / 'index.json').read_text())['r']['big']
    assert record['error'] == 'killed (SIGKILL) under the 16 GB memory limit'
    assert record['memory_limit'] == 16 << 30
    # No user scope: the build runs as it is, and a kill is an ordinary failure.
    monkeypatch.setattr(run, 'can_cap', lambda: False)
    status = run.index_repo(ctx, ['big'], tmp_path, memory=16 << 30)
    assert ran[-1] == ['/bin/echo'] and status['big'].startswith('index failed: exit -9')
    assert json.loads((tmp_path / 'index.json').read_text())['r']['big']['memory_limit'] is None


def test_a_capped_tool_is_not_run_without_a_working_scope(monkeypatch):
    monkeypatch.setattr(run, 'can_cap', lambda: False)
    assert run.uncappable(['probe', 'rg-l']) == {
        'probe': 'not run: no systemd user scope to hold its memory cap'}
    monkeypatch.setattr(run, 'can_cap', lambda: True)
    assert run.uncappable(['probe', 'rg-l']) == {}


def test_measure_repo_keeps_the_rows_of_a_tool_skipped_this_time(tmp_path, monkeypatch):
    monkeypatch.setitem(tools.ADAPTERS, 'echo', Echo())
    out = tmp_path / 'out'
    out.mkdir()
    old = [dict(repo='r', set='describe', id='q', tool='codanna', round=0, files=['kept'])]
    (out / 'calls-r.jsonl').write_text(''.join(json.dumps(r) + '\n' for r in old))
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path,
                        programs=dict(echo='/bin/echo'))
    q = Question('describe', 'r', 'q', 'describe', 'text', ('a.py',))
    run.measure_repo(ctx, [q], ['echo', 'codanna'], 0, {'codanna': 'not installed: codanna'}, out)
    rows = [json.loads(line) for line in (out / 'calls-r.jsonl').read_text().splitlines()]
    assert [r['files'] for r in rows if r['tool'] == 'codanna'] == [['kept']]


def test_every_run_is_listed_with_its_sets_and_machine(tmp_path, monkeypatch):
    monkeypatch.setitem(tools.ADAPTERS, 'echo', Echo())
    out = tmp_path / 'out'
    out.mkdir()
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path,
                        programs=dict(echo='/bin/echo'))
    q = Question('describe', 'r', 'q', 'describe', 'text', ('a.py',))
    run.measure_repo(ctx, [q], ['echo'], 0, {}, out)
    first = json.loads((out / 'metadata.json').read_text())['r']
    assert [r['tools'] for r in first['runs']] == [['echo']]
    assert first['runs'][0]['sets'] == ['describe'] and first['runs'][0]['machine']
    run.measure_repo(ctx, [q], ['echo'], 0, {}, out, models={'echo': {'model': 'm'}})
    second = json.loads((out / 'metadata.json').read_text())['r']
    assert len(second['runs']) == 2 and second['models'] == {'echo': {'model': 'm'}}


def test_cli_refuses_negative_counts_and_timeouts(tmp_path, monkeypatch):
    from click.testing import CliRunner

    from side_by_side import cli

    def never(*_a, **_k):
        raise AssertionError('the run started')
    monkeypatch.setattr(cli.run, 'run', never)
    monkeypatch.setattr(cli.run, 'own_run_dir', never)
    for flag, value in (('--rounds', '-1'), ('--timed-questions', '-1'),
                        ('--index-timeout', '0'), ('--call-timeout', '-5')):
        got = CliRunner().invoke(cli.main, ['run', '--binary', '/bin/true', '--run-dir',
                                            str(tmp_path), '--results', str(tmp_path), flag,
                                            value])
        assert got.exit_code == 2 and 'Invalid value' in got.output, (flag, got.output)


def test_measure_repo_drops_the_old_rows_of_a_tool_whose_index_now_failed(tmp_path,
                                                                          monkeypatch):
    out = tmp_path / 'out'
    out.mkdir()
    old = [dict(repo='r', set='describe', id='q', tool='codanna', round=0, files=['stale']),
           dict(repo='r', set='history', id='h', tool='codanna', round=0, files=['other set']),
           dict(repo='r', set='describe', id='q', tool='probe', round=0, files=['kept'])]
    (out / 'calls-r.jsonl').write_text(''.join(json.dumps(r) + '\n' for r in old))
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path, programs={})
    q = Question('describe', 'r', 'q', 'describe', 'text', ('a.py',))
    status = {'codanna': 'index failed: did not finish in 600 s',
              'probe': 'not run: no systemd user scope to hold its memory cap'}
    run.measure_repo(ctx, [q], ['codanna', 'probe'], 0, status, out)
    rows = [json.loads(line) for line in (out / 'calls-r.jsonl').read_text().splitlines()]
    assert sorted(r['files'][0] for r in rows) == ['kept', 'other set']


def test_any_parser_error_is_an_unparsable_call_not_a_crash(tmp_path):
    class Odd(Echo):
        def parse(self, out, tree):
            return None['results']  # TypeError, as from `"results": null`
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path,
                        programs=dict(echo='/bin/echo'))
    q = Question('describe', 'r', 'q', 'describe', 'text', ('a.py',))
    row = run.call(Odd(), q, ctx, keep=True)
    assert row['error'].startswith('unparsable output: ') and row['files'] == []


def test_a_partial_run_updates_only_its_own_programs_versions(tmp_path, monkeypatch):
    (tmp_path / 'versions.json').write_text(json.dumps(
        {'versions': {'codanna': 'codanna 0.18.0', 'rg': 'ripgrep 14'}}))
    monkeypatch.setattr(run, 'versions', lambda programs, only=None: {
        p: f'{p} new' for p in only})
    run.record_versions(tmp_path, {'rg': '/bin/rg', 'codanna': '/bin/codanna'}, ['rg-l'])
    got = json.loads((tmp_path / 'versions.json').read_text())['versions']
    assert got == {'codanna': 'codanna 0.18.0', 'rg': 'rg new'}


def test_index_repo_settles_the_tree_right_before_codecite_indexes(tmp_path, monkeypatch):
    # codecite hashes, on every query, each file modified within 2 s of its
    # index run: a tree indexed straight after checkout pays that on every
    # timed call, which no real checkout does.
    events = []
    monkeypatch.setattr(run, 'settle', lambda tree: events.append('settle'))
    monkeypatch.setattr(run, 'measured', lambda step, *a, **k: events.append(step[0]) or
                        run.Measured(0, b'', b'', 1.0, 1.0, 1, False))
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path / 'run',
                        programs=dict(codecite='/bin/codecite', codegraph='/bin/codegraph'))
    run.index_repo(ctx, ['codecite-search', 'codegraph-query'], tmp_path, fresh=False)
    assert events == ['/bin/codegraph', 'settle', '/bin/codecite']


def test_settle_refreshes_git_and_waits_out_the_racy_window(tmp_path, monkeypatch):
    # The wait comes first, so git writes its index after every file is RACY_SECONDS old
    # and no entry is racily clean.
    events = []
    monkeypatch.setattr(run.subprocess, 'run', lambda cmd, **k: events.append(cmd) or
                        subprocess.CompletedProcess(cmd, 0, b'', b''))
    monkeypatch.setattr(run.time, 'time', lambda: 100.5)
    monkeypatch.setattr(run.time, 'sleep', events.append)
    (tmp_path / '.git').mkdir()
    os.utime(tmp_path / '.git', (50.0, 50.0))
    (tmp_path / 'f').write_text('')
    os.utime(tmp_path / 'f', (99.5, 99.5))
    os.utime(tmp_path, (50.0, 50.0))
    run.settle(tmp_path)
    assert events == [pytest.approx(99.5 + run.RACY_SECONDS - 100.5),
                      ['git', 'update-index', '-q', '--refresh']]


def test_settle_does_not_wait_for_an_old_tree_or_look_inside_git(tmp_path, monkeypatch):
    monkeypatch.setattr(run.subprocess, 'run', lambda cmd, **k:
                        subprocess.CompletedProcess(cmd, 0, b'', b''))
    monkeypatch.setattr(run.time, 'time', lambda: 1000.0)
    slept = []
    monkeypatch.setattr(run.time, 'sleep', slept.append)
    (tmp_path / '.git').mkdir()
    (tmp_path / '.git' / 'index').write_text('')  # just written, and ignored
    (tmp_path / 'f').write_text('')
    os.utime(tmp_path / 'f', (10.0, 10.0))
    os.utime(tmp_path, (10.0, 10.0))
    run.settle(tmp_path)
    assert slept == []


def test_settle_stops_the_run_when_git_cannot_refresh_its_index(tmp_path, monkeypatch):
    # An unrefreshed index would move the stat codecite records on the next refresh,
    # bringing back the latency settle exists to remove, so a git failure is not ignored.
    monkeypatch.setattr(run.subprocess, 'run', lambda cmd, **k: subprocess.CompletedProcess(
        cmd, 128, b'', b'fatal: Unable to create index.lock: File exists'))
    monkeypatch.setattr(run.time, 'sleep', lambda s: None)
    (tmp_path / '.git').mkdir()
    with pytest.raises(run.RunError, match='index.lock'):
        run.settle(tmp_path)


def test_settle_skips_git_for_a_tree_that_is_not_a_repository(tmp_path, monkeypatch):
    monkeypatch.setattr(run.subprocess, 'run', lambda cmd, **k: pytest.fail(f'ran {cmd}'))
    monkeypatch.setattr(run.time, 'time', lambda: 1000.0)
    (tmp_path / 'f').write_text('')
    os.utime(tmp_path / 'f', (10.0, 10.0))
    os.utime(tmp_path, (10.0, 10.0))
    run.settle(tmp_path)


def test_settle_names_git_when_it_is_not_installed(tmp_path, monkeypatch):
    def missing(cmd, **k):
        raise FileNotFoundError(2, 'No such file or directory', 'git')
    monkeypatch.setattr(run.subprocess, 'run', missing)
    monkeypatch.setattr(run.time, 'sleep', lambda s: None)
    (tmp_path / '.git').mkdir()
    with pytest.raises(run.RunError, match='could not run git'):
        run.settle(tmp_path)


def test_settle_refuses_a_tree_modified_in_the_future(tmp_path, monkeypatch):
    # A future mtime keeps codecite's racy window open however long we wait.
    monkeypatch.setattr(run.time, 'time', lambda: 1000.0)
    monkeypatch.setattr(run.time, 'sleep', lambda s: pytest.fail(f'slept {s} s'))
    (tmp_path / 'f').write_text('')
    os.utime(tmp_path / 'f', (5000.0, 5000.0))
    os.utime(tmp_path, (10.0, 10.0))
    with pytest.raises(run.RunError, match='in the future'):
        run.settle(tmp_path)


def test_a_settle_failure_keeps_the_indexes_already_measured(tmp_path, monkeypatch):
    def broken(tree):
        raise run.RunError('git status failed')
    monkeypatch.setattr(run, 'settle', broken)
    monkeypatch.setattr(run, 'measured', lambda step, *a, **k:
                        run.Measured(0, b'', b'', 1000.0, 500.0, 1024, False))
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path / 'run',
                        programs=dict(codecite='/bin/codecite', codegraph='/bin/codegraph'))
    status = run.index_repo(ctx, ['codecite-search', 'codegraph-query'], tmp_path, fresh=False)
    assert status['codecite-search'] == 'index failed: git status failed'
    got = json.loads((tmp_path / 'index.json').read_text())['r']
    assert got['codegraph-query']['seconds'] == 1.0
    assert got['codecite-search']['error'] == 'git status failed'


def commit_one_file(tree):
    def git(*args):
        subprocess.run(['git', '-c', 'user.name=t', '-c', 'user.email=t@t', *args],
                       cwd=tree, check=True, capture_output=True)
    git('init', '-q')
    (tree / 'f').write_text('a')
    git('add', 'f')
    git('commit', '-qm', 'one')


def test_settle_refreshes_a_clean_real_checkout(tmp_path, monkeypatch):
    commit_one_file(tmp_path)
    os.utime(tmp_path / 'f', (1000.0, 1000.0))  # the index must be rewritten
    monkeypatch.setattr(run.time, 'sleep', lambda s: None)
    run.settle(tmp_path)
    cached = subprocess.run(['git', 'ls-files', '--debug', 'f'], cwd=tmp_path, check=True,
                            capture_output=True, text=True).stdout
    assert 'mtime: 1000:0' in cached  # the index now holds f's new stat
    assert not (tmp_path / '.git' / 'index.lock').exists()


def test_settle_stops_the_run_when_another_git_holds_the_index_lock(tmp_path, monkeypatch):
    # Real git: `git status` exits 0 here without refreshing the index;
    # `git update-index --refresh` fails because it must write it.
    commit_one_file(tmp_path)
    os.utime(tmp_path / 'f', (1000.0, 1000.0))  # its stat no longer matches the index
    (tmp_path / '.git' / 'index.lock').write_text('')
    monkeypatch.setattr(run.time, 'sleep', lambda s: None)
    with pytest.raises(run.RunError, match='index.lock'):
        run.settle(tmp_path)

