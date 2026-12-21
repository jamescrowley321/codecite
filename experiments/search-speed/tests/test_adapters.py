"""The line-printing tools' parsers, server replies, and zoekt-webserver as a server."""

import json
import socket
import sys
import textwrap
from pathlib import Path

import pytest
from side_by_side import tools

from search_speed import adapters, mcp, webserver

TREE = Path('/w/fx')


def test_line_output_is_parsed_to_files_in_order():
    out = 'src/b.rs:12:fn a() {}\nsrc/a.rs:3:a();\nsrc/b.rs:40:a\n'
    for name in ('rg-n', 'git-grep'):
        hits = adapters.ADAPTERS[name].parse(out, TREE)
        assert tools.files(hits) == ['src/b.rs', 'src/a.rs']
        assert hits[0] == tools.Hit('src/b.rs', 12)


def test_codecite_grep_parses_citations():
    # As `codecite grep` prints: a header, then `<citation>: <line>`.
    out = ('2 matches · indexed 2026-12-12T07:42:52Z\n'
           'fx@39e9e62aacec:evals/contract.test.mjs#L14: import { runParseStep } from "x";\n'
           'fx@39e9e62aacec:evals/lib/harness.mjs#L104: export async function runParseStep(\n')
    assert adapters.ADAPTERS['codecite-grep'].parse(out, TREE) == [
        tools.Hit('evals/contract.test.mjs', 14), tools.Hit('evals/lib/harness.mjs', 104)]


def test_query_for_each_kind():
    one = adapters.query_for({'class': 'rare-term', 'text': 'abandon'})
    assert one == tools.Query(text='abandon', keywords=('abandon',), symbol='abandon')
    multi = adapters.query_for({'class': 'natural-language', 'text': 'how is x done',
                                'keywords': ['x', 'done']})
    assert multi == tools.Query(text='how is x done', keywords=('x', 'done'))


def test_alternation_escapes_each_keyword():
    query = tools.Query(text='t', keywords=('a.b', 'c'))
    assert adapters.alternation(query) == r'a\.b|c'


def test_hot_hits_from_each_server():
    codecite = {'result': {'structuredContent': {'results': [
        {'citation': 'fx@0123abc:src/a.rs#L1-L9', 'snippet': 'x'},
        {'citation': 'fx@0123abc:src/b.rs#L4'}]}}}
    assert adapters.hot_hits('codecite-search', codecite, TREE) == [
        tools.Hit('src/a.rs', 1, 9), tools.Hit('src/b.rs', 4, None)]
    zoekt = {'Result': {'Files': [{'FileName': 'z.go'}, {'FileName': 'y.go'}]}}
    assert tools.files(adapters.hot_hits('zoekt', zoekt, TREE)) == ['z.go', 'y.go']
    assert adapters.hot_hits('zoekt', {'Result': {'Files': None}}, TREE) == []
    explore = {'result': {'content': [{'type': 'text', 'text': '**`src/c.rs`**\n10\tfn c()'}]}}
    assert adapters.hot_hits('codegraph-explore', explore, TREE) == [
        tools.Hit('src/c.rs', 10, 10)]


def test_every_tool_has_an_adapter_and_every_strict_tool_exists():
    from search_speed import results
    assert set(results.TOOLS) == set(adapters.ADAPTERS)
    assert set(adapters.STRICT) <= set(adapters.ADAPTERS)


FAKE_ZOEKT = textwrap.dedent('''
    import json, sys
    from http.server import BaseHTTPRequestHandler, HTTPServer

    class Handler(BaseHTTPRequestHandler):
        protocol_version = 'HTTP/1.1'

        def reply(self, status, body):
            data = json.dumps(body).encode()
            self.send_response(status)
            self.send_header('Content-Length', str(len(data)))
            self.end_headers()
            self.wfile.write(data)

        def do_GET(self):
            self.reply(200 if self.path == '/readyz' else 404, {})

        def do_POST(self):
            args = json.loads(self.rfile.read(int(self.headers['Content-Length'])))
            if args['Q'] == 'bad':
                return self.reply(400, {'Error': 'bad query'})
            if args['Q'] == 'crash':
                data = b'internal error'
                self.send_response(500)
                self.send_header('Content-Length', str(len(data)))
                self.end_headers()
                return self.wfile.write(data)
            if args['Q'] == 'list':
                return self.reply(200, ['not', 'an', 'object'])
            if args['Q'] == 'drop':
                self.close_connection = True
                return
            self.reply(200, {'Result': {'Files': [{'FileName': args['Q'] + '.go'}]}})

        def log_message(self, *args):
            pass

    HTTPServer(('127.0.0.1', int(sys.argv[1])), Handler).serve_forever()
''')


def test_zoekt_session_round_trip(tmp_path):
    script = tmp_path / 'fake_zoekt.py'
    script.write_text(FAKE_ZOEKT)
    session = webserver.Session(lambda port: [sys.executable, str(script), str(port)],
                                cwd=tmp_path, env=None, stderr=tmp_path / 'log')
    try:
        reply, size, ms = session.call_tool('search', {'Q': 'main', 'Opts': {}})
        assert reply == {'Result': {'Files': [{'FileName': 'main.go'}]}}
        assert size == len(json.dumps(reply)) and ms > 0
        bad, _size, _ms = session.call_tool('search', {'Q': 'bad', 'Opts': {}})
        assert bad == {'Error': 'bad query', 'status': 400}
        crash, _size, _ms = session.call_tool('search', {'Q': 'crash', 'Opts': {}})
        assert crash == {'Error': 'internal error', 'status': 500}
        listed, _size, _ms = session.call_tool('search', {'Q': 'list', 'Opts': {}})
        assert listed['Error'].startswith('reply is not a JSON object')
        with pytest.raises(mcp.McpError, match='request failed'):
            session.call_tool('search', {'Q': 'drop', 'Opts': {}})
        # The session reconnects after a dropped connection.
        again, _size, _ms = session.call_tool('search', {'Q': 'main', 'Opts': {}})
        assert again == reply
    finally:
        session.close()
    assert session.proc.poll() is not None


def test_zoekt_session_reports_a_server_that_exits(tmp_path):
    with pytest.raises(mcp.McpError, match='exited'):
        webserver.Session(lambda port: [sys.executable, '-c', 'raise SystemExit(3)'],
                          cwd=tmp_path, env=None, stderr=tmp_path / 'log')


def test_zoekt_session_retries_a_port_taken_before_it_binds(tmp_path, monkeypatch):
    script = tmp_path / 'fake_zoekt.py'
    script.write_text(FAKE_ZOEKT)
    taken = socket.socket()
    taken.bind(('127.0.0.1', 0))
    ports = iter([taken.getsockname()[1]])
    real = webserver.free_port
    monkeypatch.setattr(webserver, 'free_port', lambda: next(ports, None) or real())
    session = webserver.Session(lambda port: [sys.executable, str(script), str(port)],
                                cwd=tmp_path, env=None, stderr=tmp_path / 'log')
    try:
        assert session.port != taken.getsockname()[1]
        assert session.call_tool('search', {'Q': 'main', 'Opts': {}})[0]['Result']
    finally:
        session.close()
        taken.close()


# zoekt-webserver started without -rpc: ready, but its JSON API is a 404.
NO_API = FAKE_ZOEKT.replace('''        args = json.loads(''', '''\
        data = b'404 page not found'
        self.send_response(404)
        self.send_header('Content-Length', str(len(data)))
        self.end_headers()
        return self.wfile.write(data)
        args = json.loads(''')


def test_a_server_without_its_json_api_fails_at_start_not_on_every_call(tmp_path):
    script = tmp_path / 'no_api.py'
    script.write_text(NO_API)
    assert '404 page not found' in NO_API
    started = []
    real = webserver.subprocess.Popen

    def popen(*args, **kwargs):
        started.append(real(*args, **kwargs))
        return started[-1]

    webserver.subprocess.Popen = popen
    try:
        with pytest.raises(mcp.McpError, match=r'/api/search answered 404: 404 page not found; '
                                               r'its JSON API is off \(it needs -rpc\)'):
            webserver.Session(lambda port: [sys.executable, str(script), str(port)],
                              cwd=tmp_path, env=None, stderr=tmp_path / 'log')
    finally:
        webserver.subprocess.Popen = real
    # One start, not three: the server is up, so another port would not help. It is stopped.
    assert len(started) == 1 and started[0].poll() is not None


def test_a_reply_that_is_not_the_json_api_fails_at_start_too(tmp_path):
    # With neither -rpc nor -html=false the path answers 200 with a page, not JSON.
    script = tmp_path / 'page_server.py'
    script.write_text(FAKE_ZOEKT.replace("self.reply(200, {'Result': {'Files': [{'FileName': "
                                         "args['Q'] + '.go'}]}})", "self.reply(200, 'a page')"))
    with pytest.raises(mcp.McpError, match='answered 200: reply is not a JSON object'):
        webserver.Session(lambda port: [sys.executable, str(script), str(port)],
                          cwd=tmp_path, env=None, stderr=tmp_path / 'log')
