"""Runner pieces that need no tools: the memory cap, the timed sample, merged calls."""

import json
from pathlib import Path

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
    old = [dict(repo='r', id='q', tool='other', round=0), dict(repo='r', id='q', tool='echo',
                                                                round=0, files=['old'])]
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
