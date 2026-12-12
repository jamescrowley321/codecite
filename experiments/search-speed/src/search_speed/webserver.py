"""zoekt as a server: one `zoekt-webserver` per repository, its JSON API over one kept-alive
HTTP connection. `call_tool` has `mcp.Session`'s shape, so the hot state times both alike."""

import http.client
import json
import socket
import subprocess
import time
from pathlib import Path

from search_speed.mcp import McpError


def free_port():
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        return sock.getsockname()[1]


class Session:
    """One zoekt-webserver on a free local port, ready once its API answers."""

    def __init__(self, argv_for_port, cwd, env, stderr, timeout=600, start_timeout=120):
        self.timeout = timeout
        self.port = free_port()
        stderr = Path(stderr)
        stderr.parent.mkdir(parents=True, exist_ok=True)
        self.stderr = stderr.open('ab')
        self.proc = subprocess.Popen(argv_for_port(self.port), cwd=cwd, env=env,
                                     stdin=subprocess.DEVNULL, stdout=self.stderr,
                                     stderr=self.stderr)
        self.conn = None
        try:
            self.wait_ready(start_timeout)
        except BaseException:
            self.close()
            raise

    def wait_ready(self, start_timeout):
        """Poll /readyz until it answers 200: zoekt-webserver loads its shards in the
        background and says when the first load is done."""
        deadline = time.monotonic() + start_timeout
        while True:
            if self.proc.poll() is not None:
                raise McpError(f'zoekt-webserver exited {self.proc.returncode} before it '
                               'answered')
            try:
                self.connect()
                self.conn.request('GET', '/readyz')
                response = self.conn.getresponse()
                response.read()
                if response.status == 200:
                    return
            except (OSError, http.client.HTTPException, ValueError):
                self.conn = None
            if time.monotonic() > deadline:
                raise McpError(f'zoekt-webserver did not answer within {start_timeout} s')
            time.sleep(0.2)

    def connect(self):
        self.conn = http.client.HTTPConnection('127.0.0.1', self.port, timeout=self.timeout)

    def post(self, path, body):
        """(reply, reply bytes, wall ms) for one POST on the kept-alive connection."""
        data = json.dumps(body).encode()
        start = time.monotonic()
        self.conn.request('POST', path, body=data,
                          headers={'Content-Type': 'application/json'})
        response = self.conn.getresponse()
        raw = response.read()
        ms = (time.monotonic() - start) * 1000
        reply = json.loads(raw)
        if response.status != 200:
            reply = dict(reply, status=response.status)
        return reply, len(raw), ms

    def call_tool(self, _name, arguments):
        return self.post('/api/search', arguments)

    def close(self):
        if self.conn is not None:
            self.conn.close()
        if self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()
        self.stderr.close()
