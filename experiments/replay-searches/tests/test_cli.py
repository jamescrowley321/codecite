"""The CLI's own steps: extract's log paths, fetch's filtering and its atomic unpacking."""

import io
import json
import subprocess
import zipfile

import pytest
from click.testing import CliRunner
from test_extract import call, eval_log

from replay_searches import cli


def test_extract_from_a_shallow_relative_dir(tmp_path, monkeypatch):
    monkeypatch.chdir(tmp_path)
    (tmp_path / 'a.eval').write_bytes(eval_log([
        {'epoch': 1, 'metadata': {'arm': 'baseline'}, 'store': {'tool_calls': [
            call('Grep', pattern='x'), call('Edit', file_path='/work/project/a.py')]}}],
        task='replay-x'))
    result = CliRunner().invoke(cli.main, ['extract', '.', '--out', 'i.jsonl',
                                           '--sources', 's.json'])
    assert result.exit_code == 0, result.output
    assert json.loads((tmp_path / 's.json').read_text())[0]['log'] == 'a.eval'
    assert len((tmp_path / 'i.jsonl').read_text().splitlines()) == 1


def test_extract_skips_tasks_that_are_not_replay_ids(tmp_path):
    (tmp_path / 'a.eval').write_bytes(eval_log([
        {'epoch': 1, 'metadata': {'arm': 'baseline'}, 'store': {'tool_calls': []}}],
        task='replay-../../etc'))
    out = tmp_path / 'i.jsonl'
    CliRunner().invoke(cli.main, ['extract', str(tmp_path), '--out', str(out),
                                  '--sources', str(tmp_path / 's.json')])
    assert json.loads((tmp_path / 's.json').read_text())[0]['not_replay'] == 1


def artifact_zip():
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, 'w') as z:
        z.writestr('claude-code/a.eval', b'x')
    return buf.getvalue()


def fake_gh(artifacts, runs, zips):
    def run(args, **kw):
        path = args[-1] if args[1] == 'api' and '--jq' not in args else args[3]
        if '--jq' in args:
            out = ''.join('\t'.join(map(str, a)) + '\n' for a in artifacts)
        elif '/runs/' in path:
            out = json.dumps(runs[path.rsplit('/', 1)[1]])
        else:
            out = zips[path.split('/')[-2]]()
        return subprocess.CompletedProcess(args, 0, out, '')
    return run


def test_fetch_takes_only_the_eval_workflow_on_the_base_repo(tmp_path, monkeypatch):
    artifacts = [(1, 'eval-logs-quick-replay-a', 10, 5, 5),
                 (2, 'eval-logs-quick-replay-b', 11, 6, 5),     # a fork's run
                 (3, 'eval-logs-quick-replay-c', 12, 5, 5),     # another workflow
                 (4, 'eval-logs-quick-spec', 10, 5, 5)]         # not a replay task
    runs = {'10': {'path': '.github/workflows/evals.yml'},
            '11': {'path': '.github/workflows/evals.yml'},
            '12': {'path': '.github/workflows/ci.yml'}}
    zips = {str(i): artifact_zip for i in range(1, 5)}
    monkeypatch.setattr(cli.subprocess, 'run', fake_gh(artifacts, runs, zips))
    result = CliRunner().invoke(cli.main, ['fetch', str(tmp_path)])
    assert result.exit_code == 0, result.output
    assert sorted(p.name for p in tmp_path.iterdir()) == ['1-eval-logs-quick-replay-a']


def test_a_failed_unpack_leaves_nothing_a_later_fetch_would_skip(tmp_path, monkeypatch):
    artifacts = [(1, 'eval-logs-quick-replay-a', 10, 5, 5)]
    runs = {'10': {'path': '.github/workflows/evals.yml'}}
    monkeypatch.setattr(cli.subprocess, 'run',
                        fake_gh(artifacts, runs, {'1': lambda: b'not a zip'}))
    result = CliRunner().invoke(cli.main, ['fetch', str(tmp_path)])
    assert result.exit_code != 0
    assert list(tmp_path.iterdir()) == []
    monkeypatch.setattr(cli.subprocess, 'run', fake_gh(artifacts, runs, {'1': artifact_zip}))
    assert CliRunner().invoke(cli.main, ['fetch', str(tmp_path)]).exit_code == 0
    assert (tmp_path / '1-eval-logs-quick-replay-a' / 'claude-code' / 'a.eval').exists()


def test_score_refuses_a_task_id_that_is_not_a_replay_id(tmp_path):
    intents = tmp_path / 'i.jsonl'
    intents.write_text(json.dumps({'task': '../x', 'labels': []}) + '\n')
    result = CliRunner().invoke(cli.main, ['score', '--intents', str(intents),
                                           '--results', str(tmp_path / 'r'),
                                           '--bin', str(tmp_path), '--clones', str(tmp_path)])
    assert result.exit_code == 1 and 'not a replay task id' in result.output


@pytest.mark.parametrize('rows', [[]])
def test_score_task_with_nothing_to_score_never_calls_bench(tmp_path, rows):
    from replay_searches import score

    def bench(queries):
        raise AssertionError('called')
    assert score.score_task(rows, tmp_path, bench) == ([], {})


def test_a_stalled_codecite_bench_is_a_clean_error(tmp_path, monkeypatch):
    def slow(*args, **kw):
        raise subprocess.TimeoutExpired(args, kw.get('timeout'))
    monkeypatch.setattr(cli.subprocess, 'run', slow)
    with pytest.raises(cli.click.ClickException, match='ran past'):
        cli.codecite_bench([('00000', 'grep', 'x', ['a.py'])], task='replay-x',
                           bin_dir=tmp_path, qfile=tmp_path / 'q.toml', corpus='c',
                           clone=tmp_path, base='abc', env={})
