"""Unit tests for the argument builders, outcome classification, eviction and preparation."""

import os
import subprocess
import tomllib
from pathlib import Path

import pytest

from cli_vs_rg import bench

CTX = dict(rg='/opt/rg', git='/usr/bin/git', binary='/opt/codecite', codegraph='/opt/codegraph',
           corpus='fx', tree='/w/fx')


def q(cls, text='parse_config'):
    return {'id': 'q', 'text': text, 'class': cls}


# Argument builders.
def test_argv_every_tool():
    question = q('exact-symbol')
    assert bench.argv('rg-n', question, CTX) == ['/opt/rg', '-n', '-w', '-F', '--',
                                                 'parse_config']
    assert bench.argv('rg-l', question, CTX) == ['/opt/rg', '-l', '-w', '-F', '--',
                                                 'parse_config']
    assert bench.argv('git-grep', question, CTX) == ['/usr/bin/git', 'grep', '-n', '-w', '-F',
                                                     '--', 'parse_config']
    assert bench.argv('codecite-search', question, CTX) == ['/opt/codecite', 'search', 'fx',
                                                            'parse_config']
    assert bench.argv('codecite-grep', question, CTX) == ['/opt/codecite', 'grep', 'fx', '-F',
                                                          'parse_config']
    assert bench.argv('codecite-def', question, CTX) == ['/opt/codecite', 'def', 'fx',
                                                         'parse_config']
    assert bench.argv('codegraph-query', question, CTX) == ['/opt/codegraph', 'query',
                                                            'parse_config', '-p', '/w/fx']
    assert bench.argv('codegraph-explore', question, CTX) == ['/opt/codegraph', 'explore',
                                                              'parse_config', '-p', '/w/fx']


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
        'codecite', 'search', {'query': 'parse_config', 'corpus': 'fx'})
    assert bench.hot_request('codecite-grep', question, CTX) == (
        'codecite', 'grep', {'pattern': 'parse_config', 'corpus': 'fx', 'fixed': True})
    assert bench.hot_request('codecite-def', question, CTX) == (
        'codecite', 'definition', {'symbol': 'parse_config', 'corpus': 'fx'})
    assert bench.hot_request('codegraph-explore', question, CTX) == (
        'codegraph', 'codegraph_explore', {'query': 'parse_config', 'projectPath': '/w/fx'})


@pytest.mark.parametrize('tool', ['rg-n', 'rg-l', 'git-grep', 'codegraph-query'])
def test_no_hot_state_without_a_server(tool):
    assert bench.hot_request(tool, q('exact-symbol'), CTX) is None


def test_server_argv():
    assert bench.server_argv('codecite', CTX) == ['/opt/codecite', 'mcp']
    assert bench.server_argv('codegraph', CTX) == ['/opt/codegraph', 'serve', '--mcp', '-p',
                                                   '/w/fx', '--no-watch']


def test_pairs_per_state():
    questions = [q('rare-term', 'x'), q('exact-symbol', 'y')]
    warm = bench.pairs(questions, 'warm')
    assert len(warm) == 2 * len(bench.TOOLS) - 1
    hot = bench.pairs(questions, 'hot')
    assert {t for _q, t in hot} == set(bench.HOT_TOOLS)
    # def has no rare-term call, hot or not.
    assert len(hot) == 2 * len(bench.HOT_TOOLS) - 1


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
                                  'codegraph-explore'])
def test_other_tools_must_exit_0(tool):
    assert bench.call_error(tool, 'miss', 0, '') is None
    assert bench.call_error(tool, 'miss', 1, 'x') is not None


def tool_error(kind):
    return {'result': {'isError': True, 'content': [{'type': 'text', 'text': kind}],
                       'structuredContent': {'error': {'kind': kind, 'message': 'm'}}}}


def test_hot_outcomes():
    assert bench.hot_error('codecite-search', 'miss', {'result': {'content': []}}) is None
    assert bench.hot_error('codecite-def', 'miss', tool_error('no_such_symbol')) is None
    assert bench.hot_error('codecite-def', 'exact-symbol', tool_error('no_such_symbol'))
    assert bench.hot_error('codecite-def', 'miss', tool_error('stale_index'))
    assert bench.hot_error('codecite-grep', 'miss', tool_error('unknown_corpus'))
    assert bench.hot_error('codecite-grep', 'miss', {'error': {'code': -32602}})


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
    assert bench.default_run_dir() == tmp_path / 'cli-vs-rg'
    monkeypatch.setenv('XDG_CACHE_HOME', 'relative')
    assert bench.default_run_dir() == Path.home() / '.cache' / 'cli-vs-rg'
    monkeypatch.delenv('XDG_CACHE_HOME')
    assert bench.default_run_dir() == Path.home() / '.cache' / 'cli-vs-rg'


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
    assert got['ms'] > 0


def test_run_call_evicts_before_the_call(tmp_path):
    seen = []
    bench.run_call(['true'], cwd=tmp_path, env=os.environ, evict=lambda: seen.append(1))
    assert seen == [1]


def test_rounds_for_linux_cold():
    assert bench.rounds_for('linux', 10, 10, 5, 3) == dict(warm=10, hot=10, cold=3)
    assert bench.rounds_for('keycloak', 10, 10, 5, 3) == dict(warm=10, hot=10, cold=5)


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


def test_manifest_is_a_local_source_named_for_the_repo(clone, tmp_path):
    clone, first = clone
    run = tmp_path / 'run'
    tree = bench.make_tree(clone, run, 'fx', first)
    path = bench.write_manifest(run, 'fx', tree, use='adapt')
    assert path == run / 'manifests' / 'fx.toml'
    assert tomllib.loads(path.read_text()) == {'name': 'fx', 'source': [
        {'kind': 'local', 'name': 'fx', 'path': str(tree), 'use': 'adapt'}]}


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
    assert (run / 'manifests' / 'fx.toml').is_file()
    assert not (out / 'index.jsonl').exists()


def test_codegraph_env_one_process_no_dedup():
    env = bench.codegraph_env(Path('/r'))
    assert env['HOME'] == '/r/home'
    assert env['CODEGRAPH_NO_DAEMON'] == '1'
    assert env['CODEGRAPH_EXPLORE_DEDUP'] == '0'


def test_make_tree_refuses_a_half_made_tree(clone, tmp_path):
    clone, first = clone
    run = tmp_path / 'run'
    (run / 'trees' / 'fx').mkdir(parents=True)
    with pytest.raises(bench.BenchError, match='not a finished work tree'):
        bench.make_tree(clone, run, 'fx', first)


def test_make_tree_restores_a_missing_exclude(clone, tmp_path):
    clone, first = clone
    run = tmp_path / 'run'
    tree = bench.make_tree(clone, run, 'fx', first)
    (tree / '.git' / 'info' / 'exclude').write_text('')
    bench.make_tree(clone, run, 'fx', first)
    assert '.codegraph/' in (tree / '.git' / 'info' / 'exclude').read_text().splitlines()


def test_cold_rounds_evict_the_tree_the_db_and_late_codegraph_files(monkeypatch, tmp_path):
    tree = tmp_path / 'tree'
    (tree / '.codegraph').mkdir(parents=True)
    (tree / 'lib.rs').write_text('fn a() {}\n')
    run = tmp_path / 'run'
    db = bench.db_path(run, 'fx')
    db.parent.mkdir(parents=True)
    db.write_text('')
    evicted = []
    monkeypatch.setattr(bench, 'evict_files', lambda paths: evicted.append(set(paths)))
    monkeypatch.setattr(bench, 'runtime_files', lambda exe: [Path(exe)])

    def call(cmd, cwd, env, evict):
        evict()
        # CodeGraph creates its WAL during the first call.
        (tree / '.codegraph' / 'codegraph.db-wal').write_text('')
        return dict(ms=1.0, bytes=0, lines=0, exit=0, stderr='')

    monkeypatch.setattr(bench, 'run_call', call)
    q = dict(id='q', text='a', **{'class': 'exact-symbol'})
    ctx = dict(tree=tree, tools=dict(rg='/bin/rg', git='/bin/git', binary='/bin/cc',
                                     codegraph='/bin/cg'), corpus='fx')
    monkeypatch.setattr(bench, 'argv', lambda tool, q, ctx: ['/bin/rg', q['text']])
    bench.measure_state('fx', 'cold', 1, [(q, 'rg-n')], ctx, run, lambda row: None)
    assert tree / 'lib.rs' in evicted[0] and db in evicted[0] and Path('/bin/rg') in evicted[0]
    assert tree / '.codegraph' / 'codegraph.db-wal' in evicted[1]


def test_hot_sessions_close_when_a_later_server_fails(monkeypatch, tmp_path):
    closed = []

    class Session:
        def __init__(self, argv, cwd, env, stderr):
            if argv[0] == 'codegraph':
                raise bench.mcp.McpError('initialize failed')
            self.argv = argv

        def close(self):
            closed.append(self.argv[0])

    monkeypatch.setattr(bench.mcp, 'Session', Session)
    monkeypatch.setattr(bench, 'server_argv', lambda server, ctx: [server])
    q = dict(id='q', text='a', **{'class': 'exact-symbol'})
    work = [(q, 'codecite-search'), (q, 'codegraph-explore')]
    with pytest.raises(bench.mcp.McpError):
        bench.measure_state('fx', 'hot', 1, work, dict(tree=tmp_path), tmp_path, lambda r: None)
    assert closed == ['codecite']


def test_make_tree_reports_a_missing_clone(tmp_path):
    with pytest.raises(bench.BenchError, match='missing; clone it first'):
        bench.make_tree(tmp_path / 'nope', tmp_path / 'run', 'fx', 'f' * 40)


def test_validate_before_prepare_says_so(tmp_path):
    q = dict(id='q', text='a', **{'class': 'miss'})
    data = dict(repos=dict(fx=dict(source='local', questions=[q])))
    with pytest.raises(bench.BenchError, match='run prepare first'):
        bench.validate(tmp_path, data, ['fx'], tmp_path / 'cc', out=tmp_path)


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
