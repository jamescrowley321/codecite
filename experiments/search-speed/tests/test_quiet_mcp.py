"""Unit tests for the quiet-machine wait and the stdio MCP client."""

import sys
import textwrap

import pytest

from search_speed import mcp, quiet


class Clock:
    def __init__(self):
        self.now = 0.0

    def __call__(self):
        return self.now

    def sleep(self, seconds):
        self.now += seconds


def samples(*values):
    values = list(values)
    return lambda: values.pop(0) if len(values) > 1 else values[0]


def test_is_quiet():
    assert quiet.is_quiet(1.0, [], 3.0)
    assert not quiet.is_quiet(3.0, [], 3.0)
    assert not quiet.is_quiet(0.5, ['rustc'], 3.0)


def test_waits_for_a_quiet_streak():
    clock = Clock()
    # Busy, then quiet for long enough: a busy sample restarts the streak.
    sample = samples((5.0, []), (1.0, []), (1.0, ['cargo']), (1.0, []))
    got = quiet.wait_quiet(3.0, seconds=30, timeout=1000, poll=10, sample=sample, clock=clock,
                           sleep=clock.sleep)
    assert got['quiet'] is True
    # Quiet from t=30 on (the cargo sample at t=20), so the streak reaches 30 s at t=60.
    assert got['waited_seconds'] == 60


def test_gives_up_at_the_timeout():
    clock = Clock()
    got = quiet.wait_quiet(3.0, seconds=30, timeout=100, poll=10, sample=samples((9.0, [])),
                           clock=clock, sleep=clock.sleep)
    assert got['quiet'] is False
    assert got['waited_seconds'] == 100


def test_busy_processes(tmp_path):
    for pid, comm in (('1', 'systemd'), ('22', 'rustc'), ('33', 'cargo'), ('self', 'x')):
        (tmp_path / pid).mkdir()
        (tmp_path / pid / 'comm').write_text(comm + '\n')
    assert quiet.busy_processes(tmp_path) == ['cargo', 'rustc']


SERVER = textwrap.dedent('''
    import json, sys
    for line in sys.stdin:
        m = json.loads(line)
        if 'id' not in m:
            continue
        if m['method'] == 'tools/call':
            print(json.dumps({'jsonrpc': '2.0', 'method': 'notifications/message'}))
            result = {'content': [{'type': 'text', 'text': m['params']['name']}]}
        else:
            result = {'protocolVersion': '2025-06-18'}
        print(json.dumps({'jsonrpc': '2.0', 'id': m['id'], 'result': result}), flush=True)
''')


def test_session_round_trip(tmp_path):
    session = mcp.Session([sys.executable, '-c', SERVER], cwd=tmp_path, env=None,
                          stderr=tmp_path / 'logs' / 'server.log')
    try:
        reply, size, ms = session.call_tool('search', {'query': 'x'})
        assert reply['result']['content'][0]['text'] == 'search'
        assert size > 0 and ms > 0
        reply, _size, _ms = session.call_tool('grep', {})
        assert reply['id'] == 3
    finally:
        session.close()


def test_one_call_can_wait_less_than_the_session_does(tmp_path):
    silent = SERVER.replace("if m['method'] == 'tools/call':",
                            "if m['method'] == 'tools/call' and m['params']['name'] == 'hang':\n"
                            "        continue\n"
                            "    if m['method'] == 'tools/call':")
    session = mcp.Session([sys.executable, '-c', silent], cwd=tmp_path, env=None,
                          stderr=tmp_path / 'server.log', timeout=600)
    try:
        assert session.call_tool('search', {}, timeout=30)[0]['result']
        with pytest.raises(mcp.McpError, match='no reply within 0.05 s'):
            session.call_tool('hang', {}, timeout=0.05)
    finally:
        session.close()


def test_session_reports_a_dead_server(tmp_path):
    with pytest.raises(mcp.McpError, match='closed'):
        mcp.Session([sys.executable, '-c', 'pass'], cwd=tmp_path, env=None,
                    stderr=tmp_path / 'server.log')


def test_session_kills_a_server_that_fails_initialize(tmp_path):
    refuse = textwrap.dedent('''
        import json, sys
        for line in sys.stdin:
            m = json.loads(line)
            print(json.dumps({'jsonrpc': '2.0', 'id': m['id'], 'error': {'code': 1}}), flush=True)
    ''')
    started = []
    real = mcp.subprocess.Popen

    def popen(*args, **kwargs):
        started.append(real(*args, **kwargs))
        return started[-1]

    mcp.subprocess.Popen = popen
    try:
        with pytest.raises(mcp.McpError, match='initialize failed'):
            mcp.Session([sys.executable, '-c', refuse], cwd=tmp_path, env=None,
                        stderr=tmp_path / 'server.log')
    finally:
        mcp.subprocess.Popen = real
    assert started[0].poll() is not None
