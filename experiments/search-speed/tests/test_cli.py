"""The CLI turns every expected failure into one clean error line."""

import json
import subprocess

import pytest
from click.testing import CliRunner

from search_speed import cli, mcp


@pytest.mark.parametrize('error', [
    subprocess.CalledProcessError(128, ['git', 'clone']),
    mcp.McpError('initialize failed'),
    json.JSONDecodeError('Expecting value', '', 0),
])
def test_measure_reports_failures_cleanly(monkeypatch, tmp_path, error):
    def boom(*args, **kwargs):
        raise error

    monkeypatch.setattr(cli, 'do_measure', boom)
    result = CliRunner().invoke(cli.main, ['measure', '--run-dir', str(tmp_path)])
    assert result.exit_code == 1
    assert result.output.startswith('Error: ') and 'Traceback' not in result.output


def test_validate_checks_the_binary(tmp_path):
    result = CliRunner().invoke(cli.main, ['validate', '--run-dir', str(tmp_path),
                                           '--binary', str(tmp_path / 'nope')])
    assert result.exit_code == 1
    assert 'cargo build --release' in result.output


def test_detach_refuses_pid_0(monkeypatch, tmp_path):
    monkeypatch.setattr(cli, 'detach_process', lambda log: 0)
    result = CliRunner().invoke(cli.main, ['run', '--run-dir', str(tmp_path / 'r'), '--detach'])
    assert result.exit_code == 1
    assert 'did not start' in result.output


def test_docs_writes_then_checks_the_page(tmp_path):
    from search_speed import docs
    out = tmp_path / 'results'
    out.mkdir()
    (out / 'calls-codecite.jsonl').write_text(json.dumps(dict(
        repo='codecite', id='q', tool='codecite-def', state='warm', round=1, ms=3.0, bytes=9,
        lines=1, exit=0, **{'class': 'exact-symbol'})) + '\n')
    (out / 'metadata.json').write_text(json.dumps({'repos': {'codecite': dict(
        commit='c', measured_at='2026-12-03T00:00:00+00:00', versions={'rg': 'ripgrep 15.1.0'},
        machine=dict(cpu='CPU', threads=2, memory_gb=4, os='Linux 6'))}}))
    page = tmp_path / 'page.md'
    page.write_text(f'# Page\n{docs.BEGIN}\n{docs.END}\n')
    args = ['docs', '--results', str(out), '--page', str(page)]
    stale = CliRunner().invoke(cli.main, [*args, '--check'])
    assert stale.exit_code == 1 and 'out of date' in stale.output
    assert CliRunner().invoke(cli.main, args).exit_code == 0
    assert 'CPU, 2 threads' in page.read_text()
    assert CliRunner().invoke(cli.main, [*args, '--check']).exit_code == 0


def test_machine_names_cpu_threads_memory_and_os():
    from search_speed import bench
    m = bench.machine()
    assert set(m) == {'cpu', 'threads', 'memory_gb', 'os'}
    assert m['threads'] >= 1 and m['os']


def test_machine_reads_memory_even_without_cpuinfo(monkeypatch):
    from search_speed import bench
    real = bench.Path.read_text

    def read_text(self, *args, **kwargs):
        if str(self) == '/proc/cpuinfo':
            raise OSError('no cpuinfo')
        return real(self, *args, **kwargs)

    monkeypatch.setattr(bench.Path, 'read_text', read_text)
    m = bench.machine()
    assert m['memory_gb'] is not None and m['cpu']
