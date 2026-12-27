"""A minimal MCP client over stdio: one long-lived server, newline-delimited JSON-RPC."""

import json
import os
import select
import subprocess
import time
from pathlib import Path

PROTOCOL = '2025-06-18'


class McpError(Exception):
    pass


class LineReader:
    """Whole lines from a pipe's file descriptor, with a timeout per line."""

    def __init__(self, fd):
        self.fd = fd
        self.buffer = b''

    def readline(self, timeout):
        deadline = time.monotonic() + timeout
        while b'\n' not in self.buffer:
            left = deadline - time.monotonic()
            if left <= 0:
                raise McpError(f'no reply within {timeout} s')
            ready, _, _ = select.select([self.fd], [], [], left)
            if not ready:
                continue
            chunk = os.read(self.fd, 1 << 16)
            if not chunk:
                raise McpError('server closed its stdout')
            self.buffer += chunk
        line, _, self.buffer = self.buffer.partition(b'\n')
        return line


class Session:
    """One MCP server, initialized. `call_tool` times a tools/call round trip. `timeout` is
    for each call's reply; the server has `start_timeout` seconds to answer `initialize`."""

    def __init__(self, argv, cwd, env, stderr, timeout=600, start_timeout=600):
        self.timeout = timeout
        self.next_id = 0
        stderr = Path(stderr)
        stderr.parent.mkdir(parents=True, exist_ok=True)
        self.stderr = stderr.open('ab')
        self.proc = subprocess.Popen(argv, cwd=cwd, env=env, stdin=subprocess.PIPE,
                                     stdout=subprocess.PIPE, stderr=self.stderr)
        self.reader = LineReader(self.proc.stdout.fileno())
        try:
            reply, _size, _ms = self.request('initialize', dict(
                protocolVersion=PROTOCOL, capabilities={},
                clientInfo=dict(name='search-speed', version='0')), timeout=start_timeout)
            if 'error' in reply:
                raise McpError(f"initialize failed: {reply['error']}")
            self.send(dict(jsonrpc='2.0', method='notifications/initialized'))
        except BaseException:
            self.proc.kill()
            self.close()
            raise

    def send(self, message):
        self.write(json.dumps(message).encode() + b'\n')

    def write(self, data):
        self.proc.stdin.write(data)
        self.proc.stdin.flush()

    def request(self, method, params, timeout=None):
        """(reply, reply bytes, wall ms) for one request; server notifications are skipped.
        The clock runs from the encoded request being written to the reply's line being
        read, before it is parsed: the same two points `webserver.Session.post` times."""
        timeout = timeout or self.timeout
        self.next_id += 1
        wanted = self.next_id
        data = json.dumps(dict(jsonrpc='2.0', id=wanted, method=method,
                               params=params)).encode() + b'\n'
        start = time.monotonic()
        self.write(data)
        while True:
            line = self.reader.readline(timeout)
            done = time.monotonic()
            if not line.strip():
                continue
            message = json.loads(line)
            if not isinstance(message, dict):
                raise McpError(f'reply is not a JSON object: {message!r:.100}')
            if message.get('id') == wanted and 'method' not in message:
                return message, len(line), (done - start) * 1000
            if 'method' in message and 'id' in message:
                raise McpError(f"server sent a request the benchmark can't answer: {message}")

    def call_tool(self, name, arguments, timeout=None):
        """`timeout` is this one call's wait for a reply, in place of the session's."""
        return self.request('tools/call', dict(name=name, arguments=arguments), timeout=timeout)

    def close(self):
        try:
            self.proc.stdin.close()
            self.proc.wait(timeout=10)
        except (subprocess.TimeoutExpired, BrokenPipeError):
            self.proc.kill()
            self.proc.wait()
        finally:
            self.proc.stdout.close()
            self.stderr.close()
