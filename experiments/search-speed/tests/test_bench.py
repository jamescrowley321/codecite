"""The argument builders, outcome classification, eviction, preparation, and the fixed plan."""

import itertools
import json
import os
import subprocess
from collections import Counter
from pathlib import Path

import pytest
from side_by_side import tools

from search_speed import bench, mcp, results

PROGRAMS = {'rg': '/opt/rg', 'git': '/usr/bin/git', 'codecite': '/opt/codecite',
            'zoekt': '/opt/zoekt', 'zoekt-index': '/opt/zoekt-index',
            'zoekt-webserver': '/opt/zw'}
CTX = tools.Context(tree=Path('/w/fx'), corpus='fx', run=Path('/r'), programs=PROGRAMS)
NO_SYMBOL = 'Error: the corpus defines no symbol `x`'


def q(cls, text='parse_config', qid='q'):
    return {'id': qid, 'text': text, 'class': cls}


def nl(text='where is the config parsed', keywords=('config', 'pars')):
    return {'id': 'n', 'text': text, 'class': 'natural-language', 'keywords': list(keywords)}


class Clock:
    def __init__(self):
        self.now = 0.0

    def __call__(self):
        return self.now


# Argument builders: side-by-side's adapters for the five tools.
def test_argv_every_tool():
    question = q('exact-symbol')
    assert bench.argv('rg-l', question, CTX) == ['/opt/rg', '-l', '-w', '-F', '-e',
                                                 'parse_config']
    assert bench.argv('git-grep-l', question, CTX) == ['/usr/bin/git', 'grep', '-l', '-w',
                                                       '-F', '-e', 'parse_config']
    assert bench.argv('zoekt', question, CTX) == ['/opt/zoekt', '-index_dir', '/r/zoekt/fx',
                                                  '-l', 'case:yes ("\\\\bparse_config\\\\b")']
    assert bench.argv('codecite-search', question, CTX) == [
        '/opt/codecite', 'search', '--limit', '10', '--', 'fx', 'parse_config']
    assert bench.argv('codecite-def', question, CTX) == ['/opt/codecite', 'def', '--', 'fx',
                                                         'parse_config']


@pytest.mark.parametrize('tool', ['rg-n', 'git-grep', 'codecite-grep', 'codegraph-query',
                                  'codegraph-explore', 'semble', 'codanna', 'probe'])
def test_the_removed_tools_are_gone(tool):
    assert tool not in bench.TOOLS
    with pytest.raises(KeyError):
        bench.argv(tool, q('exact-symbol'), CTX)


def test_natural_language_gives_grep_tools_the_keywords():
    question = nl()
    assert bench.argv('rg-l', question, CTX) == ['/opt/rg', '-l', '-i', '-F', '-e', 'config',
                                                 '-e', 'pars']
    assert bench.argv('git-grep-l', question, CTX)[3:] == ['-i', '-F', '-e', 'config', '-e',
                                                           'pars']
    assert bench.argv('zoekt', question, CTX)[-1] == 'case:no ("config" or "pars")'
    assert bench.argv('codecite-search', question, CTX)[-1] == 'where is the config parsed'
    assert bench.argv('codecite-def', question, CTX) is None
    assert bench.server_request('codecite-def', question, CTX) is None


@pytest.mark.parametrize('cls', ['exact-symbol', 'ambiguous-symbol', 'miss'])
def test_def_runs_on_symbol_classes_and_misses(cls):
    assert bench.argv('codecite-def', q(cls), CTX) is not None
    assert bench.server_request('codecite-def', q(cls), CTX) is not None


@pytest.mark.parametrize('cls', ['rare-term', 'broad-term'])
def test_def_skips_terms(cls):
    assert bench.argv('codecite-def', q(cls), CTX) is None
    assert bench.server_request('codecite-def', q(cls), CTX) is None
    assert bench.argv('rg-l', q(cls), CTX) is not None


def test_server_requests_name_the_server_and_its_tool():
    question = q('exact-symbol')
    assert bench.server_request('codecite-search', question, CTX) == (
        'codecite', 'search', {'query': 'parse_config', 'corpus': 'fx', 'limit': 10})
    assert bench.server_request('codecite-def', question, CTX) == (
        'codecite', 'definition', {'symbol': 'parse_config', 'corpus': 'fx'})
    assert bench.server_request('zoekt', question, CTX) == (
        'zoekt', 'search', {'Q': 'case:yes ("\\\\bparse_config\\\\b")', 'Opts': {}})


@pytest.mark.parametrize('tool', ['rg-l', 'git-grep-l'])
def test_no_server_state_without_a_server(tool):
    assert bench.server_request(tool, q('exact-symbol'), CTX) is None


# Outcomes.
@pytest.mark.parametrize('tool', ['rg-l', 'git-grep-l'])
def test_grep_tools_exit_1_on_no_match(tool):
    assert bench.call_error(tool, 'miss', 1, '') is None
    assert bench.call_error(tool, 'miss', 2, 'bad regex') is not None


def test_def_miss_is_a_clean_miss_only_on_a_miss_question():
    assert bench.call_error('codecite-def', 'miss', 1, NO_SYMBOL) is None
    error = bench.call_error('codecite-def', 'exact-symbol', 1, NO_SYMBOL)
    assert 'no definition for a exact-symbol question' in error


@pytest.mark.parametrize('stderr', [
    'error: unknown corpus `fx`',
    'error: the index of `fx` is stale; run codecite index fx',
    'error: sqlite: database disk image is malformed',
    '',
])
def test_def_exit_1_for_any_other_error_is_a_failure(stderr):
    assert bench.call_error('codecite-def', 'miss', 1, stderr) is not None


@pytest.mark.parametrize('tool', ['codecite-search', 'zoekt'])
def test_other_tools_must_exit_0(tool):
    assert bench.call_error(tool, 'miss', 0, '') is None
    assert bench.call_error(tool, 'miss', 1, 'x') is not None


def tool_error(kind):
    return {'result': {'isError': True, 'content': [{'type': 'text', 'text': kind}],
                       'structuredContent': {'error': {'kind': kind, 'message': 'm'}}}}


def test_server_outcomes():
    assert bench.server_error('codecite-search', 'miss', {'result': {'content': []}}) is None
    assert bench.server_error('codecite-def', 'miss', tool_error('no_such_symbol')) is None
    assert bench.server_error('zoekt', 'miss', {'Result': {'Files': None}}) is None
    assert 'bad query' in bench.server_error('zoekt', 'miss', {'Error': 'bad query',
                                                                'status': 400})
    assert bench.server_error('codecite-def', 'exact-symbol', tool_error('no_such_symbol'))
    assert bench.server_error('codecite-def', 'miss', tool_error('unknown_corpus'))
    assert bench.server_error('codecite-search', 'miss', {'error': {'code': -32602}})
    assert 'not a JSON object' in bench.server_error('zoekt', 'miss', None)
    assert 'not a JSON object' in bench.server_error('codecite-search', 'miss', [])


# Questions.
def test_validate_rules():
    v = bench.validate_question
    assert v('exact-symbol', {'lines': 3, 'files': 2, 'defs': 1, 'def_files': 1}) is None
    assert v('exact-symbol', {'lines': 3, 'files': 2, 'defs': 0, 'def_files': 0})
    assert v('ambiguous-symbol', {'lines': 9, 'files': 4, 'defs': 2, 'def_files': 2}) is None
    # two definitions in one file are not ambiguous across files
    assert v('ambiguous-symbol', {'lines': 9, 'files': 4, 'defs': 2, 'def_files': 1})
    assert v('rare-term', {'lines': 1, 'files': 1}) is None
    assert v('rare-term', {'lines': 20, 'files': 3}) is None
    assert v('rare-term', {'lines': 0, 'files': 0})
    assert v('rare-term', {'lines': 21, 'files': 3})
    assert v('broad-term', {'lines': 200, 'files': 30}) is None
    assert v('broad-term', {'lines': 199, 'files': 30})
    assert v('miss', {'lines': 0, 'files': 0}) is None
    assert v('miss', {'lines': 1, 'files': 1})
    assert v('behaviour', {'lines': 3, 'files': 1})


def test_frozen_rare_terms_keep_their_source_stratum():
    v = bench.validate_question
    assert v('rare-term', {'lines': 103, 'files': 40}, frozen=True) is None
    assert v('rare-term', {'lines': 200, 'files': 40}, frozen=True) is None
    assert v('rare-term', {'lines': 201, 'files': 40}, frozen=True)
    assert v('rare-term', {'lines': 0, 'files': 0}, frozen=True)
    assert v('rare-term', {'lines': 37, 'files': 34})
    # Large-repository symbols come from queries.json, already source-verified: no defs count.
    assert v('exact-symbol', {'lines': 3, 'files': 1}) is None


def test_question_file_shape():
    data = bench.load_questions()
    assert set(data['repos']) == set(bench.REPOS)
    for name, repo in data['repos'].items():
        assert repo['source'] in ('local', 'history')
        assert len(repo['commit']) == 40
        ids = [question['id'] for question in repo['questions']]
        assert len(ids) == len(set(ids)), name
        for question in repo['questions']:
            assert question['class'] in bench.CLASSES
            assert len(question['text'].split()) == 1, question['id']


def test_natural_questions_come_from_their_set():
    class Found:
        def __init__(self, qid):
            self.id, self.text, self.keywords, self.answers = qid, f'text {qid}', ('k',), ('a',)

    def load(sets, repos_):
        assert sets == ['describe'] and repos_ == ['fx']
        return [Found('d1'), Found('d2')]

    entry = {'natural-language': {'set': 'describe', 'ids': ['d2']}}
    assert bench.natural_questions(entry, 'fx', load) == [dict(
        id='d2', text='text d2', keywords=['k'], answers=['a'], rule='answer',
        **{'class': 'natural-language'})]
    with pytest.raises(bench.BenchError, match='no describe question d9'):
        bench.natural_questions({'natural-language': {'set': 'describe', 'ids': ['d9']}}, 'fx',
                                load)
    assert bench.natural_questions({}, 'fx', load) == []


def test_natural_questions_without_keywords_say_so():
    def load(sets, repos_):
        raise KeyError('d1 is not in keywords.json; run `side-by-side keywords`')

    with pytest.raises(bench.BenchError, match='d1 is not in keywords.json'):
        bench.natural_questions({'natural-language': {'set': 'describe', 'ids': ['d1']}}, 'fx',
                                load)


def test_committed_natural_questions_resolve_against_their_sets():
    data = bench.load_questions()
    found = {r: bench.natural_questions(e, r) for r, e in data['repos'].items()}
    assert sum(map(len, found.values())) == 5 * 5 + 6
    for questions in found.values():
        for question in questions:
            assert question['keywords'] and question['answers'], question['id']


def test_repo_questions_need_a_label():
    data = {'repos': {'fx': {'questions': [q('miss', 'zz')]}}}
    with pytest.raises(bench.BenchError, match='run `search-speed label`'):
        bench.repo_questions(data, 'fx', {}, load=None)
    got = bench.repo_questions(data, 'fx', {'q': {'rule': 'none', 'answers': []}}, load=None)
    assert got[0]['rule'] == 'none'


# Paths.
def test_codecite_env_refuses_a_relative_run_dir():
    with pytest.raises(bench.BenchError):
        bench.codecite_env(Path('relative/run'))
    assert bench.codecite_env(Path('/r'))['XDG_DATA_HOME'] == '/r/data'


def test_default_run_dir_is_per_user(monkeypatch, tmp_path):
    monkeypatch.setenv('XDG_CACHE_HOME', str(tmp_path))
    assert bench.default_run_dir() == tmp_path / 'search-speed'
    monkeypatch.setenv('XDG_CACHE_HOME', 'relative')
    assert bench.default_run_dir() == Path.home() / '.cache' / 'search-speed'
    monkeypatch.delenv('XDG_CACHE_HOME')
    assert bench.default_run_dir() == Path.home() / '.cache' / 'search-speed'


def test_own_run_dir_creates_it_private(tmp_path):
    run = bench.own_run_dir(tmp_path / 'run')
    assert run.is_dir()
    assert run.stat().st_mode & 0o777 == 0o700


def test_own_run_dir_refuses_another_users(monkeypatch, tmp_path):
    monkeypatch.setattr(os, 'getuid', lambda: os.stat(tmp_path).st_uid + 1)
    with pytest.raises(bench.BenchError, match='not to you'):
        bench.own_run_dir(tmp_path)


def test_every_program_of_the_fixed_plan_must_be_installed(monkeypatch, tmp_path):
    binary = tmp_path / 'codecite'
    binary.write_text('#!/bin/sh\n')
    binary.chmod(0o755)
    found = {'rg': '/x/rg', 'git': '/x/git', 'zoekt': '/x/zoekt', 'zoekt-index': '/x/zi',
             'semble': '/x/semble'}
    monkeypatch.setattr(bench.tools, 'resolve_programs',
                        lambda overrides, extra: dict(found, **overrides))
    monkeypatch.setattr(bench.tools, 'find_program', lambda name, extra: None)
    with pytest.raises(bench.BenchError, match='zoekt-webserver not installed'):
        bench.resolve_tools(binary)
    monkeypatch.setattr(bench.tools, 'find_program', lambda name, extra: '/x/zw')
    # Only the programs the five tools and two servers run: no other tool's.
    assert set(bench.resolve_tools(binary)) == set(bench.PROGRAMS)
    with pytest.raises(bench.BenchError, match='cargo build'):
        bench.resolve_tools(tmp_path / 'missing')


# Eviction.
def test_tree_files_and_db_files(tmp_path):
    tree = tmp_path / 'tree'
    (tree / '.git').mkdir(parents=True)
    (tree / 'src').mkdir()
    (tree / '.git' / 'x').write_text('x')
    (tree / 'src' / 'a.rs').write_text('a')
    os.symlink(tree / 'src' / 'a.rs', tree / 'link.rs')
    assert set(bench.tree_files(tree)) == {tree / '.git' / 'x', tree / 'src' / 'a.rs'}
    db = tmp_path / 'fx.db'
    db.write_text('db')
    assert bench.db_files(db) == [db]
    # A -wal made after the round began is evicted on the next call.
    (tmp_path / 'fx.db-wal').write_text('w')
    assert bench.db_files(db) == [db, tmp_path / 'fx.db-wal']


def test_evict_files_tolerates_a_vanished_file(tmp_path):
    path = tmp_path / 'a'
    path.write_text('a')
    assert bench.evict_files([path, tmp_path / 'gone']) == 1


def test_run_call_measures_bytes_and_exit(tmp_path):
    got = bench.run_call(['printf', 'a\\nbb\\n'], cwd=tmp_path, env=os.environ, evict=None)
    assert (got['bytes'], got['exit'], got['timed_out']) == (5, 0, False)
    assert got['ms'] > 0 and got['cpu_ms'] >= 0 and got['rss_kb'] > 0


def test_run_call_evicts_before_the_call(tmp_path):
    seen = []
    bench.run_call(['true'], cwd=tmp_path, env=os.environ, evict=lambda: seen.append(1))
    assert seen == [1]


# Preparation.
def git(*args, cwd):
    env = dict(os.environ, GIT_AUTHOR_NAME='t', GIT_AUTHOR_EMAIL='t@t', GIT_COMMITTER_NAME='t',
               GIT_COMMITTER_EMAIL='t@t')
    return subprocess.run(['git', *args], cwd=cwd, env=env, check=True, capture_output=True,
                          text=True).stdout.strip()


@pytest.fixture
def clone(tmp_path):
    clone = tmp_path / 'clones' / 'fx'
    clone.mkdir(parents=True)
    git('init', '-q', cwd=clone)
    (clone / 'lib.rs').write_text('pub fn parse_config() {}\n')
    git('add', 'lib.rs', cwd=clone)
    git('commit', '-q', '-m', 'one', cwd=clone)
    first = git('rev-parse', 'HEAD', cwd=clone)
    (clone / 'lib.rs').write_text('pub fn parse_config() {}\npub fn later() {}\n')
    git('commit', '-q', '-am', 'two', cwd=clone)
    return clone, first


def fx_data(first, source='local', questions=()):
    return {'repos': {'fx': {'source': source, 'commit': first, 'questions': list(questions)}}}


def test_tree_is_detached_at_the_pin(clone, tmp_path):
    clone, first = clone
    run = tmp_path / 'run'
    tree = bench.make_tree(clone, run, 'fx', first)
    assert tree == run / 'trees' / 'fx'
    assert git('rev-parse', 'HEAD', cwd=tree) == first
    assert (tree / 'lib.rs').read_text() == 'pub fn parse_config() {}\n'
    assert git('status', '--porcelain', cwd=tree) == ''
    assert git('rev-parse', 'HEAD', cwd=clone) != first
    assert bench.make_tree(clone, run, 'fx', first) == tree


def test_refuses_a_clone_without_the_commit(clone, tmp_path):
    clone, _first = clone
    with pytest.raises(bench.BenchError, match='lacks commit'):
        bench.make_tree(clone, tmp_path / 'run', 'fx', 'f' * 40)


def test_make_tree_refuses_a_half_made_tree(clone, tmp_path):
    clone, first = clone
    run = tmp_path / 'run'
    (run / 'trees' / 'fx').mkdir(parents=True)
    with pytest.raises(bench.BenchError, match='not a finished work tree'):
        bench.make_tree(clone, run, 'fx', first)


def test_make_tree_reports_a_missing_clone(tmp_path):
    with pytest.raises(bench.BenchError, match='missing; clone it first'):
        bench.make_tree(tmp_path / 'nope', tmp_path / 'run', 'fx', 'f' * 40)


def test_clone_for():
    roots = dict(local=Path('/l'), history=Path('/h'))
    assert bench.clone_for('linux', {'source': 'local'}, roots) == Path('/l/linux')
    assert bench.clone_for('codecite', {'source': 'history'}, roots) == Path('/h/codecite')


def test_prepare_no_index_writes_no_index_row(clone, tmp_path):
    clone, first = clone
    run, out = tmp_path / 'run', tmp_path / 'out'
    bench.prepare(run, fx_data(first), ['fx'], out=out, index=False,
                  roots=dict(local=tmp_path / 'clones'))
    assert (run / 'trees' / 'fx' / 'lib.rs').is_file()
    assert not (out / 'index.json').exists()


def test_prepare_indexes_the_five_tools_and_stops_on_a_failure(clone, tmp_path, monkeypatch):
    clone, first = clone
    seen, limits = [], []

    def index_repo(ctx, names, out, **given):
        seen.append(names)
        limits.append(given)
        return {} if len(seen) == 1 else {'zoekt': 'index failed: exit 2'}

    monkeypatch.setattr(bench.side_run, 'index_repo', index_repo)
    args = dict(out=tmp_path / 'out', programs=PROGRAMS, roots=dict(local=tmp_path / 'clones'))
    bench.prepare(tmp_path / 'run', fx_data(first), ['fx'], index_timeout=600,
                  index_memory=1 << 30, **args)
    assert seen[0] == list(bench.TOOLS)
    assert limits == [dict(timeout=600, memory=1 << 30)]
    with pytest.raises(bench.BenchError, match='fx: zoekt: index failed'):
        bench.prepare(tmp_path / 'run', fx_data(first), ['fx'], tool_names=['zoekt'], **args)
    # Only the tool asked for, and side-by-side's own limits when none is given.
    assert seen[1] == ['zoekt'] and limits[1] == {}


# `run` builds nothing: a tree or an index that is missing or unreadable stops it.
def ready(clone, tmp_path, monkeypatch, exits=None):
    """A prepared run directory for `fx`, with both indexes on disk and the probes faked:
    `exits` maps a program to the (exit code, stderr) its probe gives."""
    clone, first = clone
    run = tmp_path / 'run'
    data = fx_data(first)
    bench.prepare(run, data, ['fx'], index=False, roots=dict(local=tmp_path / 'clones'))
    bench.db_path(run, 'fx').parent.mkdir(parents=True)
    bench.db_path(run, 'fx').write_text('')
    (run / 'zoekt' / 'fx').mkdir(parents=True)
    probes = []
    real = subprocess.run

    def fake_run(cmd, **kwargs):
        if cmd[0] not in PROGRAMS.values() or cmd[0] == '/usr/bin/git':
            return real(cmd, **kwargs)
        probes.append(cmd)
        code, stderr = (exits or {}).get(cmd[0], (0, ''))
        return subprocess.CompletedProcess(cmd, code, '', stderr)

    monkeypatch.setattr(bench.subprocess, 'run', fake_run)
    return run, data, probes


def test_a_prepared_repository_is_ready_and_nothing_is_built(clone, tmp_path, monkeypatch):
    run, data, probes = ready(clone, tmp_path, monkeypatch)
    monkeypatch.setattr(bench.side_run, 'index_repo', lambda *a, **k: pytest.fail('indexed'))
    bench.check_ready(run, data, 'fx', PROGRAMS)
    # One cheap search per index, with the commands the timed calls run.
    assert [cmd[:2] for cmd in probes] == [['/opt/codecite', 'search'],
                                           ['/opt/zoekt', '-index_dir']]


def test_a_missing_work_tree_stops_the_run_with_the_prepare_command(tmp_path):
    with pytest.raises(bench.BenchError, match='fx: no work tree at .*; run `uv run '
                                               'search-speed prepare --repo fx`'):
        bench.check_ready(tmp_path, fx_data('f' * 40), 'fx', PROGRAMS)


def test_a_work_tree_at_another_commit_stops_the_run(clone, tmp_path, monkeypatch):
    run, data, _probes = ready(clone, tmp_path, monkeypatch)
    data['repos']['fx']['commit'] = 'f' * 40
    with pytest.raises(bench.BenchError, match='not ffff.*prepare --repo fx'):
        bench.check_ready(run, data, 'fx', PROGRAMS)


@pytest.mark.parametrize('tool, gone', [('codecite-search', 'data'), ('zoekt', 'zoekt')])
def test_a_missing_index_stops_the_run_with_the_prepare_command(clone, tmp_path, monkeypatch,
                                                                 tool, gone):
    run, data, probes = ready(clone, tmp_path, monkeypatch)
    for path in sorted((run / gone).rglob('*'), reverse=True):
        path.unlink() if path.is_file() else path.rmdir()
    with pytest.raises(bench.BenchError, match=f'fx: {tool} has no index; run `uv run '
                                               f'search-speed prepare --repo fx --tool {tool}`'):
        bench.check_ready(run, data, 'fx', PROGRAMS)


def test_an_unreadable_index_stops_the_run_with_the_prepare_command(clone, tmp_path,
                                                                     monkeypatch):
    stderr = 'warning: old\nError: corpus `fx` has schema version 99; this binary supports 12'
    run, data, _probes = ready(clone, tmp_path, monkeypatch,
                               exits={'/opt/codecite': (1, stderr)})
    with pytest.raises(bench.BenchError) as error:
        bench.check_ready(run, data, 'fx', PROGRAMS)
    assert 'codecite-search cannot read its index (Error: corpus `fx` has schema version 99' \
        in str(error.value)
    assert 'prepare --repo fx --tool codecite-search' in str(error.value)


def test_a_probe_that_hangs_stops_the_run(clone, tmp_path, monkeypatch):
    run, data, _probes = ready(clone, tmp_path, monkeypatch)
    real = bench.subprocess.run

    def hang(cmd, **kwargs):
        if cmd[0] == '/opt/zoekt':
            raise subprocess.TimeoutExpired(cmd, kwargs['timeout'])
        return real(cmd, **kwargs)

    monkeypatch.setattr(bench.subprocess, 'run', hang)
    with pytest.raises(bench.BenchError, match='zoekt did not answer a probe of its index '
                                               'in 7 s'):
        bench.check_ready(run, data, 'fx', PROGRAMS, timeout=7)


# Validate.
def test_validate_before_prepare_says_so(tmp_path):
    data = dict(repos=dict(fx=dict(source='local', questions=[q('miss', 'a')])))
    with pytest.raises(bench.BenchError, match='run prepare first'):
        bench.validate(tmp_path, data, ['fx'], tmp_path / 'cc', out=tmp_path)


def test_validate_without_codecite_index_says_so(clone, tmp_path):
    clone, first = clone
    data = fx_data(first, 'history', [q('exact-symbol')])
    run = tmp_path / 'run'
    bench.prepare(run, data, ['fx'], out=tmp_path / 'out', index=False,
                  roots=dict(history=tmp_path / 'clones'))
    with pytest.raises(bench.BenchError, match='no codecite index for fx'):
        bench.validate(run, data, ['fx'], tmp_path / 'cc', out=tmp_path / 'out', table={})


def test_validate_writes_every_check(clone, tmp_path):
    clone, first = clone
    data = fx_data(first, questions=[q('rare-term', 'parse_config', 't'),
                                     q('miss', 'parse_config', 'm')])
    run, out = tmp_path / 'run', tmp_path / 'out'
    bench.prepare(run, data, ['fx'], out=out, index=False, roots=dict(local=tmp_path / 'clones'))
    table = {'t': {'rule': 'mentions', 'files': 1, 'answers': ['lib.rs']},
             'm': {'rule': 'none', 'answers': []}}
    failures = bench.validate(run, data, ['fx'], tmp_path / 'cc', out=out, table=table,
                              load=None)
    assert failures[0] == 'fx m (miss, parse_config): 1 lines, not 0'
    checks = json.loads((out / 'questions-check.json').read_text())
    assert [(c['id'], c['lines'], c['error']) for c in checks] == [
        ('t', 1, None), ('m', 1, '1 lines, not 0')]


def test_check_labels_reports_a_stale_label_and_a_missing_answer(clone, tmp_path):
    clone, first = clone
    data = fx_data(first, questions=[q('rare-term', 'parse_config', 't'),
                                     q('miss', 'zz_nowhere', 'm')])
    data['repos']['fx']['natural-language'] = {'set': 'describe', 'ids': ['d1']}
    run = tmp_path / 'run'
    bench.prepare(run, data, ['fx'], out=tmp_path / 'out', index=False,
                  roots=dict(local=tmp_path / 'clones'))

    class Found:
        id, text, keywords, answers = 'd1', 'where', ('k',), ('lib.rs', 'gone.rs')

    table = {'t': {'rule': 'mentions', 'files': 2, 'answers': ['lib.rs', 'old.rs']},
             'm': {'rule': 'none', 'answers': []}}
    failures = bench.check_labels(run, data, ['fx'], table, load=lambda **kwargs: [Found()])
    assert failures == [
        "t: committed answers ['lib.rs', 'old.rs'] but the tree gives ['lib.rs']",
        "t: committed files 2 but the tree gives 1",
        'd1: answer gone.rs is not a file at the pin',
    ]


def test_broad_terms_are_resolved_from_the_tree_and_counted(clone, tmp_path):
    clone, _first = clone
    broad = dict(q('broad-term', 'parse_config'), rule='mentions', answers=None,
                 answer_files=1)
    assert bench.resolve_answers([broad], clone) == {'q': {'lib.rs'}}
    with pytest.raises(bench.BenchError, match='labels.json counts 5'):
        bench.resolve_answers([dict(broad, answer_files=5)], clone)


# The plans.
def test_the_two_plans_are_fixed():
    assert (bench.QUICK.name, bench.QUICK.limit) == ('quick', 300)
    assert (bench.FULL.name, bench.FULL.limit) == ('full', 1800)
    # The 5-minute plan: one small repository, Keycloak and Kubernetes, warm only.
    assert [(repo, state) for repo, state, _rounds in bench.QUICK.steps] == [
        ('codecite', 'warm'), ('keycloak', 'warm'), ('kubernetes', 'warm')]
    # The 30-minute plan adds Linux, cold and the server state.
    full = {(repo, state) for repo, state, _rounds in bench.FULL.steps}
    assert full == {(repo, state) for repo in ('codecite', 'keycloak', 'kubernetes', 'linux')
                    for state in bench.STATES}
    assert len(full) == len(bench.FULL.steps)
    assert all(rounds >= 1 for plan in (bench.QUICK, bench.FULL)
               for _repo, _state, rounds in plan.steps)


def test_a_limit_counts_down_and_names_the_step_it_passed_in():
    clock = Clock()
    limit = bench.Limit(300, clock)
    clock.now = 120
    assert limit.used() == 120 and limit.left('keycloak warm') == 180
    clock.now = 300
    with pytest.raises(bench.BenchError, match='passed its 300 s limit during keycloak warm'):
        limit.left('keycloak warm')


QUESTIONS = [q('exact-symbol', 'a', 'q1'), q('rare-term', 'b', 'q2'), q('miss', 'c', 'q3'),
             dict(nl(), id='q4')]


def test_the_starting_order_comes_from_the_seed():
    assert bench.tool_order(7) == bench.tool_order(7)
    assert sorted(bench.tool_order(7)) == sorted(bench.TOOLS)
    assert len({tuple(bench.tool_order(seed)) for seed in range(20)}) > 1


def test_a_round_calls_every_tool_once_per_question_back_to_back():
    order = bench.tool_order(1)
    calls = bench.round_calls(QUESTIONS, order, 1, 'warm')
    by_question = {}
    for question, tool in calls:
        by_question.setdefault(question['id'], []).append(tool)
    # Questions in turn, never interleaved; every tool that takes the question, once.
    assert [question['id'] for question, _tool in calls] == sorted(
        question['id'] for question, _tool in calls)
    assert sorted(by_question['q1']) == sorted(bench.TOOLS)
    assert sorted(by_question['q3']) == sorted(bench.TOOLS)
    without_def = sorted(t for t in bench.TOOLS if t != 'codecite-def')
    assert sorted(by_question['q2']) == without_def and sorted(by_question['q4']) == without_def


@pytest.mark.parametrize('count', [2, 3, 4, 5])
def test_the_sequences_balance_each_position_and_each_predecessor(count):
    order = bench.tool_order(1)[:count]
    design = bench.sequences(order)
    assert len(design) == (count if count % 2 == 0 else 2 * count)
    assert all(sorted(row) == sorted(order) for row in design)
    each = len(design) // count
    for at in range(count):
        assert Counter(row[at] for row in design) == dict.fromkeys(order, each)
    follows = Counter(pair for row in design for pair in itertools.pairwise(row))
    assert follows == {(a, b): each for a in order for b in order if a != b}


def balance(questions, order, rounds, state):
    """Per question over `rounds` timed rounds of `state`: how often each program ran in each
    position, how often each directly followed each other, and how often each codecite
    command went before the other."""
    places, follows, firsts = {}, {}, {}
    first_round = 1 if state == 'cold' else 0
    for rnd in range(1, rounds + 1):
        assert first_round <= rnd
        by_question = {}
        for question, tool in bench.round_calls(questions, order, rnd, state):
            by_question.setdefault(question['id'], []).append(tool)
        for qid, tools_ in by_question.items():
            programs = list(dict.fromkeys(bench.program_of(tool) for tool in tools_))
            # A program's commands run back to back, never split by another program.
            assert [bench.program_of(tool) for tool in tools_] == sorted(
                (bench.program_of(tool) for tool in tools_), key=programs.index)
            for at, program in enumerate(programs):
                places.setdefault(qid, Counter())[program, at] += 1
            follows.setdefault(qid, Counter()).update(itertools.pairwise(programs))
            ours = [tool for tool in tools_ if bench.program_of(tool) == 'codecite']
            if len(ours) == 2:
                firsts.setdefault(qid, Counter())[ours[0]] += 1
    return places, follows, firsts


def assert_balanced(questions, order, rounds, state):
    places, follows, firsts = balance(questions, order, rounds, state)
    assert places
    for qid, counts in places.items():
        programs = {program for program, _at in counts}
        each = rounds // len(programs)
        assert each * len(programs) == rounds
        assert counts == {(program, at): each for program in programs
                          for at in range(len(programs))}, qid
        assert follows[qid] == {(a, b): each for a in programs for b in programs if a != b}, qid
    for qid, counts in firsts.items():
        assert counts == {'codecite-search': rounds // 2, 'codecite-def': rounds // 2}, qid
    return firsts


@pytest.mark.parametrize('plan', [bench.QUICK, bench.FULL])
def test_every_step_of_both_plans_is_balanced_on_every_question(plan):
    data = bench.load_questions()
    for seed in (1, 2):
        order = bench.tool_order(seed)
        for repo, state, rounds in plan.steps:
            assert rounds % bench.ROUNDS == 0
            questions = bench.repo_questions(data, repo)
            firsts = assert_balanced(questions, order, rounds, state)
            # Each repository has questions both codecite commands take.
            assert firsts


def test_fewer_rounds_than_the_design_needs_are_not_balanced():
    # What the plans' round counts are for: 5 rounds leave a question's programs uneven.
    with pytest.raises(AssertionError):
        assert_balanced(QUESTIONS, bench.tool_order(1), 5, 'warm')
    assert_balanced(QUESTIONS, bench.tool_order(1), bench.ROUNDS, 'warm')
    assert_balanced(QUESTIONS, bench.tool_order(1), bench.ROUNDS, 'server')


def test_the_order_moves_on_with_every_round_and_every_question():
    order = bench.tool_order(1)
    symbols = [q('exact-symbol', 'a', f'q{i}') for i in range(2)]

    def programs(rnd, at):
        calls = bench.round_calls(symbols, order, rnd, 'warm')
        return list(dict.fromkeys(bench.program_of(tool) for question, tool in calls
                                  if question['id'] == f'q{at}'))

    design = bench.sequences(list(dict.fromkeys(map(bench.program_of, order))))
    assert len(design) == 4
    assert programs(1, 0) == design[1] and programs(1, 1) == design[2]
    assert programs(2, 0) == design[2] and programs(5, 0) == programs(1, 0)


def test_codecites_commands_take_turns_to_go_first():
    order = bench.tool_order(1)
    symbol = [q('exact-symbol', 'a', 'q0')]

    def ours(rnd):
        return [tool for _q, tool in bench.round_calls(symbol, order, rnd, 'warm')
                if tool.startswith('codecite')]

    # The turn changes each time the four sequences have gone round.
    assert ours(0) == ours(1) == ours(2) == ours(3) == ours(8)
    assert ours(4) == ours(5) == ours(6) == ours(7) == ours(0)[::-1]


def test_a_server_round_calls_only_the_tools_with_a_server():
    calls = bench.round_calls(QUESTIONS, bench.tool_order(1), 1, 'server')
    assert {tool for _q, tool in calls} == set(bench.SERVER_TOOLS)
    assert sorted(tool for question, tool in calls if question['id'] == 'q2') == [
        'codecite-search', 'zoekt']


# Measuring one step.
def fake_process(exit=0, stderr='', timed_out=False):
    return dict(ms=1.0, cpu_ms=1.0, rss_kb=1, bytes=3, exit=exit, timed_out=timed_out,
                stderr=stderr, stdout='a.rs')


def tmp_ctx(tmp_path):
    return tools.Context(tree=tmp_path, corpus='fx', run=tmp_path, programs=PROGRAMS)


def step(tmp_path, state, rounds, limit=None, questions=QUESTIONS, order=None):
    rows = []
    memory = bench.measure_step('fx', state, rounds, questions, tmp_ctx(tmp_path), tmp_path,
                                order or bench.tool_order(1), rows.append,
                                limit or bench.Limit(10 ** 9))
    return rows, memory


def test_warm_has_an_untimed_round_and_cold_has_none(monkeypatch, tmp_path):
    monkeypatch.setattr(bench, 'run_call', lambda cmd, cwd, env, evict, timeout: fake_process())
    warm, _memory = step(tmp_path, 'warm', 2)
    cold, _memory = step(tmp_path, 'cold', 2)
    assert sorted({r['round'] for r in warm}) == [0, 1, 2]
    assert sorted({r['round'] for r in cold}) == [1, 2]
    # Every tool once per question per round: 5 + 4 + 5 + 4 calls a round.
    assert len(warm) == 3 * 18 and len(cold) == 2 * 18
    assert set(warm[0]) == {'repo', 'id', 'class', 'tool', 'state', 'round', 'ms', 'cpu_ms',
                            'rss_kb', 'bytes', 'exit', 'error'}
    assert all(r['error'] is None for r in warm)


def test_a_cold_call_evicts_the_tree_the_index_and_the_binary_first(monkeypatch, tmp_path):
    tree = tmp_path / 'tree'
    (tree / 'src').mkdir(parents=True)
    (tree / 'src' / 'a.rs').write_text('')
    run = tmp_path / 'run'
    db = bench.db_path(run, 'fx')
    db.parent.mkdir(parents=True)
    db.write_text('')
    shard = run / 'zoekt' / 'tree' / 'shard.zoekt'
    shard.parent.mkdir(parents=True)
    shard.write_text('')
    binaries = {}
    for name in ('codecite', 'rg', 'git', 'zoekt'):
        binaries[name] = tmp_path / name
        binaries[name].write_text('')
    ctx = tools.Context(tree=tree, corpus='fx', run=run,
                        programs={k: str(v) for k, v in binaries.items()})
    evicted = {}

    events = []

    def call(cmd, cwd, env, evict, timeout):
        events.append('call')
        return fake_process()

    def evict_files(paths):
        events.append('evict')
        evicted[len(evicted)] = set(paths)

    monkeypatch.setattr(bench, 'run_call', call)
    monkeypatch.setattr(bench, 'evict_files', evict_files)
    monkeypatch.setattr(bench.os, 'sync', lambda: events.append('sync'))
    rows = []
    bench.measure_step('fx', 'cold', 1, [q('exact-symbol', 'a', 'q1')], ctx, run,
                       list(bench.TOOLS), rows.append, bench.Limit(10 ** 9))
    # Dirty pages can't be dropped, so the disk is synced once before the first eviction.
    assert events == ['sync'] + ['evict', 'call'] * len(bench.TOOLS)
    for row, files in zip(rows, evicted.values(), strict=True):
        assert tree / 'src' / 'a.rs' in files
        program = bench.adapters.ADAPTERS[row['tool']].program
        assert binaries[program] in files
        # `codecite def` reads `codecite search`'s index, so its cold call evicts that.
        assert (db in files) == row['tool'].startswith('codecite')
        assert (shard in files) == (row['tool'] == 'zoekt')


def test_a_failed_call_is_recorded_as_a_failure_and_the_run_goes_on(monkeypatch, tmp_path):
    def call(cmd, cwd, env, evict, timeout):
        if cmd[0] == '/opt/rg':
            return fake_process(exit=2, stderr='regex parse error')
        if cmd[0] == '/opt/zoekt':
            return fake_process(exit=-9, timed_out=True)
        if cmd[0] == '/usr/bin/git':
            raise FileNotFoundError('git')
        return fake_process()

    monkeypatch.setattr(bench, 'run_call', call)
    rows, _memory = step(tmp_path, 'cold', 1, questions=[q('exact-symbol', 'a', 'q1')])
    errors = {r['tool']: r['error'] for r in rows}
    assert errors['rg-l'] == 'exit 2: regex parse error'
    assert errors['zoekt'] == 'timed out after 60 s'
    assert errors['git-grep-l'].startswith('could not run')
    assert errors['codecite-search'] is None and errors['codecite-def'] is None
    assert len(rows) == len(bench.TOOLS)


def test_a_step_that_passes_the_limit_stops_the_run_naming_the_step(monkeypatch, tmp_path):
    clock = Clock()
    limit = bench.Limit(300, clock)
    timeouts = []

    def call(cmd, cwd, env, evict, timeout):
        timeouts.append(timeout)
        clock.now += 100
        return fake_process(timed_out=clock.now >= 300)

    monkeypatch.setattr(bench, 'run_call', call)
    rows = []
    with pytest.raises(bench.BenchError, match='passed its 300 s limit during fx warm, round '
                                               '0 of 2'):
        bench.measure_step('fx', 'warm', 2, QUESTIONS, tmp_ctx(tmp_path), tmp_path,
                           bench.tool_order(1), rows.append, limit)
    # A call gets the call timeout, or what the limit has left when that is less; the call
    # the limit cut off is the run's end, not a failed call.
    assert timeouts == [60, 60, 60]
    assert len(rows) == 2 and all(r['error'] is None for r in rows)
    clock.now = 290
    monkeypatch.setattr(bench, 'run_call',
                        lambda cmd, cwd, env, evict, timeout: timeouts.append(timeout)
                        or fake_process())
    bench.measure_step('fx', 'cold', 1, QUESTIONS[:1], tmp_ctx(tmp_path), tmp_path,
                       bench.tool_order(1), rows.append, limit)
    assert timeouts[-1] == 10


class FakeSession:
    """A server: `replies` maps a request name to its reply, or to an exception to raise."""

    def __init__(self, replies, closed):
        self.replies, self.closed, self.calls = replies, closed, []
        self.proc = type('Proc', (), {'pid': os.getpid()})()

    def call_tool(self, name, arguments, timeout=None):
        self.calls.append((name, timeout))
        reply = self.replies.get(name, {'result': {'content': []}})
        if isinstance(reply, Exception):
            raise reply
        return reply, 7, 2.5

    def close(self):
        self.closed.append(self)


def fake_servers(monkeypatch, replies=None, fail=()):
    closed, started = [], []

    def start(server, ctx, run, repo, timeout, start_timeout):
        started.append((server, timeout, start_timeout))
        if server in fail:
            raise mcp.McpError(f'{server} would not start')
        return FakeSession((replies or {}).get(server, {'search': {'Result': {'Files': []}}}
                                               if server == 'zoekt' else {}), closed)

    monkeypatch.setattr(bench, 'start_server', start)
    return started, closed


def test_a_server_step_times_requests_to_both_servers(monkeypatch, tmp_path):
    started, closed = fake_servers(monkeypatch)
    rows, memory = step(tmp_path, 'server', 1)
    assert [s[0] for s in started] == ['codecite', 'zoekt'] and len(closed) == 2
    assert {r['tool'] for r in rows} == set(bench.SERVER_TOOLS)
    assert sorted({r['round'] for r in rows}) == [0, 1]
    assert set(rows[0]) == {'repo', 'id', 'class', 'tool', 'state', 'round', 'ms', 'bytes',
                            'error'}
    assert all((r['ms'], r['bytes'], r['error']) == (2.5, 7, None) for r in rows)
    assert set(memory) == {'codecite', 'zoekt'} and all(kb > 0 for kb in memory.values())


def test_a_server_reply_that_is_an_error_is_a_failed_call(monkeypatch, tmp_path):
    fake_servers(monkeypatch, {'zoekt': {'search': {'Error': 'bad query', 'status': 400}}})
    rows, _memory = step(tmp_path, 'server', 1, questions=QUESTIONS[:1])
    errors = {r['tool']: r['error'] for r in rows}
    assert 'bad query' in errors['zoekt'] and errors['codecite-search'] is None


def test_a_server_call_that_raises_is_a_failed_call_and_the_server_is_restarted(monkeypatch,
                                                                                tmp_path):
    started, closed = fake_servers(monkeypatch, {'codecite': {
        'definition': mcp.McpError('no reply within 60 s')}})
    rows, _memory = step(tmp_path, 'server', 1, questions=QUESTIONS[:1])
    failed = [r for r in rows if r['error']]
    # Both rounds' definitions fail; the run goes on and `search` and zoekt still answer.
    assert [(r['tool'], r['round'], r['ms']) for r in failed] == [
        ('codecite-def', 0, None), ('codecite-def', 1, None)]
    assert failed[0]['error'].startswith('the codecite server failed and was restarted: ')
    assert len(rows) == 6 and set(failed[0]) == set(rows[1])
    # A late reply would land in the next call's time, so each failure restarts the server.
    assert [s[0] for s in started] == ['codecite', 'zoekt', 'codecite', 'codecite']
    assert len(closed) == 4


def test_a_restarted_server_gets_an_untimed_search_before_its_next_timed_call(monkeypatch,
                                                                              tmp_path):
    sessions = []
    fake_servers(monkeypatch, {'codecite': {'definition': mcp.McpError('no reply')}})
    start = bench.start_server

    def keep(*args):
        sessions.append(start(*args))
        return sessions[-1]

    monkeypatch.setattr(bench, 'start_server', keep)
    rows, _memory = step(tmp_path, 'server', 1, questions=QUESTIONS[:1])
    first, _zoekt, second, third = sessions
    # Each replacement answers one search nobody records before anything else is asked.
    assert [name for name, _timeout in second.calls][0] == 'search'
    assert [name for name, _timeout in third.calls][0] == 'search'
    asked = sum(len([n for n, _t in s.calls]) for s in (first, second, third))
    recorded = len([r for r in rows if r['tool'].startswith('codecite')])
    assert asked == recorded + 2


def test_a_restarted_servers_peak_memory_is_the_largest_of_its_processes(monkeypatch,
                                                                         tmp_path):
    pids = iter(range(100, 200))
    fake_servers(monkeypatch, {'codecite': {'definition': mcp.McpError('no reply')}})
    start = bench.start_server

    def numbered(*args):
        session = start(*args)
        session.proc = type('Proc', (), {'pid': next(pids)})()
        return session

    monkeypatch.setattr(bench, 'start_server', numbered)
    # codecite is 100, then 102 and 103 after its two restarts; zoekt is 101.
    monkeypatch.setattr(bench, 'peak_rss_kb', {100: 900, 101: 50, 102: 300, 103: None}.get)
    _rows, memory = step(tmp_path, 'server', 1, questions=QUESTIONS[:1])
    assert memory == {'codecite': 900, 'zoekt': 50}


def test_a_server_that_will_not_restart_stops_the_run(monkeypatch, tmp_path):
    started, _closed = fake_servers(monkeypatch, {'codecite': {
        'definition': mcp.McpError('no reply within 60 s')}})
    start = bench.start_server

    def once(server, *args):
        if [s[0] for s in started].count(server) >= 1 and server == 'codecite':
            raise mcp.McpError('codecite would not start')
        return start(server, *args)

    monkeypatch.setattr(bench, 'start_server', once)
    with pytest.raises(bench.BenchError, match="starting codecite's server: codecite would"):
        step(tmp_path, 'server', 1, questions=QUESTIONS[:1])


def test_a_restarted_server_that_cannot_answer_a_search_stops_the_run(monkeypatch, tmp_path):
    fake_servers(monkeypatch, {'codecite': {'search': mcp.McpError('no reply within 60 s')}})
    with pytest.raises(bench.BenchError, match="warming codecite's restarted server"):
        step(tmp_path, 'server', 1, questions=QUESTIONS[:1])


def test_a_restarted_server_whose_warm_up_search_is_an_error_stops_the_run(monkeypatch,
                                                                           tmp_path):
    fake_servers(monkeypatch, {'codecite': {'definition': mcp.McpError('no reply'),
                                            'search': {'error': 'the corpus is locked'}}})
    with pytest.raises(bench.BenchError, match="warming codecite's restarted server: JSON-RPC "
                                               'error: the corpus is locked'):
        step(tmp_path, 'server', 1, questions=QUESTIONS[:1])


def test_a_server_reply_of_an_unexpected_shape_is_a_failed_call(monkeypatch, tmp_path):
    # `content` holds strings where objects belong: reading it raises AttributeError.
    fake_servers(monkeypatch, {'codecite': {'search': {'result': {
        'isError': True, 'content': ['boom']}}}})
    rows, _memory = step(tmp_path, 'server', 1, questions=QUESTIONS[:1])
    errors = {r['error'] for r in rows if r['tool'] == 'codecite-search'}
    assert len(errors) == 1 and errors.pop().startswith('reply has an unexpected shape: ')


def test_a_cold_call_takes_its_timeout_after_the_eviction(monkeypatch, tmp_path):
    now = [0.0]
    limit = bench.Limit(100, clock=lambda: now[0])
    timeouts = []
    monkeypatch.setattr(bench.os, 'sync', lambda: None)
    monkeypatch.setattr(bench, 'evict_files', lambda paths: now.__setitem__(0, now[0] + 70))
    monkeypatch.setattr(bench, 'run_call', lambda cmd, cwd, env, evict, timeout:
                        timeouts.append((evict, timeout)) or fake_process())
    with pytest.raises(bench.BenchError, match='passed its 100 s limit during fx cold'):
        step(tmp_path, 'cold', 1, limit=limit, questions=QUESTIONS[:1])
    # The first eviction took 70 s of the 100: the call gets the 30 left, not 60. The
    # second eviction passes the limit, and no call is made after it.
    assert timeouts == [(None, 30.0)]


def test_a_server_that_fails_to_start_stops_the_run(monkeypatch, tmp_path):
    _started, closed = fake_servers(monkeypatch, fail=('zoekt',))
    with pytest.raises(bench.BenchError, match="fx server, starting zoekt's server: zoekt "
                                               'would not start'):
        step(tmp_path, 'server', 1)
    assert len(closed) == 1  # codecite's, started first, is closed


def test_a_server_gets_what_the_limit_has_left_to_start(monkeypatch, tmp_path):
    started, _closed = fake_servers(monkeypatch)
    clock = Clock()
    limit = bench.Limit(1800, clock)
    clock.now = 1770
    step(tmp_path, 'server', 0, limit=limit, questions=QUESTIONS[:1])
    assert started == [('codecite', 60, 30), ('zoekt', 60, 30)]


# The run.
def plan_run(tmp_path, monkeypatch, plan, limit=None, cost=0, clock=None, seed=11):
    """Run `plan` over repository `fx` with every process faked; `cost` seconds pass on
    `clock` per call."""
    data = {'repos': {'fx': {'commit': 'c' * 40, 'questions': QUESTIONS[:3]}}}
    table = {question['id']: {'rule': 'none', 'answers': []} for question in QUESTIONS[:3]}
    checked = []
    monkeypatch.setattr(bench, 'check_ready',
                        lambda run, data, repo, programs, timeout: checked.append(repo))
    monkeypatch.setattr(bench.labels, 'read', lambda: table)
    monkeypatch.setattr(bench, 'versions', lambda programs: {'rg': 'ripgrep 15'})
    fake_servers(monkeypatch)

    def call(cmd, cwd, env, evict, timeout):
        if clock:
            clock.now += cost
        return fake_process()

    monkeypatch.setattr(bench, 'run_call', call)
    out = tmp_path / 'out'
    path = bench.run_plan(tmp_path, data, plan, PROGRAMS, limit or bench.Limit(plan.limit),
                          out=out, seed=seed, load=None)
    return path, out, checked


PLAN = bench.Plan('quick', 300, (('fx', 'warm', 2), ('fx', 'server', 1), ('fx', 'cold', 1)))


def test_a_run_writes_its_plans_directory_whole(tmp_path, monkeypatch):
    stale = tmp_path / 'out' / 'quick'
    stale.mkdir(parents=True)
    (stale / 'calls.jsonl').write_text('{"repo": "old", "state": "warm", "round": 1}\n')
    path, out, checked = plan_run(tmp_path, monkeypatch, PLAN)
    assert path == out / 'quick' / 'summary.md' and checked == ['fx']
    rows, meta = results.read_run(out / 'quick')
    # Nothing of an earlier run is kept or merged.
    assert {r['repo'] for r in rows} == {'fx'}
    assert [(s['repo'], s['state'], s['rounds']) for s in meta['steps']] == list(PLAN.steps)
    # Every tool once per question per round: 3 questions, def on two of them.
    warm = [r for r in rows if r['state'] == 'warm' and r['round'] == 1]
    assert len(warm) == 3 * 4 + 2
    assert {(r['id'], r['tool']) for r in warm} == {
        (question['id'], tool) for question in QUESTIONS[:3] for tool in bench.TOOLS
        if not (tool == 'codecite-def' and question['class'] == 'rare-term')}
    # The seed and the starting order it gave are in the results, and so is the load.
    assert meta['seed'] == 11 and meta['order'] == bench.tool_order(11)
    assert len(meta['load_start']) == 3 and len(meta['load_end']) == 3
    assert all(len(s['load_before']) == 3 for s in meta['steps'])
    assert (meta['plan'], meta['limit_seconds']) == ('quick', 300)
    assert set(meta['server_peak_rss_kb']['fx']) == {'codecite', 'zoekt'}
    assert '## fx, warm' in path.read_text()


def test_a_run_draws_and_records_a_seed_when_none_is_given(tmp_path, monkeypatch):
    _path, out, _checked = plan_run(tmp_path, monkeypatch, PLAN, seed=None)
    meta = results.read_run(out / 'quick')[1]
    assert isinstance(meta['seed'], int) and meta['order'] == bench.tool_order(meta['seed'])


def test_a_run_that_passes_its_limit_stops_and_writes_nothing(tmp_path, monkeypatch):
    clock = Clock()
    with pytest.raises(bench.BenchError, match='passed its 300 s limit during fx cold, round '
                                               '1 of 1; no results were written'):
        # 3 warm rounds of 14 calls at 7 s are 294 s, so the cold step's first call passes it.
        plan_run(tmp_path, monkeypatch, PLAN, bench.Limit(300, clock), cost=7, clock=clock)
    assert not (tmp_path / 'out').exists()


def test_a_run_inside_its_limit_says_how_long_it_took(tmp_path, monkeypatch):
    clock = Clock()
    _path, out, _checked = plan_run(tmp_path, monkeypatch, PLAN, bench.Limit(300, clock),
                                    cost=1, clock=clock)
    meta = results.read_run(out / 'quick')[1]
    assert meta['seconds'] == 3 * 14 + 14  # the warm and cold calls; a faked server call is free
    assert meta['steps'][0]['seconds'] == 42


def test_a_run_stops_before_it_times_anything_when_a_repository_is_not_ready(tmp_path,
                                                                             monkeypatch):
    def not_ready(run, data, repo, programs, timeout):
        raise bench.BenchError('fx: zoekt has no index; run `uv run search-speed prepare`')

    called = []
    monkeypatch.setattr(bench, 'check_ready', not_ready)
    monkeypatch.setattr(bench, 'run_call', lambda *a, **k: called.append(a))
    with pytest.raises(bench.BenchError, match='has no index'):
        bench.run_plan(tmp_path, {'repos': {'fx': {'commit': 'c', 'questions': []}}}, PLAN,
                       PROGRAMS, bench.Limit(300), out=tmp_path / 'out')
    assert not called and not (tmp_path / 'out').exists()
