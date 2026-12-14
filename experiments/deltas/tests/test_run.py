import json
import sys
from pathlib import Path

import pytest
from side_by_side import tools

from deltas import run, updates


class Echo(tools.Adapter):
    """A fake tool: prints the paths given in the question's text, and a stale warning."""

    name, program = 'echo', 'python'

    def argv(self, query, ctx):
        script = ('import sys; print(*sys.argv[1].split(","), sep="\\n"); '
                  'print("codecite: stale: r (HEAD moved); run codecite index", '
                  'file=sys.stderr)')
        return [sys.executable, '-c', script, query.text]


def test_ask_marks_missing_files_and_a_stale_warning(tmp_path):
    (tmp_path / 'here.py').write_text('x')
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path)
    q = dict(id='r/e1/added/x', kind='added', symbol='here.py,gone.py')
    row = run.ask(Echo(), q, ctx, timeout=30)
    assert row['files'] == ['here.py', 'gone.py']
    assert row['missing'] == ['gone.py']
    assert row['warned'] is True and row['error'] is None
    assert row['stderr'] and 'stale' in row['stderr'][0]


def test_every_adapter_has_an_update_kind():
    for name in tools.ADAPTERS:
        assert updates.update_for(name).kind in ('incremental', 'on search', 'rebuild', 'none')


def test_updaters_run_each_base_once_codecite_last():
    got = updates.updaters(['codecite-def', 'codecite-search', 'rg-l', 'codegraph-explore',
                            'zoekt', 'probe'])
    assert got == ['codegraph-query', 'zoekt', 'codecite-search']


def test_update_argv_per_tool(tmp_path):
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path,
                        programs={p: f'/bin/{p}' for p in tools.PROGRAMS})

    def argv(name):
        return updates.UPDATES[name].argv(tools.ADAPTERS[name], ctx)

    assert argv('codecite-search') == [['/bin/codecite', 'index']]
    assert argv('codegraph-query') == [['/bin/codegraph', 'sync', '.']]
    assert argv('codanna') == [['/bin/codanna', 'index', '.']]
    assert argv('ck') == [['/bin/ck', '--index', '.']]
    assert argv('zoekt') == tools.ADAPTERS['zoekt'].index_argv(ctx)
    assert argv('semble') == tools.ADAPTERS['semble'].index_argv(ctx)
    assert argv('rg-l') == [] and argv('probe') == []


def test_update_stops_at_the_budget(tmp_path, monkeypatch):
    ctx = tools.Context(tree=tmp_path, corpus='r', run=tmp_path,
                        programs={'codecite': sys.executable})
    monkeypatch.setitem(updates.UPDATES, 'codecite-search', updates.Update('incremental'))
    monkeypatch.setattr(updates.Update, 'argv',
                        lambda self, a, c: [[sys.executable, '-c', 'import time; time.sleep(5)']])
    row = run.update('codecite-search', ctx, budget=1)
    assert row['over_budget'] and 'budget' in row['error']
    assert row['ms'] < 4000


def test_drop_follows_the_base_tool():
    status = {'codecite-search': 'not practical at this size: an update took over 60 s'}
    assert run.drop(['codecite-search', 'codecite-def', 'rg-l'], status) == ['rg-l']


def test_write_rows_keeps_other_tools(tmp_path):
    path = Path(tmp_path) / 'calls-r.jsonl'
    run.write_rows(path, [dict(tool='a', ms=1), dict(tool='b', ms=2)], ['a', 'b'])
    run.write_rows(path, [dict(tool='a', ms=3)], ['a'])
    text = path.read_text()
    assert '"ms": 2' in text and '"ms": 3' in text and '"ms": 1' not in text


def test_source_and_pin_come_from_the_committed_manifests():
    assert run.source_of('keycloak') == 'https://github.com/keycloak/keycloak'
    assert run.pin_of('keycloak') == 'd0284ffeb094f3b1e8b2c5a528d2d1c6314a33b1'
    assert run.source_of('codecite') == 'https://github.com/jamescrowley321/codecite'
    assert len(run.pin_of('codecite')) == 40


def test_index_all_builds_the_index_a_shared_tool_reads(tmp_path, monkeypatch):
    seen = []
    monkeypatch.setattr(run.sbs, 'index_repo',
                        lambda ctx, names, out, timeout, fresh: seen.append(list(names)) or {})
    run.index_all(None, ['codecite-def', 'rg-l'], tmp_path, 1)
    assert seen == [['codecite-def', 'rg-l', 'codecite-search']]


def test_write_rows_replaces_the_shared_update_rows_and_merges_sizes(tmp_path):
    path = Path(tmp_path) / 'calls-r.jsonl'
    run.write_rows(path, [dict(type='update', tool='codecite-search', ms=1),
                          dict(type='query', tool='codecite-search', ms=2),
                          dict(type='sizes', after_deltas={'codecite-def': 1, 'zoekt': 9})],
                   ['codecite-search', 'codecite-def', 'zoekt'])
    run.write_rows(path, [dict(type='update', tool='codecite-search', ms=3),
                          dict(type='sizes', after_deltas={'codecite-def': 5})],
                   ['codecite-def'])
    rows = [json.loads(ln) for ln in path.read_text().splitlines()]
    updates = [r['ms'] for r in rows if r['type'] == 'update']
    sizes = [r for r in rows if r['type'] == 'sizes']
    assert updates == [3]
    assert [r['ms'] for r in rows if r['type'] == 'query'] == [2]
    assert len(sizes) == 1 and sizes[0]['after_deltas'] == {'codecite-def': 5, 'zoekt': 9}


def fake_run(tmp_path, monkeypatch, replay):
    monkeypatch.setattr(run.lb, 'read', lambda: {'r': dict(pin='p', deltas=[])})
    monkeypatch.setattr(run, 'prepare_tree', lambda run_dir, repo, pin: tmp_path)
    monkeypatch.setattr(run, 'index_all', lambda *a: {})
    monkeypatch.setattr(run.sbs, 'versions', lambda programs: {})
    monkeypatch.setattr(run.sbs, 'machine', lambda: dict(cpu='CPU'))
    monkeypatch.setattr(run, 'replay', replay)
    programs = {a.program: '/bin/true' for a in tools.ADAPTERS.values()}
    return lambda names: run.run(tmp_path / 'run', ['r'], names, 0, out=tmp_path / 'out',
                                 programs=programs)


def test_a_failed_replay_keeps_its_rows_and_is_marked_partial(tmp_path, monkeypatch):
    def replay(ctx, entry, names, status, rounds, out, *a, rows):
        rows.append(dict(type='query', tool='rg-l', repo='r', ms=1))
        raise OSError('disk full')

    go = fake_run(tmp_path, monkeypatch, replay)
    with pytest.raises(OSError):
        go(['rg-l'])
    assert '"tool": "rg-l"' in (tmp_path / 'out' / 'calls-r.jsonl').read_text()
    meta = json.loads((tmp_path / 'out' / 'metadata.json').read_text())['r']
    assert 'disk full' in meta['partial']


def test_a_partial_rerun_keeps_other_tools_status(tmp_path, monkeypatch):
    def replay(ctx, entry, names, status, rounds, out, *a, rows):
        if 'ck' in names:
            status['ck'] = 'not practical at this size: first index over 600 s'

    go = fake_run(tmp_path, monkeypatch, replay)
    go(['ck', 'rg-l'])
    go(['rg-l'])
    meta = json.loads((tmp_path / 'out' / 'metadata.json').read_text())['r']
    assert meta['tools']['ck'].startswith('not practical')
    assert [r['tools'] for r in meta['runs']] == [['ck', 'rg-l'], ['rg-l']]
    assert 'partial' not in meta
