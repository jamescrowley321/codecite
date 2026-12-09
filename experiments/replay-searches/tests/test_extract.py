"""Intents and their labels from a run's tool calls."""

import io
import json
import zipfile

from replay_searches import extract


def call(name, **inp):
    return {'name': name, 'input': json.dumps(inp)}


def test_tool_input_survives_truncation():
    cut = '{"pattern": "def build", "path": "/work/project/py", "-i": true, "glob": "*.p'
    got = extract.tool_input(cut)
    assert got == {'pattern': 'def build', 'path': '/work/project/py', '-i': True,
                   '_truncated': True}


def test_each_search_is_labelled_with_the_files_edited_after_it():
    calls = [
        call('Grep', pattern='validate_token', path='/work/project/py/src'),
        call('Read', file_path='/work/project/py/src/a.py'),
        call('Edit', file_path='/work/project/py/src/a.py', old_string='x', new_string='y'),
        call('Glob', pattern='**/*_test.py'),
        call('Write', file_path='/work/project/py/src/b.py', content='z'),
        call('Grep', pattern='after the last edit'),
    ]
    intents, counts = extract.intents(calls)
    assert [(i['kind'], i['labels']) for i in intents] == [
        ('grep', ['py/src/a.py', 'py/src/b.py']),
        ('read', ['py/src/a.py', 'py/src/b.py']),
        ('glob', ['py/src/b.py']),
    ]
    assert counts['unlabelled'] == 1
    assert intents[0]['paths'] == ['py/src'] and intents[0]['pattern'] == 'validate_token'
    assert intents[1]['pattern'] == 'py/src/a.py'
    assert intents[2]['paths'] == ['']


def test_bash_searches_and_cd_are_followed():
    calls = [
        call('Bash', command='cd /work/project/go && grep -rn Handler internal'),
        call('Bash', command='rg -l Handler'),
        call('Edit', file_path='/work/project/go/internal/h.go'),
    ]
    intents, _ = extract.intents(calls)
    assert [(i['kind'], i['paths']) for i in intents] == [
        ('bash-grep', ['go/internal']), ('bash-grep', ['go'])]


def test_truncated_patterns_and_outside_paths_are_skipped():
    calls = [
        {'name': 'Grep', 'input': '{"pattern": "a very long pat'},
        call('Read', file_path='/tmp/notes.txt'),
        call('Edit', file_path='/work/project/x.py'),
    ]
    intents, _ = extract.intents(calls)
    assert intents == []


def eval_log(samples, task='replay-x', model='claude-code/claude-haiku-5-5'):
    buf = io.BytesIO()
    with zipfile.ZipFile(buf, 'w') as z:
        z.writestr('header.json', json.dumps(
            {'eval': {'task_args': {'task_id': task, 'arms': 'baseline'}, 'model': model}}))
        for n, s in enumerate(samples):
            z.writestr(f'samples/baseline_epoch_{n + 1}.json', json.dumps(s))
    return buf.getvalue()


def test_runs_reads_task_model_arm_and_calls(tmp_path):
    log = tmp_path / 'a.eval'
    log.write_bytes(eval_log([
        {'epoch': 1, 'metadata': {'arm': 'baseline'}, 'store': {'tool_calls': [
            call('Grep', pattern='x')]}},
        {'epoch': 2, 'metadata': {'arm': 'baseline'}, 'store': {}},
    ]))
    runs = list(extract.runs(log))
    assert [r['calls'] is None for r in runs] == [False, True]
    runs = runs[:1]
    assert runs[0]['task'] == 'replay-x' and runs[0]['model'] == 'claude-haiku-5-5'
    assert runs[0]['arm'] == 'baseline' and runs[0]['epoch'] == 1
    assert len(runs[0]['calls']) == 1


def test_truncated_grep_and_glob_inputs_are_dropped_and_counted():
    calls = [
        # The pattern survived, but a path, glob or type after it may not have.
        {'name': 'Grep', 'input': '{"pattern": "validate", "output_mode": "content", "pa'},
        {'name': 'Glob', 'input': '{"pattern": "**/*.py", "path": "/work/project/py/sr'},
        # A Read needs its file_path alone, which survived whole.
        {'name': 'Read', 'input': '{"file_path": "/work/project/x.py", "offset": 1, "lim'},
        call('Edit', file_path='/work/project/x.py'),
    ]
    intents, counts = extract.intents(calls)
    assert [i['kind'] for i in intents] == ['read']
    assert counts['truncated'] == 2


def test_a_bash_call_cut_after_its_command_keeps_every_search():
    whole = ('{"command": "grep -rn foo py && grep -rn bar go", '
             '"description": "Search for foo and b')
    calls = [{'name': 'Bash', 'input': whole}, call('Edit', file_path='/work/project/py/a.py')]
    intents, counts = extract.intents(calls)
    assert [i['pattern'] for i in intents] == ['foo', 'bar']
    assert counts['truncated_bash'] == 0


def test_a_bash_call_cut_inside_its_command_keeps_nothing_and_loses_the_cwd():
    cut = '{"command": "grep -rn foo py && cd go && grep -rn ba'
    calls = [
        {'name': 'Bash', 'input': cut},
        call('Bash', command='grep -rn baz .'),           # cwd unknown: dropped
        call('Bash', command='grep -rn qux /work/project/py'),
        call('Edit', file_path='/work/project/py/a.py'),
    ]
    intents, counts = extract.intents(calls)
    assert [i['pattern'] for i in intents] == ['qux']
    assert counts['truncated_bash'] == 1
    assert counts['searched outside the project'] == 1


def test_a_cut_command_without_a_cd_keeps_the_cwd():
    calls = [
        call('Bash', command='cd /work/project/py'),
        {'name': 'Bash', 'input': '{"command": "grep -rn foo src | hea'},
        call('Bash', command='grep -rn bar src'),
        call('Edit', file_path='/work/project/py/src/a.py'),
    ]
    intents, counts = extract.intents(calls)
    assert [(i['pattern'], i['paths']) for i in intents] == [('bar', ['py/src'])]
    assert counts['truncated_bash'] == 1


def test_grep_tool_searches_hidden_files():
    calls = [call('Grep', pattern='x'), call('Edit', file_path='/work/project/a.py')]
    assert extract.intents(calls)[0][0]['hidden'] is True
