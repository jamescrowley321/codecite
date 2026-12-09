"""Replaying intents with the agent's own tools, and scoring the rankings."""

import tomllib

import pytest

from replay_searches import score


@pytest.fixture
def tree(tmp_path):
    for path, text in {
        'py/src/a.py': 'def validate_token():\n    pass\n',
        'py/src/b.py': 'VALIDATE_TOKEN = 1\n',
        'py/tests/test_a.py': 'from a import validate_token\n',
        'go/h.go': 'func Handler() {}\n',
        'README.md': 'validate_token docs\n',
    }.items():
        (tmp_path / path).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / path).write_text(text)
    return tmp_path


def grep(pattern, paths=('',), **kw):
    return {**dict(kind='grep', pattern=pattern, paths=list(paths), ignore_case=False,
                   word=False, fixed=False, flavour='rust', globs=[], types=[]), **kw}


def test_rg_lists_matching_files_in_path_order(tree):
    assert score.agent_files(grep('validate_token'), tree) == [
        'README.md', 'py/src/a.py', 'py/tests/test_a.py']
    assert score.agent_files(grep('validate_token', ignore_case=True, globs=['*.py'],
                                  paths=['py/src']), tree) == ['py/src/a.py', 'py/src/b.py']


def test_shell_globs_in_paths_are_expanded(tree):
    assert score.agent_files(grep('validate', paths=['py/*/*.py']), tree) == [
        'py/src/a.py', 'py/tests/test_a.py']


def test_rg_reads_grep_dialects(tree):
    bre = grep('validate_token\\|Handler', flavour='bre')
    assert score.agent_files(bre, tree) == ['README.md', 'go/h.go', 'py/src/a.py',
                                             'py/tests/test_a.py']
    assert score.agent_files(grep('Handler()', fixed=True), tree) == ['go/h.go']


def test_a_bad_regex_finds_nothing(tree):
    assert score.agent_files(grep('('), tree) == []


def test_glob_and_find(tree):
    assert score.agent_files(dict(kind='glob', pattern='**/*.py', paths=['py'],
                                  ignore_case=False), tree) == [
        'py/src/a.py', 'py/src/b.py', 'py/tests/test_a.py']
    assert score.agent_files(dict(kind='glob', pattern='*.md', paths=[''],
                                  ignore_case=False), tree) == ['README.md']
    assert score.agent_files(dict(kind='bash-find', pattern='TEST_*.PY', paths=[''],
                                  ignore_case=True), tree) == ['py/tests/test_a.py']


def test_read_returns_the_file_it_names(tree):
    assert score.agent_files(dict(kind='read', pattern='py/src/a.py', paths=[]), tree) == [
        'py/src/a.py']


def test_paths_exist(tree):
    assert score.paths_exist(grep('x', paths=['', 'py/src', 'py/*/a.py']), tree)
    assert not score.paths_exist(grep('x', paths=['py', 'tests/a.py']), tree)


def test_in_file_searches_are_told_apart(tree):
    assert score.in_file(grep('x', paths=['py/src/a.py']), tree)
    assert not score.in_file(grep('x', paths=['py/src']), tree)
    assert score.in_file(grep('x', paths=['py/src/*.py']), tree)
    assert not score.in_file(dict(kind='read', pattern='py/src/a.py', paths=[]), tree)


def test_rank_is_the_first_labelled_file():
    assert score.rank(['a', 'b', 'c'], ['c', 'b']) == 2
    assert score.rank(['a'], ['z']) is None


def test_summary():
    s = score.summary([1, 2, None, 11])
    assert s == dict(n=4, recall_at_1=0.25, recall_at_10=0.5, found=0.75,
                     mrr=pytest.approx((1 + 0.5 + 1 / 11) / 4))


def test_query_text():
    assert score.query_text(grep('fn\\s+validate_token\\(')) == 'fn validate_token'
    assert score.query_text(dict(kind='glob', pattern='**/*disco*.py')) == 'disco py'
    assert score.query_text(dict(kind='read', pattern='py/src/token_check.py')) == (
        'py src token_check py')
    assert score.query_text(grep('\\(\\)')) == ''
    assert score.query_text(grep('(?i)[Rr]etry|[ab]x')) == 'Retry ab x'


def test_queries_toml_parses_back():
    text = score.queries_toml('replay-x', [
        ('00001', 'grep', 'say "hi" \\ there', ['a.py']),
        ('00002', 'bash-find', 'disco', ['b/c.py', 'd.py']),
    ])
    parsed = tomllib.loads(text)
    assert parsed['corpus'] == 'replay-x'
    assert parsed['query'][0] == {'id': '00001', 'class': 'history-grep',
                                  'text': 'say "hi" \\ there', 'answers': ['a.py']}
    assert parsed['query'][1]['class'] == 'history-bash-find'
