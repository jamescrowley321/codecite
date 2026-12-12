import sys
from pathlib import Path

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
