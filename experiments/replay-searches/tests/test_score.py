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
        '.github/workflows/ci.yml': 'run: validate_token\n',
        'web/app.ts': 'x', 'web/app.tsx': 'x', 'web/app.js': 'x',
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


def test_non_recursive_grep_searches_only_its_files(tree):
    assert score.agent_files(grep('validate', paths=['py/src', 'py/tests/test_a.py'],
                                  recursive=False), tree) == ['py/tests/test_a.py']
    assert score.agent_files(grep('validate', paths=['py/src'], recursive=False), tree) == []


def test_rg_keeps_its_matches_when_another_path_errors(tree, tmp_path):
    # Exit 2 for an unreadable path: the matches it printed still count.
    bad = tree / 'py' / 'locked'
    bad.mkdir()
    (bad / 'x.py').write_text('validate_token')
    bad.chmod(0)
    try:
        assert 'py/src/a.py' in score.agent_files(grep('validate_token', paths=['py']), tree)
    finally:
        bad.chmod(0o755)


def test_a_bad_regex_is_an_error_not_a_miss(tree):
    with pytest.raises(score.BadPatternError):
        score.agent_files(grep('('), tree)


def test_globs_stay_inside_the_tree(tree):
    assert not score.confined(dict(kind='glob', pattern='../**/*', paths=['']))
    assert not score.confined(dict(kind='glob', pattern='/etc/*', paths=['']))
    assert not score.confined(grep('x', paths=['../up']))
    assert score.confined(dict(kind='glob', pattern='**/*.py', paths=['py']))
    assert score.confined(dict(kind='read', pattern='py/src/a.py', paths=[]))


def test_label_ok_matches_what_codecite_bench_parses():
    assert score.label_ok('src/a.py') and score.label_ok('Makefile') and score.label_ok('a.go')
    assert not score.label_ok('justfile')
    assert not score.label_ok('docs/a#b.md')


class Bench:
    """A stub codecite-bench: ranks every query 1 for codecite, misses for grep."""

    def __init__(self):
        self.queries = None

    def __call__(self, queries):
        self.queries = queries
        return {'codecite': {q[0]: 1 for q in queries}, 'grep': {q[0]: None for q in queries}}


def test_score_task_filters_ids_and_maps_outcomes(tree):
    rows = [
        dict(grep('validate_token', paths=['py']), labels=['py/src/a.py']),
        dict(grep('x', paths=['py/src/a.py']), labels=['py/src/a.py']),      # in-file
        dict(grep('x'), labels=['new.py']),                                   # new file
        dict(grep('x', paths=['nope']), labels=['py/src/a.py']),              # no path
        dict(grep('()'), labels=['py/src/a.py']),                             # no words
        dict(grep('validate(', paths=['py']), labels=['py/src/a.py']),        # bad regex
        dict(dict(kind='glob', pattern='../*', paths=[''], ignore_case=False),
             labels=['py/src/a.py']),                                         # outside
        dict(grep('validate_token', paths=['py']), labels=['justfile']),      # bad label
        dict(dict(kind='read', pattern='py/src/b.py', paths=[]), labels=['py/src/a.py']),
    ]
    (tree / 'justfile').write_text('x')
    bench = Bench()
    kept, dropped = score.score_task(rows, tree, bench)
    assert [r['id'] for r in kept] == ['00000', '00001']
    assert kept[0]['agent_rank'] == 1 and kept[0]['agent_files'] == 2
    assert kept[0]['codecite_rank'] == 1 and kept[0]['grep_rank'] is None
    assert kept[1]['agent_rank'] is None and kept[1]['text'] == 'py src b py'
    assert [q[0] for q in bench.queries] == ['00000', '00001']
    assert dropped == {'searched inside named files': 1, 'edited files all new': 1,
                       'a searched path is not in the tree': 1, 'no words to search': 1,
                       'not a valid rg regex': 1, 'reaches outside the tree': 1,
                       'no label codecite-bench can parse': 1}


def test_hidden_files_are_searched_when_the_tool_would(tree):
    assert '.github/workflows/ci.yml' not in score.agent_files(grep('validate_token'), tree)
    assert '.github/workflows/ci.yml' in score.agent_files(
        grep('validate_token', hidden=True), tree)


def test_excludes_and_type_nots_reach_rg(tree):
    assert score.agent_files(grep('validate_token', globs=['!py/tests/**'], paths=['py']),
                             tree) == ['py/src/a.py']
    assert score.agent_files(grep('validate_token', types_not=['py']), tree) == ['README.md']


def test_glob_expands_braces():
    assert score.braces('**/*.{ts,tsx}') == ['**/*.ts', '**/*.tsx']
    assert score.braces('{a,b}/{c,d}') == ['a/c', 'a/d', 'b/c', 'b/d']
    assert score.braces('{a,{b,c}}x') == ['ax', 'bx', 'cx']
    assert score.braces('plain') == ['plain']
    assert score.braces('{only}') == ['{only}']


def test_glob_replay_unions_brace_alternatives(tree):
    assert score.agent_files(dict(kind='glob', pattern='web/*.{ts,tsx}', paths=[''],
                                  ignore_case=False), tree) == ['web/app.ts', 'web/app.tsx']


def test_a_stalled_replay_is_its_own_drop(tree, monkeypatch):
    def slow(*args, **kw):
        raise score.subprocess.TimeoutExpired(args, kw.get('timeout'))
    monkeypatch.setattr(score.subprocess, 'run', slow)
    kept, dropped = score.score_task(
        [dict(grep('validate_token', paths=['py']), labels=['py/src/a.py'])], tree, Bench())
    assert kept == [] and dropped == {'the replay timed out': 1}
