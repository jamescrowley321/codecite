"""Unit tests for the argument builders, outcome classification, eviction and preparation."""

import http.client
import json
import os
import subprocess
from pathlib import Path

import pytest
from side_by_side import tools

from search_speed import bench

PROGRAMS = dict(rg='/opt/rg', git='/usr/bin/git', codecite='/opt/codecite',
                codegraph='/opt/codegraph', zoekt='/opt/zoekt', semble='/opt/semble',
                codanna='/opt/codanna', probe='/opt/probe')
# With the program that builds zoekt's index, which index reuse needs.
FULL = dict(PROGRAMS, **{'zoekt-index': '/opt/zoekt-index'})
CTX = tools.Context(tree=Path('/w/fx'), corpus='fx', run=Path('/r'), programs=PROGRAMS)


def q(cls, text='parse_config'):
    return {'id': 'q', 'text': text, 'class': cls}


def nl(text='where is the config parsed', keywords=('config', 'pars')):
    return {'id': 'n', 'text': text, 'class': 'natural-language', 'keywords': list(keywords)}


# Argument builders: side-by-side's adapters, plus the three line-printing tools.
def test_argv_every_tool():
    question = q('exact-symbol')
    assert bench.argv('rg-n', question, CTX) == ['/opt/rg', '-n', '-w', '-F', '-e',
                                                 'parse_config']
    assert bench.argv('rg-l', question, CTX) == ['/opt/rg', '-l', '-w', '-F', '-e',
                                                 'parse_config']
    assert bench.argv('git-grep', question, CTX) == ['/usr/bin/git', 'grep', '-n', '-w', '-F',
                                                     '-e', 'parse_config']
    assert bench.argv('git-grep-l', question, CTX) == ['/usr/bin/git', 'grep', '-l', '-w',
                                                       '-F', '-e', 'parse_config']
    assert bench.argv('zoekt', question, CTX) == ['/opt/zoekt', '-index_dir', '/r/zoekt/fx',
                                                  '-l', 'case:yes ("\\\\bparse_config\\\\b")']
    assert bench.argv('codecite-search', question, CTX) == [
        '/opt/codecite', 'search', '--limit', '10', '--', 'fx', 'parse_config']
    assert bench.argv('codecite-grep', question, CTX) == ['/opt/codecite', 'grep', '-F', '--',
                                                          'fx', 'parse_config']
    assert bench.argv('codecite-def', question, CTX) == ['/opt/codecite', 'def', '--', 'fx',
                                                         'parse_config']
    assert bench.argv('codegraph-query', question, CTX) == [
        '/opt/codegraph', 'query', '-p', '.', '-l', '10', '--', 'parse_config']
    assert bench.argv('codegraph-explore', question, CTX) == [
        '/opt/codegraph', 'explore', '-p', '.', '--max-files', '10', '--', 'parse_config']
    for tool in ('semble', 'codanna', 'probe'):
        cmd = bench.argv(tool, question, CTX)
        assert cmd[0] == f'/opt/{tool}' and any('parse_config' in a for a in cmd)


def test_natural_language_gives_grep_tools_the_keywords():
    question = nl()
    assert bench.argv('rg-n', question, CTX) == ['/opt/rg', '-n', '-i', '-F', '-e', 'config',
                                                 '-e', 'pars']
    assert bench.argv('git-grep', question, CTX)[3:] == ['-i', '-F', '-e', 'config', '-e',
                                                         'pars']
    assert bench.argv('codecite-grep', question, CTX) == ['/opt/codecite', 'grep', '-i', '--',
                                                          'fx', 'config|pars']
    assert bench.argv('zoekt', question, CTX)[-1] == 'case:no ("config" or "pars")'
    assert bench.argv('codecite-search', question, CTX)[-1] == 'where is the config parsed'
    assert bench.argv('codecite-def', question, CTX) is None
    assert bench.hot_request('codecite-def', question, CTX) is None
    assert bench.hot_request('codecite-grep', question, CTX) == (
        'codecite', 'grep', {'pattern': 'config|pars', 'corpus': 'fx', 'ignore_case': True})


@pytest.mark.parametrize('cls', ['exact-symbol', 'ambiguous-symbol', 'miss'])
def test_def_runs_on_symbol_classes_and_misses(cls):
    assert bench.argv('codecite-def', q(cls), CTX) is not None
    assert bench.hot_request('codecite-def', q(cls), CTX) is not None


@pytest.mark.parametrize('cls', ['rare-term', 'broad-term'])
def test_def_skips_terms(cls):
    assert bench.argv('codecite-def', q(cls), CTX) is None
    assert bench.hot_request('codecite-def', q(cls), CTX) is None
    assert bench.argv('rg-n', q(cls), CTX) is not None


def test_unknown_tool():
    with pytest.raises(KeyError):
        bench.argv('ag', q('miss'), CTX)


def test_hot_requests_mirror_the_command_lines():
    question = q('exact-symbol')
    assert bench.hot_request('codecite-search', question, CTX) == (
        'codecite', 'search', {'query': 'parse_config', 'corpus': 'fx', 'limit': 10})
    assert bench.hot_request('codecite-grep', question, CTX) == (
        'codecite', 'grep', {'pattern': 'parse_config', 'corpus': 'fx', 'fixed': True})
    assert bench.hot_request('codecite-def', question, CTX) == (
        'codecite', 'definition', {'symbol': 'parse_config', 'corpus': 'fx'})
    assert bench.hot_request('codegraph-explore', question, CTX) == (
        'codegraph', 'codegraph_explore', {'query': 'parse_config', 'projectPath': '/w/fx'})
    assert bench.hot_request('zoekt', question, CTX) == (
        'zoekt', 'search', {'Q': 'case:yes ("\\\\bparse_config\\\\b")', 'Opts': {}})


@pytest.mark.parametrize('tool', ['rg-n', 'rg-l', 'git-grep', 'git-grep-l', 'codegraph-query',
                                  'semble', 'codanna', 'probe'])
def test_no_hot_state_without_a_server(tool):
    assert bench.hot_request(tool, q('exact-symbol'), CTX) is None


def test_server_argv():
    assert bench.server_argv('codecite', CTX) == ['/opt/codecite', 'mcp']
    assert bench.server_argv('codegraph', CTX) == ['/opt/codegraph', 'serve', '--mcp', '-p',
                                                   '/w/fx', '--no-watch']
    ctx = tools.Context(tree=Path('/w/fx'), corpus='fx', run=Path('/r'),
                        programs={'zoekt-webserver': '/opt/zw'})
    assert bench.server_argv('zoekt', ctx, 6070) == ['/opt/zw', '-index', '/r/zoekt/fx',
                                                     '-listen', '127.0.0.1:6070', '-html=false',
                                                     '-rpc']


def test_pairs_per_state():
    questions = [q('rare-term', 'x'), q('exact-symbol', 'y')]
    warm = bench.pairs(questions, 'warm')
    assert len(warm) == 2 * len(bench.TOOLS) - 1
    hot = bench.pairs(questions, 'hot')
    assert {t for _q, t in hot} == set(bench.HOT_TOOLS)
    # def has no rare-term call, hot or not.
    assert len(hot) == 2 * len(bench.HOT_TOOLS) - 1


def test_pairs_of_no_tools_are_none():
    assert bench.pairs([q('exact-symbol')], 'warm', []) == []


def test_pairs_keep_to_the_tools_asked_for():
    questions = [q('exact-symbol', 'y'), nl()]
    assert bench.pairs(questions, 'warm', ['zoekt', 'codecite-def']) == [
        (questions[0], 'zoekt'), (questions[0], 'codecite-def'), (questions[1], 'zoekt')]


def test_round_order_is_shuffled_and_reproducible():
    work = bench.pairs([q('rare-term', 'x'), q('exact-symbol', 'y')], 'warm')
    one = bench.round_order(work, 'fx', 'warm', 1)
    assert one == bench.round_order(work, 'fx', 'warm', 1)
    assert sorted(map(repr, one)) == sorted(map(repr, work))
    assert [bench.round_order(work, 'fx', 'warm', r) for r in range(1, 5)] != [work] * 4


# Outcome classification.
NO_SYMBOL = 'error: the corpus defines no symbol `nothing`; no candidates'


@pytest.mark.parametrize('tool', ['rg-n', 'rg-l', 'git-grep'])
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
def test_def_exit_1_for_any_other_error_aborts(stderr):
    assert bench.call_error('codecite-def', 'miss', 1, stderr) is not None


@pytest.mark.parametrize('tool', ['codecite-search', 'codecite-grep', 'codegraph-query',
                                  'codegraph-explore', 'zoekt', 'semble', 'codanna'])
def test_other_tools_must_exit_0(tool):
    assert bench.call_error(tool, 'miss', 0, '') is None
    assert bench.call_error(tool, 'miss', 1, 'x') is not None


def tool_error(kind):
    return {'result': {'isError': True, 'content': [{'type': 'text', 'text': kind}],
                       'structuredContent': {'error': {'kind': kind, 'message': 'm'}}}}


def test_hot_outcomes():
    assert bench.hot_error('codecite-search', 'miss', {'result': {'content': []}}) is None
    assert bench.hot_error('codecite-def', 'miss', tool_error('no_such_symbol')) is None
    assert bench.hot_error('zoekt', 'miss', {'Result': {'Files': None}}) is None
    assert 'bad query' in bench.hot_error('zoekt', 'miss', {'Error': 'bad query',
                                                             'status': 400})
    assert bench.hot_error('codecite-def', 'exact-symbol', tool_error('no_such_symbol'))
    assert bench.hot_error('codecite-def', 'miss', tool_error('stale_index'))
    assert bench.hot_error('codecite-grep', 'miss', tool_error('unknown_corpus'))
    assert bench.hot_error('codecite-grep', 'miss', {'error': {'code': -32602}})
    assert 'not a JSON object' in bench.hot_error('zoekt', 'miss', None)
    assert 'not a JSON object' in bench.hot_error('codecite-search', 'miss', [])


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


def test_find_tool_prefers_the_environment(tmp_path):
    scripts = tmp_path / 'bin'
    scripts.mkdir()
    rg = scripts / 'rg'
    rg.write_text('#!/bin/sh\n')
    rg.chmod(0o755)
    assert bench.find_tool('rg', scripts=str(scripts)) == str(rg)
    with pytest.raises(bench.BenchError):
        bench.find_tool('no-such-tool-anywhere', scripts=str(scripts))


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


def test_runtime_files_of_a_binary(tmp_path):
    binary = tmp_path / 'codecite'
    binary.write_bytes(b'\x7fELF')
    assert bench.runtime_files(binary) == [binary]


def test_runtime_files_of_a_node_package_launcher(tmp_path):
    # As CodeGraph's npm shim: a `#!/usr/bin/env node` script in a package with a vendored
    # runtime under node_modules.
    package = tmp_path / 'codegraph'
    vendored = package / 'node_modules' / '@x' / 'codegraph-linux-x64'
    vendored.mkdir(parents=True)
    (package / 'package.json').write_text('{}')
    shim = package / 'npm-shim.js'
    shim.write_text('#!/bin/sh\n')
    (vendored / 'node').write_bytes(b'\x7fELF')
    link = tmp_path / 'bin-codegraph'
    link.symlink_to(shim)
    got = bench.runtime_files(link)
    assert got[0] == shim
    assert got[1] == Path('/bin/sh').resolve()
    assert set(got[2:]) == {package / 'package.json', vendored / 'node'}


def test_evict_files_tolerates_a_vanished_file(tmp_path):
    path = tmp_path / 'a'
    path.write_text('a')
    assert bench.evict_files([path, tmp_path / 'gone']) == 1


def test_run_call_measures_bytes_lines_and_exit(tmp_path):
    got = bench.run_call(['printf', 'a\\nbb\\n'], cwd=tmp_path, env=os.environ, evict=None)
    assert (got['bytes'], got['lines'], got['exit']) == (5, 2, 0)
    assert got['ms'] > 0 and got['cpu_ms'] >= 0 and got['rss_kb'] > 0


def test_run_call_evicts_before_the_call(tmp_path):
    seen = []
    bench.run_call(['true'], cwd=tmp_path, env=os.environ, evict=lambda: seen.append(1))
    assert seen == [1]


def test_rounds_for_linux_cold():
    assert bench.rounds_for('linux', 5, 5, 3, 1) == dict(warm=5, hot=5, cold=1)
    assert bench.rounds_for('keycloak', 5, 5, 3, 1) == dict(warm=5, hot=5, cold=3)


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


def test_clone_for():
    roots = dict(local=Path('/l'), history=Path('/h'))
    assert bench.clone_for('linux', {'source': 'local'}, roots) == Path('/l/linux')
    assert bench.clone_for('codecite', {'source': 'history'}, roots) == Path('/h/codecite')


def test_prepare_no_index_writes_no_index_row(clone, tmp_path):
    clone, first = clone
    run, out = tmp_path / 'run', tmp_path / 'out'
    data = {'repos': {'fx': {'source': 'local', 'commit': first, 'questions': []}}}
    bench.prepare(run, data, ['fx'], out=out, index=False,
                  roots=dict(local=tmp_path / 'clones'))
    assert (run / 'trees' / 'fx' / 'lib.rs').is_file()
    assert not (out / 'index.json').exists()


def test_prepare_indexes_every_tool_and_stops_on_a_codecite_failure(clone, tmp_path,
                                                                     monkeypatch):
    clone, first = clone
    data = {'repos': {'fx': {'source': 'local', 'commit': first, 'questions': []}}}
    seen, limits = [], []

    def index_repo(ctx, names, out, **given):
        seen.append(names)
        limits.append(given)
        return {'codanna': 'index failed: exit 1'} if len(seen) == 1 else \
            {'codecite-search': 'index failed: exit 2'}

    monkeypatch.setattr(bench.side_run, 'index_repo', index_repo)
    args = dict(out=tmp_path / 'out', programs=PROGRAMS, roots=dict(local=tmp_path / 'clones'))
    bench.prepare(tmp_path / 'run', data, ['fx'], index_timeout=600, index_memory=1 << 30,
                  **args)
    assert 'codanna' in seen[0] and 'codecite-search' in seen[0]
    assert limits == [dict(timeout=600, memory=1 << 30)]
    with pytest.raises(bench.BenchError, match='codecite-search'):
        bench.prepare(tmp_path / 'run', data, ['fx'], **args)
    # Left unset, side-by-side's own limits apply.
    assert limits[1] == {}


def test_prepare_builds_the_index_a_tool_shares(clone, tmp_path, monkeypatch):
    clone, first = clone
    data = {'repos': {'fx': {'source': 'local', 'commit': first, 'questions': []}}}
    seen = []
    monkeypatch.setattr(bench.side_run, 'index_repo',
                        lambda ctx, names, out, timeout=None: seen.append(sorted(names)) or {})
    args = dict(out=tmp_path / 'out', programs=PROGRAMS, roots=dict(local=tmp_path / 'clones'))
    run = tmp_path / 'run'
    bench.prepare(run, data, ['fx'], tool_names=['codecite-grep', 'codegraph-explore'], **args)
    assert seen[-1] == ['codecite-search', 'codegraph-query']
    # validate reads codecite's index, so a subset without it builds it while it is missing.
    bench.prepare(run, data, ['fx'], tool_names=['zoekt'], **args)
    assert seen[-1] == ['codecite-search', 'zoekt']
    bench.db_path(run, 'fx').parent.mkdir(parents=True)
    bench.db_path(run, 'fx').write_text('')
    bench.prepare(run, data, ['fx'], tool_names=['zoekt'], **args)
    assert seen[-1] == ['zoekt']


def test_codegraph_runs_one_process_no_dedup():
    env = bench.adapters.ADAPTERS['codegraph-query'].env(CTX)
    assert env['HOME'] == '/r/home'
    assert env['CODEGRAPH_NO_DAEMON'] == '1'
    assert env['CODEGRAPH_EXPLORE_DEDUP'] == '0'
    assert bench.adapters.server_env('codecite', CTX)['XDG_DATA_HOME'] == '/r/data'


def test_index_failures_carry_to_the_tools_that_share_the_index(tmp_path):
    (tmp_path / 'index.json').write_text(json.dumps({'fx': {
        'codecite-search': {'error': 'exit 2'}, 'zoekt': {'seconds': 1.0},
        'codanna': {'error': 'killed'}}}))
    assert bench.index_failures(tmp_path, 'fx') == {
        'codecite-search': 'exit 2', 'codecite-def': 'exit 2', 'codecite-grep': 'exit 2',
        'codanna': 'killed'}
    assert bench.index_failures(tmp_path, 'other') == {}


def test_make_tree_refuses_a_half_made_tree(clone, tmp_path):
    clone, first = clone
    run = tmp_path / 'run'
    (run / 'trees' / 'fx').mkdir(parents=True)
    with pytest.raises(bench.BenchError, match='not a finished work tree'):
        bench.make_tree(clone, run, 'fx', first)


def test_a_codanna_model_symlink_leaves_the_tree_clean(clone, tmp_path):
    clone, first = clone
    tree = bench.make_tree(clone, tmp_path / 'run', 'fx', first)
    (tree / '.fastembed_cache').symlink_to(tmp_path)
    assert bench.git('status', '--porcelain', cwd=tree) == ''


def test_make_tree_restores_a_missing_exclude(clone, tmp_path):
    clone, first = clone
    run = tmp_path / 'run'
    tree = bench.make_tree(clone, run, 'fx', first)
    (tree / '.git' / 'info' / 'exclude').write_text('')
    bench.make_tree(clone, run, 'fx', first)
    excluded = (tree / '.git' / 'info' / 'exclude').read_text().splitlines()
    assert {'.codegraph/', '.codanna/'} <= set(excluded)


def fake_call(out='', exit=0, stderr=''):
    return dict(ms=1.0, cpu_ms=1.0, rss_kb=1, bytes=len(out), lines=out.count('\n'), exit=exit,
                stderr=stderr, stdout=out)


def test_cold_rounds_evict_the_tree_the_index_and_late_index_files(monkeypatch, tmp_path):
    tree = tmp_path / 'tree'
    (tree / '.codegraph').mkdir(parents=True)
    (tree / '.codanna').mkdir()
    (tree / '.codanna' / 'x').write_text('')
    (tree / 'lib.rs').write_text('fn a() {}\n')
    run = tmp_path / 'run'
    db = bench.db_path(run, 'fx')
    db.parent.mkdir(parents=True)
    db.write_text('')
    evicted = []
    monkeypatch.setattr(bench, 'evict_files', lambda paths: evicted.append(set(paths)))
    monkeypatch.setattr(bench, 'runtime_files', lambda exe: [Path(exe)])

    def call(cmd, cwd, env, evict, memory=None, timeout=None):
        evict()
        # CodeGraph creates its WAL during the first call.
        (tree / '.codegraph' / 'codegraph.db-wal').write_text('')
        return fake_call()

    monkeypatch.setattr(bench, 'run_call', call)
    ctx = tools.Context(tree=tree, corpus='fx', run=run, programs=PROGRAMS)
    question = dict(q('exact-symbol', 'a'), rule='definition', answers=['lib.rs'])
    work = [(question, 'codegraph-explore'), (question, 'codecite-def')]
    bench.measure_state('fx', 'cold', 2, work, ctx, run, lambda r: None)
    flat = set().union(*evicted)
    # Two timed rounds and no untimed one: every cold call evicts first, so nothing is warmed.
    assert len(evicted) == 4
    assert tree / 'lib.rs' in flat and db in flat and Path('/opt/codegraph') in flat
    # A tool's own index is evicted for its calls; another tool's in-tree index is not.
    assert tree / '.codegraph' / 'codegraph.db-wal' in flat
    assert not any(tree / '.codanna' / 'x' in e for e in evicted)


class FakeSession:
    """A hot server: `replies` maps a request name to a reply, or to an exception it raises."""

    def __init__(self, server, replies, closed=None):
        self.server, self.replies, self.closed = server, replies, closed
        self.proc = type('Proc', (), dict(pid=os.getpid(), poll=lambda self: None))()

    def call_tool(self, name, arguments):
        reply = self.replies[name]
        if isinstance(reply, BaseException):
            raise reply
        return reply, 10, 1.5

    def close(self):
        if self.closed is not None:
            self.closed.append(self.server)


def fake_servers(monkeypatch, replies, closed=None, fail=(), timeouts=None):
    def start(server, ctx, run, repo, timeout=None):
        if timeouts is not None:
            timeouts[server] = timeout
        if server in fail:
            raise bench.mcp.McpError(f'{server} initialize failed')
        return FakeSession(server, replies, closed)
    monkeypatch.setattr(bench, 'start_server', start)


CODECITE_REPLY = {'result': {'structuredContent': {'results': [
    {'citation': 'fx@0123abc:lib.rs#L1-L2'}]}}}


def test_hot_sessions_close_when_a_strict_call_fails(monkeypatch, tmp_path):
    closed = []
    fake_servers(monkeypatch, {'search': bench.mcp.McpError('connection dropped'),
                               'codegraph_explore': {'result': {'content': []}}}, closed)
    work = [(labelled(), 'codecite-search'), (labelled(), 'codegraph-explore')]
    with pytest.raises(bench.BenchError, match='codecite-search hot: .*connection dropped'):
        bench.measure_state('fx', 'hot', 1, work, CTX, tmp_path, lambda r: None)
    assert sorted(closed) == ['codecite', 'codegraph']


def test_a_strict_server_that_fails_to_start_stops_the_run(monkeypatch, tmp_path):
    fake_servers(monkeypatch, {}, fail=('codecite',))
    with pytest.raises(bench.mcp.McpError, match='codecite initialize failed'):
        bench.measure_state('fx', 'hot', 1, [(labelled(), 'codecite-search')], CTX, tmp_path,
                            lambda r: None)


def test_a_non_strict_server_that_fails_to_start_is_skipped(monkeypatch, tmp_path):
    fake_servers(monkeypatch, {'search': CODECITE_REPLY}, fail=('codegraph', 'zoekt'))
    rows, skipped = [], {}
    work = [(labelled(), 'codecite-search'), (labelled(), 'codegraph-explore'),
            (labelled(), 'zoekt')]
    bench.measure_state('fx', 'hot', 1, work, CTX, tmp_path, rows.append, {'q': {'lib.rs'}},
                        skipped=skipped)
    assert {r['tool'] for r in rows} == {'codecite-search'}
    assert all(r['right'] for r in rows)
    assert skipped == {'codegraph-explore (hot)': 'codegraph server failed to start: '
                       'codegraph initialize failed',
                       'zoekt (hot)': 'zoekt server failed to start: zoekt initialize failed'}


@pytest.mark.parametrize('reply', [
    bench.mcp.McpError('read timed out'),
    http.client.IncompleteRead(b'{"Res'),
    None,
    {'Result': {'Files': [{'Name': 'no FileName'}]}},
    {'result': 'a string, not an object'},
    {'result': ['a', 'list']},
])
def test_a_non_strict_hot_call_failure_is_recorded(monkeypatch, tmp_path, reply):
    fake_servers(monkeypatch, {'search': reply, 'codegraph_explore': reply})
    rows = []
    work = [(labelled(), 'zoekt'), (labelled(), 'codegraph-explore')]
    bench.measure_state('fx', 'hot', 1, work, CTX, tmp_path, rows.append)
    assert {r['tool'] for r in rows} == {'zoekt', 'codegraph-explore'}
    assert all(r['error'] and r['right'] is False for r in rows)


def test_hot_servers_get_the_call_timeout(monkeypatch, tmp_path):
    timeouts = {}
    fake_servers(monkeypatch, {'search': CODECITE_REPLY}, timeouts=timeouts)
    bench.measure_state('fx', 'hot', 0, [(labelled(), 'codecite-search')], CTX, tmp_path,
                        lambda r: None, call_timeout=30)
    assert timeouts == {'codecite': 30}


def test_starting_a_server_keeps_its_own_allowance(monkeypatch, tmp_path):
    seen = {}

    def session(argv, cwd, env, stderr, timeout=600, start_timeout=600):
        seen.update(timeout=timeout, start_timeout=start_timeout)
    monkeypatch.setattr(bench.mcp, 'Session', session)
    bench.start_server('codecite', CTX, tmp_path, 'fx', timeout=30)
    assert seen == dict(timeout=30, start_timeout=600)
    # zoekt-webserver too: its 2 minutes to answer are not the call timeout.
    monkeypatch.setattr(bench.webserver, 'Session', lambda argv, cwd, env, stderr, timeout=600,
                        start_timeout=120: seen.update(timeout=timeout, start=start_timeout))
    bench.start_server('zoekt', CTX, tmp_path, 'fx', timeout=30)
    assert seen['timeout'] == 30 and seen['start'] == 120


def test_a_strict_call_that_times_out_stops_the_run(monkeypatch, tmp_path):
    monkeypatch.setattr(bench, 'run_call', lambda cmd, cwd, env, evict, memory=None, timeout=None:
                        dict(fake_call(), timed_out=True))
    ctx = tools.Context(tree=tmp_path, corpus='fx', run=tmp_path, programs=PROGRAMS)
    with pytest.raises(bench.BenchError, match='codecite-search warm: timed out after 30 s'):
        bench.measure_state('fx', 'warm', 1, [(labelled(), 'codecite-search')], ctx, tmp_path,
                            lambda r: None, call_timeout=30)


def test_hot_rows_and_server_peak_rss(monkeypatch, tmp_path):
    fake_servers(monkeypatch, {'search': CODECITE_REPLY})
    rows = []
    memory = bench.measure_state('fx', 'hot', 1, [(labelled(), 'codecite-search')], CTX,
                                 tmp_path, rows.append, {'q': {'lib.rs'}})
    assert set(memory) == {'codecite'} and memory['codecite'] > 0
    assert rows[1]['ms'] == 1.5 and rows[1]['bytes'] == 10 and rows[1]['right'] is True


def test_measure_records_server_memory_and_skipped_servers(monkeypatch, tmp_path):
    fake_servers(monkeypatch, {'search': CODECITE_REPLY}, fail=('codegraph',))
    run, out = tmp_path / 'run', tmp_path / 'out'
    bench.tree_dir(run, 'fx').mkdir(parents=True)
    data = {'repos': {'fx': {'source': 'local', 'commit': 'c', 'questions': [q('exact-symbol')]}}}
    table = {'q': {'rule': 'definition', 'answers': ['lib.rs']}}
    monkeypatch.setattr(bench, 'versions', lambda programs: {})
    bench.measure(run, data, ['fx'], PROGRAMS, {'fx': dict(hot=1)}, ['hot'], out=out,
                  tool_names=['codecite-search', 'codegraph-explore'], table=table,
                  load=lambda **kwargs: [])
    meta = json.loads((out / 'metadata.json').read_text())['repos']['fx']
    assert meta['server_peak_rss_kb']['codecite'] > 0
    assert 'codegraph-explore (hot)' in meta['skipped']


def test_a_tool_subset_must_match_the_rounds_already_measured(monkeypatch, tmp_path):
    fake_servers(monkeypatch, dict.fromkeys(['search', 'grep', 'definition'], CODECITE_REPLY))
    run, out = tmp_path / 'run', tmp_path / 'out'
    bench.tree_dir(run, 'fx').mkdir(parents=True)
    data = {'repos': {'fx': {'source': 'local', 'commit': 'c', 'questions': [q('exact-symbol')]}}}
    table = {'q': {'rule': 'definition', 'answers': ['lib.rs']}}
    monkeypatch.setattr(bench, 'versions', lambda programs: {})
    monkeypatch.setattr(bench.side_run, 'can_cap', lambda: True)
    args = dict(out=out, table=table, load=lambda **kwargs: [])
    bench.measure(run, data, ['fx'], PROGRAMS, {'fx': dict(hot=2)}, ['hot'],
                  tool_names=['codecite-search'], **args)
    with pytest.raises(bench.BenchError, match='hot was measured with 2 rounds, not 1'):
        bench.measure(run, data, ['fx'], PROGRAMS, {'fx': dict(hot=1)}, ['hot'],
                      tool_names=['codecite-def'], **args)
    # Every tool at once replaces the rows, so any rounds go.
    bench.measure(run, data, ['fx'], PROGRAMS, {'fx': dict(hot=1)}, ['hot'], **args)


def labelled(cls='exact-symbol', text='a', answers=('lib.rs',), rule='definition'):
    return dict(q(cls, text), rule=rule, answers=list(answers))


def test_every_call_is_scored(monkeypatch, tmp_path):
    outputs = {'/opt/rg': 'lib.rs:1:fn a() {}\n',
               '/opt/codecite': 'fx@0123abc:other.rs#L3-L4 · function a\n'}
    monkeypatch.setattr(bench, 'run_call', lambda cmd, cwd, env, evict, memory=None, timeout=None:
                        fake_call(outputs[cmd[0]]))
    rows = []
    ctx = tools.Context(tree=tmp_path, corpus='fx', run=tmp_path, programs=PROGRAMS)
    question = labelled()
    bench.measure_state('fx', 'warm', 1, [(question, 'rg-n'), (question, 'codecite-def')], ctx,
                        tmp_path, rows.append, {'q': {'lib.rs'}})
    by_tool = {(r['tool'], r['round']): r for r in rows}
    assert by_tool[('rg-n', 1)]['right'] is True and by_tool[('rg-n', 1)]['answer_at'] == 1
    assert by_tool[('codecite-def', 1)]['right'] is False
    assert all('cpu_ms' in r and 'rss_kb' in r for r in rows)


def test_a_strict_tool_failure_stops_the_run_and_any_other_is_recorded(monkeypatch, tmp_path):
    monkeypatch.setattr(bench, 'run_call', lambda cmd, cwd, env, evict, memory=None, timeout=None:
                        fake_call(exit=3, stderr='boom'))
    ctx = tools.Context(tree=tmp_path, corpus='fx', run=tmp_path, programs=PROGRAMS)
    rows = []
    bench.measure_state('fx', 'warm', 0, [(labelled(), 'codanna')], ctx, tmp_path, rows.append)
    assert rows[0]['error'] == 'exit 3: boom' and rows[0]['right'] is False
    with pytest.raises(bench.BenchError, match='codecite-search warm: exit 3'):
        bench.measure_state('fx', 'warm', 0, [(labelled(), 'codecite-search')], ctx, tmp_path,
                            rows.append)


def test_a_call_that_times_out_stops_its_tool_for_the_state(monkeypatch, tmp_path):
    seen = []

    def call(cmd, cwd, env, evict, memory=None, timeout=None):
        seen.append((cmd[0], timeout))
        return dict(fake_call(), timed_out=cmd[0] == '/opt/semble')

    monkeypatch.setattr(bench, 'run_call', call)
    ctx = tools.Context(tree=tmp_path, corpus='fx', run=tmp_path, programs=PROGRAMS)
    rows, skipped = [], {}
    bench.measure_state('fx', 'warm', 2, [(labelled(), 'semble'), (labelled(), 'rg-l')], ctx,
                        tmp_path, rows.append, skipped=skipped, call_timeout=30)
    semble = [r for r in rows if r['tool'] == 'semble']
    assert len(semble) == 1 and semble[0]['error'] == 'timed out after 30 s'
    assert len([r for r in rows if r['tool'] == 'rg-l']) == 3
    assert skipped == {'semble (warm)': 'stopped at round 0: a call timed out after 30 s'}
    assert all(timeout == 30 for _, timeout in seen)


class Clock:
    """A monotonic clock a test moves by hand: `calls` advance it, nothing else does."""

    def __init__(self, now=0.0):
        self.now = now

    def __call__(self):
        return self.now


def timed_calls(monkeypatch, clock, cost, seen=None):
    """Fake the process under `run_call` (side-by-side's `measured`): a call of the program at
    cmd[0] takes `cost[cmd[0]]` seconds on `clock`, or its timeout if that is less, and then
    says it timed out. `run_call` itself is the real one."""
    def measured(cmd, cwd, env, timeout=None):
        took = cost(cmd) if callable(cost) else cost[cmd[0]] if isinstance(cost, dict) else cost
        timed_out = timeout is not None and took > timeout
        clock.now += timeout if timed_out else took
        if seen is not None:
            seen.append((cmd[0], timeout))
        out = b'[]' if cmd[0] == '/opt/semble' else b''
        return bench.side_run.Measured(0, out, b'', took * 1000, 1.0, 1, timed_out)
    monkeypatch.setattr(bench.side_run, 'measured', measured)


def tmp_ctx(tmp_path):
    return tools.Context(tree=tmp_path, corpus='fx', run=tmp_path, programs=PROGRAMS)


def test_a_tool_over_its_budget_stops_but_codecite_never_does(monkeypatch, tmp_path):
    clock = Clock()
    timed_calls(monkeypatch, clock, 1.5)
    rows, skipped = [], {}
    bench.measure_state('fx', 'warm', 4, [(labelled(), 'semble'),
                                          (labelled(), 'codecite-search')],
                        tmp_ctx(tmp_path), tmp_path, rows.append, skipped=skipped, budget=2,
                        clock=clock)
    # 1.5 s, then 3 s: over a 2 s budget after round 1.
    assert len([r for r in rows if r['tool'] == 'semble']) == 2
    assert len([r for r in rows if r['tool'] == 'codecite-search']) == 5
    assert skipped == {'semble (warm)': 'stopped at round 1: over its 2 s budget'}


# The time limit: a run's seconds, shared among its (repository, state) steps.
def test_a_limit_counts_down_on_its_clock_and_keeps_a_tail_back():
    clock = Clock(100.0)
    limit = bench.Limit(1800, clock)
    assert limit.left() == 1800 and limit.for_steps() == 1800 - bench.TAIL_SECONDS
    clock.now += 1790
    assert limit.used() == 1790 and limit.left() == 10 and limit.for_steps() == 0
    clock.now += 60
    assert limit.left() == 0


def test_a_tools_share_is_twice_an_equal_split_never_above_the_budget():
    assert bench.tool_share(60, 12, budget=600) == 10
    assert bench.tool_share(60, 12) == 10
    assert bench.tool_share(6000, 4, budget=600) == 600
    # No time limit: the budget alone, as before.
    assert bench.tool_share(None, 4, budget=600) == 600
    assert bench.tool_share(None, 4) is None
    assert bench.tool_share(60, 0, budget=600) == 600


def test_warm_has_an_untimed_round_and_cold_has_none(monkeypatch, tmp_path):
    monkeypatch.setattr(bench, 'evict_files', lambda paths: 0)
    monkeypatch.setattr(bench, 'runtime_files', lambda exe: [])
    timed_calls(monkeypatch, Clock(), 0.0)
    for state, rounds in (('warm', [0, 1, 2]), ('cold', [1, 2])):
        rows, step = [], {}
        bench.measure_state('fx', state, 2, [(labelled(), 'rg-l')], tmp_ctx(tmp_path), tmp_path,
                            rows.append, step=step)
        assert [r['round'] for r in rows] == rounds
        assert step == dict(rounds=2, completed=2, timed_calls=2, seconds=0.0)


def test_a_step_ends_when_its_share_is_spent_wherever_in_a_round(monkeypatch, tmp_path):
    clock, seen = Clock(), []
    timed_calls(monkeypatch, clock, 4.0, seen)
    rows, step, skipped = [], {}, {}
    work = [(labelled(), 'rg-l'), (labelled(), 'codecite-search'), (labelled(), 'git-grep-l')]
    bench.measure_state('fx', 'warm', 5, work, tmp_ctx(tmp_path), tmp_path, rows.append,
                        skipped=skipped, call_timeout=60, seconds=30, clock=clock, step=step)
    # 4 s a call, three a round: round 0 ends at 12 s, round 1 at 24 s, and round 2's second
    # call would end at 32 s, so it is cut at 30 s and dropped, strict tool or not.
    assert clock.now == 30
    assert [r['round'] for r in rows] == [0, 0, 0, 1, 1, 1, 2]
    assert step == dict(rounds=5, completed=1, timed_calls=4, seconds=30.0, share_seconds=30,
                        stopped='stopped in round 2 of 5: its 30 s share of the time limit '
                                'was spent')
    # No call may run past the step's end: each gets what the step has left, here always
    # under the 60 s call timeout.
    assert [timeout for _cmd, timeout in seen] == [30, 26, 22, 18, 14, 10, 6, 2]
    assert skipped == {}


def test_a_step_with_time_to_spare_runs_to_its_cap(monkeypatch, tmp_path):
    clock = Clock()
    timed_calls(monkeypatch, clock, 1.0)
    step = {}
    bench.measure_state('fx', 'warm', 2, [(labelled(), 'rg-l')], tmp_ctx(tmp_path), tmp_path,
                        lambda r: None, seconds=30, clock=clock, step=step)
    assert step == dict(rounds=2, completed=2, timed_calls=2, seconds=3.0, share_seconds=30)


def test_a_slow_tool_stops_at_its_share_of_the_step_and_a_strict_one_does_not(monkeypatch,
                                                                             tmp_path):
    clock = Clock()
    timed_calls(monkeypatch, clock, {'/opt/semble': 5.0, '/opt/codecite': 5.0, '/opt/rg': 0.0,
                                     '/usr/bin/git': 0.0})
    rows, skipped, step = [], {}, {}
    work = [(labelled(), t) for t in ('semble', 'codecite-search', 'rg-l', 'rg-n', 'git-grep',
                                      'git-grep-l')]
    bench.measure_state('fx', 'warm', 5, work, tmp_ctx(tmp_path), tmp_path, rows.append,
                        skipped=skipped, budget=600, seconds=60, clock=clock, step=step)
    # Six tools share 60 s: a non-strict one may take 2 * 60 / 6 = 20 s. semble, at 5 s a
    # call, is past that after its fifth (round 4) and stops. codecite, as slow, is strict:
    # it never stops on its share, and makes all six calls.
    assert skipped == {'semble (warm)': 'stopped at round 4: over its 20.0 s share of the step'}
    assert len([r for r in rows if r['tool'] == 'semble']) == 5
    assert len([r for r in rows if r['tool'] == 'codecite-search']) == 6
    assert step['completed'] == 5 and 'stopped' not in step and clock.now == 55


def test_the_budget_caps_a_tools_share(monkeypatch, tmp_path):
    clock = Clock()
    timed_calls(monkeypatch, clock, {'/opt/semble': 3.0, '/opt/rg': 0.0})
    rows, skipped = [], {}
    bench.measure_state('fx', 'warm', 4, [(labelled(), 'semble'), (labelled(), 'rg-l')],
                        tmp_ctx(tmp_path), tmp_path, rows.append, skipped=skipped, budget=5,
                        seconds=1000, clock=clock)
    # Twice an equal split would be 1000 s; the budget holds semble to 5.
    assert skipped == {'semble (warm)': 'stopped at round 1: over its 5 s budget'}
    assert len([r for r in rows if r['tool'] == 'rg-l']) == 5


def test_a_hot_step_counts_its_servers_start_and_ends_on_time(monkeypatch, tmp_path):
    clock, starts = Clock(), {}

    class Slow(FakeSession):
        def call_tool(self, name, arguments, timeout=None):
            # A reply takes 4 s; with less than that left the wait gives up at the step's end.
            if timeout is not None and timeout < 4:
                clock.now += timeout
                raise bench.mcp.McpError(f'no reply within {timeout} s')
            clock.now += 4
            return CODECITE_REPLY, 10, 4000.0

    def start(server, ctx, run, repo, timeout=None, start_timeout=None):
        starts[server] = start_timeout
        clock.now += 3
        return Slow(server, {})

    monkeypatch.setattr(bench, 'start_server', start)
    rows, step = [], {}
    bench.measure_state('fx', 'hot', 5, [(labelled(), 'codecite-search')], CTX, tmp_path,
                        rows.append, call_timeout=60, seconds=10, clock=clock, step=step)
    # The start may take what the step has; the call cut off by the step's end is the end of
    # the step, not a failure of codecite's server (which would stop the run).
    assert starts == {'codecite': 10}
    assert clock.now == 10 and [r['round'] for r in rows] == [0]
    assert step['completed'] == 0 and step['timed_calls'] == 0
    assert step['stopped'].startswith('stopped in round 1 of 5')


def test_a_server_still_starting_at_the_steps_end_is_not_a_failure(monkeypatch, tmp_path):
    clock = Clock()

    def start(server, ctx, run, repo, timeout=None, start_timeout=None):
        clock.now += start_timeout
        raise bench.mcp.McpError(f'no reply within {start_timeout} s')

    monkeypatch.setattr(bench, 'start_server', start)
    rows, step, skipped = [], {}, {}
    bench.measure_state('fx', 'hot', 5, [(labelled(), 'codecite-search')], CTX, tmp_path,
                        rows.append, skipped=skipped, seconds=10, clock=clock, step=step)
    assert rows == [] and skipped == {} and clock.now == 10
    assert step['stopped'].startswith('stopped in round 0 of 5')


def test_a_step_limit_shortens_a_servers_start_and_never_lengthens_it(monkeypatch, tmp_path):
    seen = {}
    monkeypatch.setattr(bench.mcp, 'Session', lambda argv, cwd, env, stderr, timeout=600,
                        start_timeout=600: seen.update(mcp=start_timeout))
    monkeypatch.setattr(bench.webserver, 'Session', lambda argv, cwd, env, stderr, timeout=600,
                        start_timeout=120: seen.update(zoekt=start_timeout))
    bench.start_server('codecite', CTX, tmp_path, 'fx', start_timeout=40)
    bench.start_server('zoekt', CTX, tmp_path, 'fx', start_timeout=4000)
    assert seen == dict(mcp=40, zoekt=120)


def limited_run(tmp_path, monkeypatch, repos=('a', 'b')):
    """A run directory with a tree per repository, one question each, and a quiet setup."""
    run, out = tmp_path / 'run', tmp_path / 'out'
    for repo in repos:
        bench.tree_dir(run, repo).mkdir(parents=True)
    data = {'repos': {r: {'source': 'local', 'commit': 'c', 'questions': [q('exact-symbol')]}
                      for r in repos}}
    monkeypatch.setattr(bench, 'versions', lambda programs: {'rg': 'ripgrep 15.1.0'})
    monkeypatch.setattr(bench, 'evict_files', lambda paths, expired=None: 0)
    monkeypatch.setattr(bench, 'runtime_files', lambda exe: [])
    args = dict(out=out, table={'q': {'rule': 'definition', 'answers': ['lib.rs']}},
                load=lambda **kwargs: [])
    return run, out, data, args


def test_a_run_ends_inside_its_time_limit_and_shares_it_among_its_steps(monkeypatch, tmp_path):
    run, out, data, args = limited_run(tmp_path, monkeypatch)
    clock = Clock()
    timed_calls(monkeypatch, clock, 7.0)
    limit = bench.Limit(215, clock)
    rounds = {r: dict(warm=50, cold=50) for r in ('a', 'b')}
    quiet = dict(quiet=True, waited_seconds=30)
    left = bench.measure(run, data, ['a', 'b'], PROGRAMS, rounds, ['warm', 'cold'],
                         tool_names=['rg-l', 'git-grep-l'], quiet=quiet, call_timeout=60,
                         limit=limit, **args)
    # Rounds far past what fits: the limit, not the cap, ends every step, and the run is over
    # with the tail to spare.
    assert left == []
    assert clock.now == 215 - bench.TAIL_SECONDS
    meta = json.loads((out / 'metadata.json').read_text())['repos']
    shares = [meta[r]['steps'][s]['share_seconds'] for r in ('a', 'b') for s in ('warm', 'cold')]
    # 200 s for four steps, split again before each: every step gets 50 s and uses it all.
    assert shares == [50, 50, 50, 50]
    for repo in ('a', 'b'):
        entry = meta[repo]
        assert entry['time_limit'] == 215 and entry['quiet'] == quiet
        assert entry['rounds'] == dict(warm=50, cold=50)
        for state in ('warm', 'cold'):
            step = entry['steps'][state]
            assert step['seconds'] == 50 and step['rounds'] == 50
            assert step['stopped'].startswith(f"stopped in round {step['completed'] + 1} of 50")
        # 7 s a call: seven calls fit in 50 s. Warm spends two on its untimed round; cold has
        # none, so all seven are timed.
        assert entry['steps']['warm']['timed_calls'] == 5
        assert entry['steps']['cold']['timed_calls'] == 7
        rows = [json.loads(line) for line in (out / f'calls-{repo}.jsonl').read_text().split('\n')
                if line]
        assert len([r for r in rows if r['round'] > 0]) == 12


def test_time_a_step_does_not_use_rolls_forward(monkeypatch, tmp_path):
    run, out, data, args = limited_run(tmp_path, monkeypatch)
    clock = Clock()
    timed_calls(monkeypatch, clock, 1.0)
    limit = bench.Limit(415, clock)
    # Repository a has a cap it reaches at once; b has more rounds than fit.
    rounds = dict(a=dict(warm=1, cold=1), b=dict(warm=500, cold=500))
    bench.measure(run, data, ['a', 'b'], PROGRAMS, rounds, ['warm', 'cold'],
                  tool_names=['rg-l'], limit=limit, **args)
    meta = json.loads((out / 'metadata.json').read_text())['repos']
    a, b = meta['a']['steps'], meta['b']['steps']
    # a: 400 s over four steps is 100 s, of which warm uses 2 (rounds 0 and 1); then 398 s
    # over three, of which cold uses 1. b gets what a left: 397 s over two steps, not 100 s.
    assert (a['warm']['share_seconds'], a['warm']['seconds']) == (100, 2)
    assert a['cold']['share_seconds'] == pytest.approx(398 / 3, abs=0.1)
    assert (a['cold']['completed'], a['cold']['seconds']) == (1, 1) and 'stopped' not in a['cold']
    assert b['warm']['share_seconds'] == 198.5 and b['cold']['share_seconds'] == 198.5
    assert clock.now == 415 - bench.TAIL_SECONDS


def test_a_repository_reached_with_no_time_left_keeps_its_results(monkeypatch, tmp_path):
    run, out, data, args = limited_run(tmp_path, monkeypatch)
    clock = Clock()
    timed_calls(monkeypatch, clock, 1.0)
    rounds = {r: dict(warm=1) for r in ('a', 'b')}
    bench.measure(run, data, ['a', 'b'], PROGRAMS, rounds, ['warm'], tool_names=['rg-l'], **args)
    before = (out / 'calls-b.jsonl').read_text()
    assert before
    limit = bench.Limit(60, clock)
    real = bench.resolve_answers

    def slow_answers(questions, tree, left=None):
        clock.now += 50  # something outside the steps that overruns
        return real(questions, tree)

    monkeypatch.setattr(bench, 'resolve_answers', slow_answers)
    left = bench.measure(run, data, ['a', 'b'], PROGRAMS, rounds, ['warm'],
                         tool_names=['rg-l'], limit=limit, **args)
    # a's step had no time either (the tail is kept back), so nothing of it is replaced.
    assert left == ['a (warm)', 'b']
    assert (out / 'calls-b.jsonl').read_text() == before
    meta = json.loads((out / 'metadata.json').read_text())['repos']
    assert 'time_limit' not in meta['a'] and 'time_limit' not in meta['b']


def test_a_step_with_no_timed_call_keeps_that_states_earlier_results(monkeypatch, tmp_path):
    run, out, data, args = limited_run(tmp_path, monkeypatch, repos=('a',))
    clock, logged = Clock(), []
    timed_calls(monkeypatch, clock, 1.0)
    rounds = dict(a=dict(warm=2, cold=2))
    bench.measure(run, data, ['a'], PROGRAMS, rounds, ['warm', 'cold'], tool_names=['rg-l'],
                  **args)

    def rows(state):
        lines = (out / 'calls-a.jsonl').read_text().splitlines()
        return [line for line in lines if json.loads(line)['state'] == state]

    before = json.loads((out / 'metadata.json').read_text())['repos']['a']
    warm_before, cold_before = rows('warm'), rows('cold')
    # Now warm's untimed round 0 alone outlasts its share: its first call takes 100 s of a
    # 50 s step. Cold, after it, has time for its rounds.
    calls = []
    timed_calls(monkeypatch, clock, lambda cmd: calls.append(cmd) or (100.0 if len(calls) == 1
                                                                      else 3.0))
    monkeypatch.setattr(bench, 'log', logged.append)
    left = bench.measure(run, data, ['a'], PROGRAMS, rounds, ['warm', 'cold'],
                         tool_names=['rg-l'], limit=bench.Limit(115, clock), **args)
    assert left == ['a (warm)']
    assert ('a: warm: not measured: its step ended before a timed call; its earlier results '
            'are kept') in logged
    after = json.loads((out / 'metadata.json').read_text())['repos']['a']
    # Warm keeps its rows, its cap and its step record; cold has this run's.
    assert rows('warm') == warm_before and rows('cold') != cold_before
    assert after['steps']['warm'] == before['steps']['warm']
    assert after['rounds'] == dict(warm=2, cold=2)
    assert after['steps']['cold']['share_seconds'] == 50 and after['time_limit'] == 115
    assert [json.loads(line)['ms'] for line in rows('cold')] == [3000.0, 3000.0]


def test_a_state_with_no_time_and_no_other_writes_nothing(monkeypatch, tmp_path):
    run, out, data, args = limited_run(tmp_path, monkeypatch, repos=('a',))
    clock = Clock()
    timed_calls(monkeypatch, clock, 100.0)
    left = bench.measure(run, data, ['a'], PROGRAMS, dict(a=dict(warm=2)), ['warm'],
                         tool_names=['rg-l'], limit=bench.Limit(115, clock), **args)
    assert left == ['a (warm)']
    assert not (out / 'calls-a.jsonl').exists() and not (out / 'metadata.json').exists()


def test_a_cold_calls_timeout_is_what_is_left_after_its_eviction(monkeypatch, tmp_path):
    clock, seen, expiries = Clock(), [], []

    def evict(paths, expired=None):
        expiries.append(expired())
        clock.now += 4  # dropping a large tree from the page cache takes a while

    monkeypatch.setattr(bench, 'evict_files', evict)
    monkeypatch.setattr(bench, 'runtime_files', lambda exe: [])
    timed_calls(monkeypatch, clock, 3.0, seen)
    rows, step = [], {}
    bench.measure_state('fx', 'cold', 5, [(labelled(), 'rg-l')], tmp_ctx(tmp_path), tmp_path,
                        rows.append, call_timeout=60, seconds=10, clock=clock, step=step)
    # The first call may take the 6 s left after its 4 s eviction, not the 10 s there were
    # before it. The second's eviction reaches the step's end, so that call is not made.
    assert seen == [('/opt/rg', 6)]
    assert len(rows) == 1 and step['timed_calls'] == 1
    assert step['stopped'].startswith('stopped in round 2 of 5')
    # The eviction is told when its step's time is up.
    assert expiries == [False, False]


def test_an_eviction_stops_when_its_steps_time_is_up(tmp_path, monkeypatch):
    monkeypatch.setattr(bench, 'EVICT_CHECK', 4)
    paths = []
    for n in range(10):
        paths.append(tmp_path / f'f{n}')
        paths[-1].write_text('')
    asked = []
    assert bench.evict_files(paths) == 10
    assert bench.evict_files(paths, expired=lambda: asked.append(1) or len(asked) == 2) == 8


def test_run_call_makes_no_call_once_the_deadline_has_passed(monkeypatch, tmp_path):
    clock = Clock()
    monkeypatch.setattr(bench.side_run, 'measured', lambda *a: pytest.fail('a call was made'))
    assert bench.run_call(['true'], tmp_path, None, lambda: setattr(clock, 'now', 5.0),
                          timeout=60, deadline=5.0, clock=clock) is None


def test_one_quiet_check_is_kept_on_every_repository_and_no_wait_is_made(monkeypatch, tmp_path):
    run, out, data, args = limited_run(tmp_path, monkeypatch)
    timed_calls(monkeypatch, Clock(), 0.0)
    monkeypatch.setattr(bench.quiet, 'wait_quiet',
                        lambda **kwargs: pytest.fail('measure waits for no quiet machine'))
    record = dict(quiet=True, waited_seconds=30)
    bench.measure(run, data, ['a', 'b'], PROGRAMS, {r: dict(warm=1) for r in ('a', 'b')},
                  ['warm'], tool_names=['rg-l'], quiet=record, **args)
    meta = json.loads((out / 'metadata.json').read_text())['repos']
    assert meta['a']['quiet'] == record and meta['b']['quiet'] == record


def test_a_subset_names_its_tools_on_the_step(monkeypatch, tmp_path):
    run, out, data, args = limited_run(tmp_path, monkeypatch, repos=('a',))
    timed_calls(monkeypatch, Clock(), 0.0)
    bench.measure(run, data, ['a'], PROGRAMS, dict(a=dict(warm=1)), ['warm'],
                  tool_names=['rg-l'], **args)
    meta = json.loads((out / 'metadata.json').read_text())['repos']['a']
    assert meta['steps']['warm'] == dict(tools=['rg-l'], rounds=1, completed=1, timed_calls=1,
                                         seconds=0.0)
    assert 'time_limit' not in meta


# Index reuse: `run` builds only what is missing or no longer fits.
def reuse_fixture(clone, tmp_path, monkeypatch, current=None):
    """A run directory whose tree exists, with fakes for the version lines, the probe and
    `index_repo`; returns what each saw."""
    clone, first = clone
    data = {'repos': {'fx': {'source': 'local', 'commit': first, 'questions': []}}}
    run, out = tmp_path / 'run', tmp_path / 'out'
    out.mkdir()
    built, logged = [], []
    versions = dict(codecite='codecite 0.9', zoekt='zoekt v1', codegraph='1.6.0')
    versions.update(current or {})
    monkeypatch.setattr(bench, 'versions', lambda programs: versions)
    monkeypatch.setattr(bench, 'log', logged.append)

    def index_repo(ctx, names, where, **given):
        built.append((names, Path(where), given))
        return {}

    monkeypatch.setattr(bench.side_run, 'index_repo', index_repo)
    args = dict(out=out, roots=dict(local=tmp_path / 'clones'),
                tool_names=['codecite-search', 'zoekt'])
    return run, out, data, args, built, logged


def make_indexes(run, repo='fx'):
    """A corpus and a zoekt index where the adapters look for them."""
    bench.prepare(run, {'repos': {repo: {}}}, [], index=False)
    ctx = bench.context(run, repo, FULL)
    for tool in ('codecite-search', 'zoekt'):
        for path in map(Path, bench.adapters.ADAPTERS[tool].index_paths(ctx)):
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text('')
    return ctx


def test_run_builds_no_index_that_is_present_and_fits(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    make_indexes(run)
    monkeypatch.setattr(bench, 'probe_codecite', lambda ctx, timeout=None: (0, ''))
    assert bench.ensure_indexes(run, data, ['fx'], FULL, **args) == {'fx': {}}
    assert built == []
    assert 'fx: codecite-search: index reused' in logged and 'fx: zoekt: index reused' in logged
    # An index from before versions were recorded is taken as this version's.
    assert bench.read_index_versions(run) == {'fx': {'zoekt': 'zoekt v1'}}
    assert (run / 'trees' / 'fx' / 'lib.rs').is_file()


def test_an_older_schema_the_binary_still_reads_is_reused(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    make_indexes(run)
    # codecite warns on stderr and answers: exit 0.
    monkeypatch.setattr(bench, 'probe_codecite', lambda ctx, timeout=None: (
        0, 'corpus file x.db has schema version 30, older than 31; it can still be read'))
    bench.ensure_indexes(run, data, ['fx'], FULL, **args)
    assert built == []


@pytest.mark.parametrize('stderr', [
    'error: corpus at /r/fx.db has schema version 40, but this codecite supports up to 31; '
    'upgrade codecite',
    'error: invalid corpus /r/fx.db: schema version 3 is older than 31; re-run codecite index '
    'to upgrade it',
])
def test_run_rebuilds_codecites_index_when_the_binary_cannot_read_its_schema(
        clone, tmp_path, monkeypatch, stderr):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    make_indexes(run)
    monkeypatch.setattr(bench, 'probe_codecite', lambda ctx, timeout=None: (1, stderr))
    assert bench.ensure_indexes(run, data, ['fx'], FULL, index_timeout=600,
                                index_memory=1 << 30, **args) == {'fx': {}}
    # Only codecite's, into the run directory: results/index.json stays prepare's.
    assert built == [(['codecite-search'], run, dict(timeout=600, memory=1 << 30))]
    assert not (out / 'index.json').exists()
    assert any(line.startswith("fx: codecite-search: rebuilding its index: the binary can't "
                               'read its schema: ') and 'schema version' in line
               for line in logged)
    assert 'fx: zoekt: index reused' in logged


def test_a_missing_index_is_rebuilt_and_its_version_recorded(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    monkeypatch.setattr(bench, 'probe_codecite',
                        lambda ctx, timeout=None: pytest.fail('no corpus to probe'))
    bench.ensure_indexes(run, data, ['fx'], FULL, **args)
    assert [names for names, _where, _given in built] == [['zoekt'], ['codecite-search']]
    assert 'fx: zoekt: rebuilding its index: no index' in logged
    assert 'fx: codecite-search: rebuilding its index: no corpus' in logged
    assert bench.read_index_versions(run)['fx']['zoekt'] == 'zoekt v1'


def test_a_tool_whose_version_changed_is_rebuilt(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch,
                                                        current=dict(zoekt='zoekt v2'))
    make_indexes(run)
    bench.record_index_versions(run, 'fx', {'zoekt': 'zoekt v1'})
    monkeypatch.setattr(bench, 'probe_codecite', lambda ctx, timeout=None: (0, ''))
    bench.ensure_indexes(run, data, ['fx'], FULL, **args)
    assert [names for names, _where, _given in built] == [['zoekt']]
    assert ('fx: zoekt: rebuilding its index: built with zoekt v1, the tool is now zoekt v2'
            in logged)
    assert bench.read_index_versions(run)['fx']['zoekt'] == 'zoekt v2'


def test_a_tool_that_cannot_say_its_version_is_not_rebuilt_for_it(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(
        clone, tmp_path, monkeypatch, current=dict(zoekt='zoekt (unknown version)'))
    make_indexes(run)
    bench.record_index_versions(run, 'fx', {'zoekt': 'zoekt v1'})
    monkeypatch.setattr(bench, 'probe_codecite', lambda ctx, timeout=None: (0, ''))
    bench.ensure_indexes(run, data, ['fx'], FULL, **args)
    assert built == [] and bench.read_index_versions(run)['fx']['zoekt'] == 'zoekt v1'


def test_a_corpus_codecite_refuses_as_too_old_is_rebuilt_not_fatal(clone, tmp_path,
                                                                   monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    make_indexes(run)
    stale = ('Error: corpus `fx` was indexed at 2026-11-01T00:00:00Z, more than 30 days ago; '
             're-run codecite index, or allow a stale index')
    monkeypatch.setattr(bench, 'probe_codecite', lambda ctx, timeout=None: (1, stale))
    assert bench.ensure_indexes(run, data, ['fx'], FULL, **args) == {'fx': {}}
    assert [names for names, _where, _given in built] == [['codecite-search']]
    assert any(line.startswith('fx: codecite-search: rebuilding its index: codecite refuses '
                               'it as too old: ') for line in logged)


def test_only_the_error_line_says_the_schema_cannot_be_read(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    make_indexes(run)
    # An older schema the binary still reads only warns; the failure is something else.
    stderr = ('codecite: corpus file fx.db has schema version 30, older than 31; it can still '
              'be read, and re-running codecite index upgrades it\nError: disk I/O error')
    monkeypatch.setattr(bench, 'probe_codecite', lambda ctx, timeout=None: (1, stderr))
    with pytest.raises(bench.BenchError, match='cannot search its corpus: Error: disk I/O'):
        bench.ensure_indexes(run, data, ['fx'], FULL, **args)
    assert built == []


def test_the_probe_waits_no_longer_than_the_time_limit_has_left(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    make_indexes(run)
    clock, timeouts = Clock(), []
    monkeypatch.setattr(bench, 'probe_codecite',
                        lambda ctx, timeout=None: timeouts.append(timeout) or (0, ''))
    bench.ensure_indexes(run, data, ['fx'], FULL, limit=bench.Limit(1000, clock), **args)
    limit = bench.Limit(40, clock)
    clock.now += 15
    bench.ensure_indexes(run, data, ['fx'], FULL, limit=limit, **args)
    assert timeouts == [bench.PROBE_TIMEOUT, 25]
    clock.now += 30
    with pytest.raises(bench.BenchError, match='time limit was spent before its codecite index'):
        bench.ensure_indexes(run, data, ['fx'], FULL, limit=limit, **args)


def test_a_slow_optional_rebuild_cannot_starve_codecites(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    clock = Clock()
    limit = bench.Limit(1000, clock)

    def index_repo(ctx, names, where, **given):
        built.append((names[0], given['timeout']))
        if names[0] == 'codecite-search':
            clock.now += 100
            return {}
        clock.now += given['timeout']  # an optional build that runs until it is killed
        return {names[0]: f"index failed: did not finish in {given['timeout']} s"}

    monkeypatch.setattr(bench.side_run, 'index_repo', index_repo)
    args['tool_names'] = ['zoekt', 'semble', 'codecite-search']
    # No index at all: codecite's is needed, so half of the 500 s for rebuilds is kept for it.
    skips = bench.ensure_indexes(run, data, ['fx'], FULL, index_timeout=600, limit=limit, **args)
    first, second = built[0][0], ({'zoekt', 'semble'} - {built[0][0]}).pop()
    steps = len(bench.index_steps(first, bench.context(run, 'fx', FULL)))
    # The first optional build is killed at the 250 s not kept back, the second is not
    # started, and codecite still has its 250 s and builds.
    assert built == [(first, 250 / steps), ('codecite-search', 250)]
    assert 'rebuilding it failed' in skips['fx'][first]
    assert 'no time left inside the time limit' in skips['fx'][second]
    assert 'codecite-search' not in skips['fx'] and clock.now == 350


def test_a_killed_rebuild_leaves_no_partial_index_for_the_next_run(clone, tmp_path,
                                                                  monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    make_indexes(run)
    ctx = bench.context(run, 'fx', FULL)
    paths = [Path(p) for p in bench.adapters.ADAPTERS['zoekt'].index_paths(ctx)]
    for path in paths:
        path.unlink()
    monkeypatch.setattr(bench, 'probe_codecite', lambda ctx, timeout=None: (0, ''))

    def killed(ctx, names, where, **given):
        built.append(names)
        for path in paths:  # what a build cut off part-way leaves behind
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text('half an index')
        (Path(where) / 'index.json').write_text(json.dumps(
            {'fx': {'zoekt': {'error': 'did not finish in 250 s'}}}))
        return {'zoekt': 'index failed: did not finish in 250 s'}

    monkeypatch.setattr(bench.side_run, 'index_repo', killed)
    skips = bench.ensure_indexes(run, data, ['fx'], FULL, **args)
    assert 'rebuilding it failed' in skips['fx']['zoekt']
    # Nothing of the partial index is left, and no version says it was ever built.
    assert not any(path.exists() for path in paths)
    assert 'zoekt' not in bench.read_index_versions(run).get('fx', {})
    assert bench.index_fit('zoekt', ctx, None, 'zoekt v1') == 'no index'
    # So the next run builds it again instead of reusing half an index.
    monkeypatch.setattr(bench.side_run, 'index_repo',
                        lambda ctx, names, where, **given: built.append(names) or {})
    assert bench.ensure_indexes(run, data, ['fx'], FULL, **args) == {'fx': {}}
    assert built == [['zoekt'], ['zoekt']]
    assert 'fx: zoekt: rebuilding its index: no index' in logged


def test_a_failed_rebuild_on_record_is_not_reused_even_with_files_on_disk(clone, tmp_path,
                                                                         monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    make_indexes(run)  # zoekt's index path exists, and no version is on record for it
    (run / 'index.json').write_text(json.dumps(
        {'fx': {'zoekt': {'error': 'did not finish in 250 s'}}}))
    monkeypatch.setattr(bench, 'probe_codecite', lambda ctx, timeout=None: (0, ''))
    bench.ensure_indexes(run, data, ['fx'], FULL, **args)
    assert [names for names, _where, _given in built] == [['zoekt']]
    assert ('fx: zoekt: rebuilding its index: its last rebuild failed (did not finish in '
            '250 s)') in logged


def test_prepare_clears_the_failures_of_what_it_has_now_built(clone, tmp_path, monkeypatch):
    clone, first = clone
    data = {'repos': {'fx': {'source': 'local', 'commit': first, 'questions': []}}}
    run = tmp_path / 'run'
    run.mkdir()
    (run / 'index.json').write_text(json.dumps({'fx': {
        'zoekt': {'error': 'did not finish in 250 s'}, 'semble': {'error': 'exit 1'}}}))
    monkeypatch.setattr(bench, 'versions', lambda programs: dict(zoekt='zoekt v1'))
    monkeypatch.setattr(bench.side_run, 'index_repo', lambda ctx, names, out, **given: {})
    bench.prepare(run, data, ['fx'], out=tmp_path / 'out', programs=FULL,
                  roots=dict(local=tmp_path / 'clones'), tool_names=['zoekt'])
    assert bench.index_failures(run, 'fx') == {'semble': 'exit 1'}


def test_a_failed_codecite_rebuild_removes_what_it_left_and_stops(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    db = bench.db_path(run, 'fx')

    def killed(ctx, names, where, **given):
        db.parent.mkdir(parents=True, exist_ok=True)
        db.write_text('half a corpus')
        return {'codecite-search': 'index failed: did not finish in 250 s'}

    monkeypatch.setattr(bench.side_run, 'index_repo', killed)
    with pytest.raises(bench.BenchError, match='codecite-search: index failed'):
        bench.ensure_indexes(run, data, ['fx'], FULL,
                             **dict(args, tool_names=['codecite-search']))
    assert not db.exists()


def test_any_other_probe_failure_stops_the_run(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    make_indexes(run)
    monkeypatch.setattr(bench, 'probe_codecite',
                        lambda ctx, timeout=None: (2, 'error: disk I/O error'))
    with pytest.raises(bench.BenchError, match='cannot search its corpus: error: disk I/O'):
        bench.ensure_indexes(run, data, ['fx'], FULL, **args)
    assert built == []


def test_rebuilds_are_held_to_the_time_limit(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    clock = Clock()
    limit = bench.Limit(1000, clock)

    def index_repo(ctx, names, where, **given):
        built.append((names, given))
        clock.now += given['timeout']  # the build runs until it is killed
        return {names[0]: f"index failed: did not finish in {given['timeout']} s"}

    monkeypatch.setattr(bench.side_run, 'index_repo', index_repo)
    args['tool_names'] = ['zoekt', 'semble']
    make_indexes(run)  # codecite's corpus and zoekt's index; then zoekt's is lost
    for path in map(Path, bench.adapters.ADAPTERS['zoekt'].index_paths(
            bench.context(run, 'fx', FULL))):
        path.unlink()
    monkeypatch.setattr(bench, 'probe_codecite', lambda ctx, timeout=None: (0, ''))
    skips = bench.ensure_indexes(run, data, ['fx'], FULL, index_timeout=600, limit=limit,
                                 **args)
    # Rebuilds may take half of the 1000 s left. The first is killed at that (under the 600 s
    # index timeout), and the second finds nothing left, so it is not started.
    steps = len(bench.adapters.ADAPTERS[built[0][0][0]].index_argv(
        bench.context(run, 'fx', FULL)))
    assert len(built) == 1 and built[0][1]['timeout'] == 500 / steps
    assert clock.now <= 500
    first, second = built[0][0][0], ({'zoekt', 'semble'} - {built[0][0][0]}).pop()
    assert 'rebuilding it failed: index failed: did not finish' in skips['fx'][first]
    assert skips['fx'][second] == ('no index, and no time left inside the time limit to build '
                                   'one; run prepare')
    assert f'fx: {second}: skipped: {skips["fx"][second]}' in logged


def test_codecite_with_no_index_and_no_time_stops_the_run(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    clock = Clock()
    limit = bench.Limit(1000, clock)
    clock.now = 999.5
    with pytest.raises(bench.BenchError, match='codecite-search: no corpus, and no time left'):
        bench.ensure_indexes(run, data, ['fx'], FULL, limit=limit,
                             **dict(args, tool_names=['codecite-search']))


def test_a_build_prepare_recorded_as_failed_is_not_tried_again(clone, tmp_path, monkeypatch):
    run, out, data, args, built, logged = reuse_fixture(clone, tmp_path, monkeypatch)
    make_indexes(run)
    (out / 'index.json').write_text(json.dumps(
        {'fx': {'codegraph-query': {'error': 'did not finish in 600 s'}}}))
    monkeypatch.setattr(bench, 'probe_codecite', lambda ctx, timeout=None: (0, ''))
    args['tool_names'] = ['codegraph-query', 'codegraph-explore', 'codecite-def']
    skips = bench.ensure_indexes(run, data, ['fx'], FULL, **args)
    why = 'its last index build failed (did not finish in 600 s); run prepare'
    # The tool that shares the index is skipped with it.
    assert skips == {'fx': {'codegraph-query': why, 'codegraph-explore': why}}
    assert built == []


def test_measure_skips_the_tools_index_reuse_names(monkeypatch, tmp_path):
    run, out, data, args = limited_run(tmp_path, monkeypatch, repos=('a',))
    timed_calls(monkeypatch, Clock(), 0.0)
    monkeypatch.setattr(bench.side_run, 'can_cap', lambda: True)
    out.mkdir()
    # A failure prepare recorded is not read again: index reuse has already decided.
    (out / 'index.json').write_text(json.dumps({'a': {'codecite-search': {'error': 'old'}}}))
    bench.measure(run, data, ['a'], FULL, dict(a=dict(warm=1)), ['warm'],
                  tool_names=['rg-l', 'semble', 'codecite-search'],
                  index_skips={'a': {'semble': 'no index, and no time left'}}, **args)
    meta = json.loads((out / 'metadata.json').read_text())['repos']['a']
    assert meta['skipped'] == {'semble': 'no index, and no time left'}
    rows = [json.loads(line) for line in (out / 'calls-a.jsonl').read_text().splitlines()]
    assert {r['tool'] for r in rows} == {'rg-l', 'codecite-search'}


def test_prepare_records_the_version_that_built_each_index(clone, tmp_path, monkeypatch):
    clone, first = clone
    data = {'repos': {'fx': {'source': 'local', 'commit': first, 'questions': []}}}
    monkeypatch.setattr(bench, 'versions', lambda programs: dict(zoekt='zoekt v1',
                                                                codanna='codanna 2'))
    monkeypatch.setattr(bench.side_run, 'index_repo',
                        lambda ctx, names, out, **given: {'codanna': 'index failed: exit 1'})
    run = tmp_path / 'run'
    bench.prepare(run, data, ['fx'], out=tmp_path / 'out', programs=FULL,
                  roots=dict(local=tmp_path / 'clones'), tool_names=['zoekt', 'codanna'])
    # The failed build records nothing; codecite could not say its version here.
    assert bench.read_index_versions(run) == {'fx': {'zoekt': 'zoekt v1'}}


def test_the_probe_is_one_search_of_the_runs_corpus(monkeypatch, tmp_path):
    seen = {}

    def run(cmd, cwd, env, capture_output, text, timeout):
        seen.update(cmd=cmd, cwd=cwd, data=env['XDG_DATA_HOME'], timeout=timeout)
        return subprocess.CompletedProcess(cmd, 1, '', 'error: schema version 3 is older\n')

    monkeypatch.setattr(bench.subprocess, 'run', run)
    assert bench.probe_codecite(CTX) == (1, 'error: schema version 3 is older')
    assert seen['cmd'][:2] == ['/opt/codecite', 'search'] and 'fx' in seen['cmd']
    assert seen['data'] == '/r/data' and seen['timeout'] == bench.PROBE_TIMEOUT


def test_unparsable_output_is_a_failure(monkeypatch, tmp_path):
    monkeypatch.setattr(bench, 'run_call', lambda cmd, cwd, env, evict, memory=None, timeout=None:
                        fake_call('{not json'))
    ctx = tools.Context(tree=tmp_path, corpus='fx', run=tmp_path, programs=PROGRAMS)
    rows = []
    bench.measure_state('fx', 'warm', 0, [(labelled(), 'semble')], ctx, tmp_path, rows.append)
    assert rows[0]['error'].startswith('unparsable output')


def test_a_miss_is_right_only_with_no_file():
    row = {}
    bench.score(row, labelled('miss', answers=(), rule='none'), 'rg-l', [], set(), None)
    assert row['right'] is True
    bench.score(row, labelled('miss', answers=(), rule='none'), 'semble',
                [tools.Hit('noise.rs')], set(), None)
    assert row['right'] is False and row['files'] == 1


def test_broad_terms_are_resolved_from_the_tree_and_counted(clone, tmp_path):
    clone, _first = clone
    broad = dict(q('broad-term', 'parse_config'), rule='mentions', answers=None,
                 answer_files=1)
    assert bench.resolve_answers([broad], clone) == {'q': {'lib.rs'}}
    with pytest.raises(bench.BenchError, match='labels.json counts 5'):
        bench.resolve_answers([dict(broad, answer_files=5)], clone)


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


def test_repo_questions_need_a_label():
    data = {'repos': {'fx': {'questions': [q('miss', 'zz')]}}}
    with pytest.raises(bench.BenchError, match='run `search-speed label`'):
        bench.repo_questions(data, 'fx', {}, load=None)
    got = bench.repo_questions(data, 'fx', {'q': {'rule': 'none', 'answers': []}}, load=None)
    assert got[0]['rule'] == 'none'


def test_make_tree_reports_a_missing_clone(tmp_path):
    with pytest.raises(bench.BenchError, match='missing; clone it first'):
        bench.make_tree(tmp_path / 'nope', tmp_path / 'run', 'fx', 'f' * 40)


def test_validate_before_prepare_says_so(tmp_path):
    q = dict(id='q', text='a', **{'class': 'miss'})
    data = dict(repos=dict(fx=dict(source='local', questions=[q])))
    with pytest.raises(bench.BenchError, match='run prepare first'):
        bench.validate(tmp_path, data, ['fx'], tmp_path / 'cc', out=tmp_path)


def test_validate_gives_each_check_the_time_the_limit_has_left(clone, tmp_path, monkeypatch):
    clone, first = clone
    data = {'repos': {'fx': {'source': 'local', 'commit': first, 'questions': [
        dict(q('rare-term', 'parse_config'), id='t'), dict(q('miss', 'zz_nowhere'), id='m')]}}}
    run, out = tmp_path / 'run', tmp_path / 'out'
    bench.prepare(run, data, ['fx'], out=out, index=False, roots=dict(local=tmp_path / 'clones'))
    table = bench.labels.derive_all(data, ['fx'], {'fx': bench.tree_dir(run, 'fx')})
    clock, timeouts = Clock(), []
    real = subprocess.run

    def run_git(cmd, **kwargs):
        timeouts.append(kwargs.get('timeout'))
        clock.now += 10  # every check takes 10 s
        return real(cmd, **{**kwargs, 'timeout': None})

    monkeypatch.setattr(bench.subprocess, 'run', run_git)
    limit = bench.Limit(1000, clock)
    assert bench.validate(run, data, ['fx'], tmp_path / 'cc', out=out, table=table,
                          limit=limit) == []
    # Every process validate starts, the label checks' too, may run only as long as is left.
    assert timeouts == [1000 - 10 * n for n in range(len(timeouts))] and len(timeouts) >= 5
    # With too little left, the run stops at the check that finds none, and says where.
    short = bench.Limit(25, clock)
    with pytest.raises(bench.BenchError, match='the 25 s time limit was spent during validate'):
        bench.validate(run, data, ['fx'], tmp_path / 'cc', out=out, table=table, limit=short)
    assert short.left() == 0 and clock.now - short.start == 30


def test_a_validate_check_killed_at_the_limit_stops_the_run(clone, tmp_path, monkeypatch):
    clone, first = clone
    data = {'repos': {'fx': {'source': 'local', 'commit': first,
                             'questions': [dict(q('miss', 'zz_nowhere'), id='m')]}}}
    run, out = tmp_path / 'run', tmp_path / 'out'
    bench.prepare(run, data, ['fx'], out=out, index=False, roots=dict(local=tmp_path / 'clones'))

    def hang(cmd, **kwargs):
        raise subprocess.TimeoutExpired(cmd, kwargs['timeout'])

    monkeypatch.setattr(bench.subprocess, 'run', hang)
    with pytest.raises(bench.BenchError, match='the 60 s time limit was spent during validate'):
        bench.validate(run, data, ['fx'], tmp_path / 'cc', out=out, table={},
                       limit=bench.Limit(60, Clock()))


def test_a_work_tree_cut_off_by_the_limit_is_removed_and_stops_the_run(clone, tmp_path,
                                                                       monkeypatch):
    clone, first = clone
    run = tmp_path / 'run'
    real, timeouts = bench.git, []

    def git(*args, cwd, timeout=None):
        timeouts.append(timeout)
        if args[0] == 'checkout':
            raise subprocess.TimeoutExpired(['git', *args], timeout)
        return real(*args, cwd=cwd, timeout=timeout)

    monkeypatch.setattr(bench, 'git', git)
    left = bench.time_left(bench.Limit(40, Clock()), "making fx's work tree")
    with pytest.raises(bench.BenchError, match='time limit was spent making its work tree'):
        bench.make_tree(clone, run, 'fx', first, left)
    assert timeouts == [40, 40]
    # No half-made tree is left for the next run to trip on.
    assert not bench.tree_dir(run, 'fx').exists()
    monkeypatch.setattr(bench, 'git', real)
    assert (bench.make_tree(clone, run, 'fx', first, left) / 'lib.rs').is_file()


def test_no_work_tree_is_started_with_the_limit_spent(clone, tmp_path):
    clone, first = clone
    clock = Clock()
    limit = bench.Limit(40, clock)
    clock.now = 41
    with pytest.raises(bench.BenchError, match="spent during making fx's work tree"):
        bench.make_tree(clone, tmp_path / 'run', 'fx', first,
                        bench.time_left(limit, "making fx's work tree"))
    assert not bench.tree_dir(tmp_path / 'run', 'fx').exists()


def test_run_call_says_cut_only_to_a_caller_with_a_deadline(monkeypatch, tmp_path):
    monkeypatch.setattr(bench.side_run, 'measured', lambda *a: bench.side_run.Measured(
        0, b'', b'', 1.0, 1.0, 1, False))
    plain = bench.run_call(['true'], tmp_path, None, None, timeout=60)
    assert 'cut' not in plain
    timed = bench.run_call(['true'], tmp_path, None, None, timeout=60, deadline=5.0,
                           clock=Clock())
    assert timed['cut'] is True and set(timed) - set(plain) == {'cut'}


def test_validate_without_codecite_index_says_so(clone, tmp_path):
    clone, first = clone
    data = {'repos': {'fx': {'source': 'history', 'commit': first,
                             'questions': [q('exact-symbol')]}}}
    run = tmp_path / 'run'
    bench.prepare(run, data, ['fx'], out=tmp_path / 'out', index=False,
                  roots=dict(history=tmp_path / 'clones'))
    with pytest.raises(bench.BenchError, match='no codecite index for fx'):
        bench.validate(run, data, ['fx'], tmp_path / 'cc', out=tmp_path / 'out', table={})


def test_check_labels_reports_a_stale_label_and_a_missing_answer(clone, tmp_path):
    clone, first = clone
    data = {'repos': {'fx': {'source': 'local', 'commit': first,
                             'questions': [dict(q('rare-term', 'parse_config'), id='t'),
                                           dict(q('miss', 'zz_nowhere'), id='m')],
                             'natural-language': {'set': 'describe', 'ids': ['d1']}}}}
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


@pytest.mark.parametrize('allow_busy', [False, True])
def test_a_busy_machine_is_not_measured_unless_allowed(monkeypatch, allow_busy):
    record = dict(quiet=False, waited_seconds=10, load_at_start=[9.0, 9.0, 9.0])
    monkeypatch.setattr(bench.quiet, 'wait_quiet', lambda **kwargs: record)
    wait = bench.quiet_waiter(3.0, 180, 10, allow_busy=allow_busy)
    if allow_busy:
        assert wait() is record
    else:
        with pytest.raises(bench.BenchError, match='never went quiet'):
            wait()


def test_committed_natural_questions_resolve_against_their_sets():
    data = bench.load_questions()
    found = {r: bench.natural_questions(e, r) for r, e in data['repos'].items()}
    assert sum(map(len, found.values())) == 5 * 5 + 6
    for questions in found.values():
        for question in questions:
            assert question['keywords'] and question['answers'], question['id']


def test_a_state_whose_tools_are_all_skipped_times_nothing(monkeypatch, tmp_path):
    run, out = tmp_path / 'run', tmp_path / 'out'
    bench.tree_dir(run, 'fx').mkdir(parents=True)
    data = {'repos': {'fx': {'source': 'local', 'commit': 'c', 'questions': [q('exact-symbol')]}}}
    monkeypatch.setattr(bench, 'versions', lambda programs: {})
    monkeypatch.setattr(bench, 'start_server', lambda *args: pytest.fail('no server to start'))
    bench.measure(run, data, ['fx'], PROGRAMS, {'fx': dict(hot=1)}, ['hot'], out=out,
                  tool_names=['zoekt'], table={'q': {'rule': 'definition', 'answers': []}},
                  load=lambda **kwargs: [])
    assert not (out / 'calls-fx.jsonl').read_text().strip()
    meta = json.loads((out / 'metadata.json').read_text())['repos']['fx']
    assert meta['skipped'] == {'zoekt (hot)': 'not installed: zoekt-webserver'}


def test_a_strict_index_failure_stops_measure(monkeypatch, tmp_path):
    run, out = tmp_path / 'run', tmp_path / 'out'
    bench.tree_dir(run, 'fx').mkdir(parents=True)
    out.mkdir()
    (out / 'index.json').write_text(json.dumps({'fx': {'codecite-search': {'error': 'exit 2'}}}))
    data = {'repos': {'fx': {'source': 'local', 'commit': 'c', 'questions': [q('exact-symbol')]}}}
    with pytest.raises(bench.BenchError, match='codecite-search.*index failed: exit 2'):
        bench.measure(run, data, ['fx'], PROGRAMS, {'fx': dict(warm=1)}, ['warm'], out=out,
                      table={'q': {'rule': 'definition', 'answers': []}},
                      load=lambda **kwargs: [])


@pytest.mark.parametrize('state', ['warm', 'cold'])
def test_a_tool_that_cannot_start_is_recorded_unless_strict(monkeypatch, tmp_path, state):
    def call(cmd, cwd, env, evict, memory=None, timeout=None):
        raise PermissionError(13, 'Permission denied', cmd[0])

    monkeypatch.setattr(bench, 'run_call', call)
    monkeypatch.setattr(bench, 'runtime_files', lambda exe: [])
    ctx = tools.Context(tree=tmp_path, corpus='fx', run=tmp_path, programs=PROGRAMS)
    rows = []
    bench.measure_state('fx', state, 1, [(labelled(), 'codanna')], ctx, tmp_path, rows.append)
    assert 'Permission denied' in rows[0]['error'] and rows[0]['ms'] is None
    with pytest.raises(bench.BenchError, match='rg-n .*Permission denied'):
        bench.measure_state('fx', state, 1, [(labelled(), 'rg-n')], ctx, tmp_path, rows.append)


def test_a_missing_runtime_is_recorded_on_the_row(monkeypatch, tmp_path):
    def runtime(exe):
        raise FileNotFoundError(2, 'No such file or directory', exe)

    monkeypatch.setattr(bench, 'runtime_files', runtime)
    ctx = tools.Context(tree=tmp_path, corpus='fx', run=tmp_path, programs=PROGRAMS)
    rows = []
    bench.measure_state('fx', 'cold', 1, [(labelled(), 'codanna')], ctx, tmp_path, rows.append)
    assert 'No such file' in rows[0]['error']


def test_a_hung_non_strict_server_is_retired_after_its_first_failure(monkeypatch, tmp_path):
    calls, closed = [], []

    class Hung(FakeSession):
        def call_tool(self, name, arguments):
            calls.append(name)
            raise bench.mcp.McpError('no reply within 600 s')

    monkeypatch.setattr(bench, 'start_server',
                        lambda server, ctx, run, repo, timeout=None: Hung(server, {}, closed))
    rows, skipped = [], {}
    bench.measure_state('fx', 'hot', 2, [(labelled(), 'codegraph-explore')], CTX, tmp_path,
                        rows.append, skipped=skipped)
    # One failed call, then no more from that server's tool, and the metadata says why.
    assert len(calls) == 1 and closed == ['codegraph']
    assert len(rows) == 1 and 'no reply within 600 s' in rows[0]['error']
    assert set(skipped) == {'codegraph-explore (hot)'}
    assert all(why.startswith('stopped at round 0: codegraph server retired: ') and
               'no reply within 600 s' in why for why in skipped.values())


def test_a_server_that_exits_after_a_good_reply_says_so(monkeypatch, tmp_path):
    class Exits(FakeSession):
        def call_tool(self, name, arguments):
            self.proc.poll = lambda: 3
            self.proc.returncode = 3
            return {'result': {'content': []}}, 10, 1.0

    monkeypatch.setattr(bench, 'start_server',
                        lambda server, ctx, run, repo, timeout=None: Exits(server, {}))
    rows, skipped = [], {}
    bench.measure_state('fx', 'hot', 2, [(labelled(), 'codegraph-explore')], CTX, tmp_path,
                        rows.append, skipped=skipped)
    assert len(rows) == 1 and rows[0].get('error') is None
    assert skipped == {'codegraph-explore (hot)': 'stopped at round 0: codegraph server '
                       'exited 3'}


def test_a_capped_tool_with_no_scope_is_skipped(monkeypatch, tmp_path):
    run, out = tmp_path / 'run', tmp_path / 'out'
    bench.tree_dir(run, 'fx').mkdir(parents=True)
    data = {'repos': {'fx': {'source': 'local', 'commit': 'c', 'questions': [q('exact-symbol')]}}}
    monkeypatch.setattr(bench, 'versions', lambda programs: {})
    monkeypatch.setattr(bench.side_run, 'can_cap', lambda: False)
    monkeypatch.setattr(bench, 'run_call', lambda *args, **kwargs: pytest.fail('probe ran'))
    bench.measure(run, data, ['fx'], PROGRAMS, {'fx': dict(warm=1)}, ['warm'], out=out,
                  tool_names=['probe'], table={'q': {'rule': 'definition', 'answers': []}},
                  load=lambda **kwargs: [])
    meta = json.loads((out / 'metadata.json').read_text())['repos']['fx']
    assert meta['skipped'] == {'probe': 'not run: no systemd user scope to hold its memory cap'}
