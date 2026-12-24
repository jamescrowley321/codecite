"""zoekt as a server: one `zoekt-webserver` per repository, its JSON API over one kept-alive
HTTP connection. `call_tool` has `mcp.Session`'s shape, so the server state times both alike."""

import http.client
import json
import socket
import subprocess
import time
from pathlib import Path

from search_speed.mcp import McpError

# A search that matches nothing, to ask whether the JSON API answers at all.
PROBE_QUERY = 'zzsearchspeedprobezz'


def free_port():
    with socket.socket() as sock:
        sock.bind(('127.0.0.1', 0))
        return sock.getsockname()[1]


class Session:
    """One zoekt-webserver on a free local port, ready once its API answers."""

    # A free port can be taken before zoekt-webserver binds it: a server that exits before it
    # answers is started again on another port, this many times in all.
    ATTEMPTS = 3

    def __init__(self, argv_for_port, cwd, env, stderr, timeout=600, start_timeout=120):
        self.timeout = timeout
        self.conn = self.proc = None
        stderr = Path(stderr)
        stderr.parent.mkdir(parents=True, exist_ok=True)
        self.stderr = stderr.open('ab')
        try:
            for attempt in range(1, self.ATTEMPTS + 1):
                self.port = free_port()
                self.proc = subprocess.Popen(argv_for_port(self.port), cwd=cwd, env=env,
                                             stdin=subprocess.DEVNULL, stdout=self.stderr,
                                             stderr=self.stderr)
                began = time.monotonic()
                try:
                    self.wait_ready(start_timeout)
                    # The probe is part of starting: it waits for what is left of the
                    # start allowance, never the (longer) call timeout.
                    left = start_timeout - (time.monotonic() - began)
                    self.set_timeout(max(0.05, min(self.timeout, left)))
                    try:
                        self.check_api()
                    finally:
                        self.set_timeout(self.timeout)
                    return
                except McpError:
                    if self.proc.poll() is None or attempt == self.ATTEMPTS:
                        raise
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
                pass
            if time.monotonic() > deadline:
                raise McpError(f'zoekt-webserver did not answer within {start_timeout} s')
            time.sleep(0.2)

    def check_api(self):
        """One probe search, before anything is timed: /readyz answering is not enough, since
        a zoekt-webserver started without -rpc is ready and has no JSON API (/api/search is a
        404, or an HTML page). Raising here retires the server at its start, named once,
        instead of recording a failed call for every question."""
        reply, _size, _ms = self.post('/api/search', {'Q': PROBE_QUERY, 'Opts': {}})
        if 'Error' in reply or not isinstance(reply.get('Result'), dict):
            status = reply.get('status', 200)
            what = reply.get('Error') or 'a reply with no Result object'
            raise McpError(f"zoekt-webserver's /api/search answered {status}: "
                           f'{str(what)[:200]}; its JSON API is off (it needs -rpc)')

    def connect(self):
        """A new connection, the previous one closed."""
        if self.conn is not None:
            self.conn.close()
        self.conn = http.client.HTTPConnection('127.0.0.1', self.port, timeout=self.timeout)

    def post(self, path, body):
        """(reply, reply bytes, wall ms) for one POST on the kept-alive connection. A non-200
        status or a reply that is not a JSON object comes back as {'Error': ..., 'status': ...};
        a request that fails on the wire raises McpError, and the next one reconnects."""
        data = json.dumps(body).encode()
        start = time.monotonic()
        try:
            self.conn.request('POST', path, body=data,
                              headers={'Content-Type': 'application/json'})
            response = self.conn.getresponse()
            raw = response.read()
        except (OSError, http.client.HTTPException) as error:
            self.connect()
            raise McpError(f'zoekt-webserver request failed: {error!r}') from error
        ms = (time.monotonic() - start) * 1000
        try:
            reply = json.loads(raw)
        except ValueError:
            reply = None
        if response.status != 200:
            text = raw.decode(errors='replace').strip()[:300] or response.reason
            error = reply.get('Error') if isinstance(reply, dict) else None
            return {'Error': error or text, 'status': response.status}, len(raw), ms
        if not isinstance(reply, dict):
            return ({'Error': f'reply is not a JSON object: {raw[:100]!r}', 'status': 200},
                    len(raw), ms)
        return reply, len(raw), ms

    def call_tool(self, _name, arguments, timeout=None):
        """`timeout` is this one call's wait for a reply, in place of the session's."""
        if timeout is None:
            return self.post('/api/search', arguments)
        self.set_timeout(timeout)
        try:
            return self.post('/api/search', arguments)
        finally:
            self.set_timeout(self.timeout)

    def set_timeout(self, timeout):
        self.conn.timeout = timeout
        if self.conn.sock is not None:
            self.conn.sock.settimeout(timeout)

    def close(self):
        if self.conn is not None:
            self.conn.close()
        if self.proc is not None and self.proc.poll() is None:
            self.proc.terminate()
            try:
                self.proc.wait(timeout=10)
            except subprocess.TimeoutExpired:
                self.proc.kill()
                self.proc.wait()
        self.stderr.close()
