"""The two server clients: MCP over stdio and zoekt-webserver over HTTP."""

import sys
import textwrap
import time
from types import SimpleNamespace

import pytest

from search_speed import mcp, webserver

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


def test_the_clock_stops_before_the_reply_is_parsed(tmp_path, monkeypatch):
    # zoekt's client stops its clock when the reply's bytes are read; so does this one, or
    # the two servers' times could not be set side by side.
    quiet = SERVER.replace("print(json.dumps({'jsonrpc': '2.0', 'method': "
                           "'notifications/message'}))", 'pass')
    session = mcp.Session([sys.executable, '-c', quiet], cwd=tmp_path, env=None,
                          stderr=tmp_path / 'server.log')
    real = mcp.json.loads

    def slow_loads(line):
        time.sleep(0.3)
        return real(line)

    monkeypatch.setattr(mcp.json, 'loads', slow_loads)
    try:
        _reply, _size, ms = session.call_tool('search', {})
        assert ms < 300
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


def test_a_reply_that_is_not_an_object_is_an_mcp_error(tmp_path):
    # An McpError is what `measure_step` records as one failed call.
    listy = SERVER.replace("result = {'content'",
                           "print('[1]', flush=True)\n        result = {'content'")
    session = mcp.Session([sys.executable, '-c', listy], cwd=tmp_path, env=None,
                          stderr=tmp_path / 'server.log')
    try:
        with pytest.raises(mcp.McpError, match=r'not a JSON object: \[1\]'):
            session.call_tool('search', {})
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


# zoekt-webserver's stand-in: ready at once, and a search takes as long as its body asks.
SLOW_HTTP = textwrap.dedent('''
    import json, sys, time
    from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

    class Handler(BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.1'

        def reply(self, body):
            data = json.dumps(body).encode()
            self.send_response(200)
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            self.reply({})

        def do_POST(self):
            body = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            time.sleep(body.get('sleep', 0))
            self.reply({'Result': {'Files': []}})

        def log_message(self, *args):
            pass

    ThreadingHTTPServer(('127.0.0.1', int(sys.argv[1])), Handler).serve_forever()
''')


def test_one_zoekt_call_can_wait_less_and_the_sessions_timeout_comes_back(tmp_path):
    session = webserver.Session(lambda port: [sys.executable, '-c', SLOW_HTTP, str(port)],
                                cwd=tmp_path, env=None, stderr=tmp_path / 'server.log',
                                timeout=30, start_timeout=20)
    try:
        reply, size, ms = session.call_tool('search', {})
        assert reply == {'Result': {'Files': []}} and size > 0 and ms > 0
        # A call given 0.2 s gives up on a 1.5 s reply at 0.2 s, not at the session's 30 s.
        with pytest.raises(mcp.McpError, match='request failed'):
            session.call_tool('search', {'sleep': 1.5}, timeout=0.2)
        # The session's own timeout is back, on the connection and on its socket.
        assert session.conn.timeout == 30
        reply, _size, ms = session.call_tool('search', {'sleep': 0.4})
        assert reply == {'Result': {'Files': []}} and ms >= 400
        assert session.conn.sock.gettimeout() == 30
        # And a call that answers inside its own timeout leaves it restored too.
        assert session.call_tool('search', {}, timeout=5)[0] == {'Result': {'Files': []}}
        assert session.conn.timeout == 30 and session.conn.sock.gettimeout() == 30
    finally:
        session.close()


def test_the_start_probe_waits_only_for_what_is_left_of_the_start(tmp_path):
    # Ready at once, but a search with no `sleep` of its own hangs for 5 s: the probe.
    hangs = SLOW_HTTP.replace("body.get('sleep', 0)", "body.get('sleep', 5)")
    began = time.monotonic()
    with pytest.raises(mcp.McpError, match='request failed'):
        webserver.Session(lambda port: [sys.executable, '-c', hangs, str(port)], cwd=tmp_path,
                          env=None, stderr=tmp_path / 'server.log', timeout=30,
                          start_timeout=1.0)
    # Given up within the 1 s start allowance (and a little teardown), not the 30 s a call
    # may take.
    assert time.monotonic() - began < 3


def test_every_start_attempt_shares_one_allowance(tmp_path, monkeypatch):
    # On a fake clock, each server exits after 0.7 s without answering: the second attempt
    # gets what is left of the 1 s, and there is no third.
    clock = SimpleNamespace(now=0.0)
    clock.monotonic = lambda: clock.now
    clock.sleep = lambda seconds: setattr(clock, 'now', clock.now + seconds)
    started = []

    class Server:
        returncode = 1

        def __init__(self, *_args, **_kwargs):
            self.exits = clock.now + 0.7
            started.append(self)

        def poll(self):
            return 1 if clock.now >= self.exits else None

        def terminate(self):
            self.exits = clock.now

        def wait(self, timeout):
            return 1

    def refused(_session):
        raise ConnectionRefusedError

    monkeypatch.setattr(webserver, 'time', clock)
    monkeypatch.setattr(webserver.subprocess, 'Popen', Server)
    monkeypatch.setattr(webserver.Session, 'connect', refused)
    with pytest.raises(mcp.McpError, match='did not answer within 1.0 s'):
        webserver.Session(lambda port: [], cwd=tmp_path, env=None,
                          stderr=tmp_path / 'server.log', start_timeout=1.0)
    assert len(started) == 2


def test_the_start_probe_leaves_the_sessions_timeout_in_place(tmp_path):
    session = webserver.Session(lambda port: [sys.executable, '-c', SLOW_HTTP, str(port)],
                                cwd=tmp_path, env=None, stderr=tmp_path / 'server.log',
                                timeout=30, start_timeout=5)
    try:
        assert session.conn.timeout == 30 and session.conn.sock.gettimeout() == 30
    finally:
        session.close()
