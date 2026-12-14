import subprocess
from pathlib import Path

import pytest

from deltas import labels


def sh(tree, *args):
    return subprocess.run(['git', '-C', str(tree), *args], check=True, capture_output=True,
                          text=True).stdout.strip()


def commit(tree, message):
    sh(tree, 'add', '-A')
    sh(tree, '-c', 'user.name=t', '-c', 'user.email=t@t', 'commit', '-q', '-m', message)
    return sh(tree, 'rev-parse', 'HEAD')


def write(tree, path, text):
    p = Path(tree) / path
    p.parent.mkdir(parents=True, exist_ok=True)
    p.write_text(text)


@pytest.fixture
def repo(tmp_path):
    """pin: two modules; c1 adds a function; c2 touches only docs; c3 moves a module and
    removes a function."""
    tree = tmp_path / 'r'
    tree.mkdir()
    sh(tree, 'init', '-q', '-b', 'main')
    write(tree, 'pkg/alpha.py', 'def parse_header(raw):\n    return raw\n\n\n'
          'def strip_spaces(text):\n    return text.strip()\n')
    write(tree, 'pkg/beta.py', 'from pkg.alpha import parse_header\n\n\n'
          'def handle_request(req):\n    return parse_header(req)\n\n\n'
          'class RequestQueue:\n    pass\n')
    write(tree, 'pkg/gamma.py', 'def compute_digest(blob):\n    return hash(blob)\n')
    pin = commit(tree, 'pin')
    write(tree, 'pkg/alpha.py', (tree / 'pkg/alpha.py').read_text()
          + '\n\ndef render_footer(page):\n    return page\n')
    c1 = commit(tree, 'add render_footer')
    write(tree, 'README.md', 'docs only\n')
    c2 = commit(tree, 'docs')
    sh(tree, 'mv', 'pkg/beta.py', 'pkg/handlers.py')
    write(tree, 'pkg/alpha.py', (tree / 'pkg/alpha.py').read_text().replace(
        'def strip_spaces(text):\n    return text.strip()\n', ''))
    c3 = commit(tree, 'move beta, drop strip_spaces')
    return tree, pin, [c1, c2, c3]


def test_grep_finds_definitions_and_mentions(repo):
    tree, pin, _ = repo
    sh(tree, 'checkout', '-q', '--detach', pin)
    got = labels.grep(tree, ['parse_header', 'handle_request', 'absent_name'])
    assert got['parse_header'] == ({'pkg/alpha.py'}, {'pkg/alpha.py', 'pkg/beta.py'})
    assert got['handle_request'] == ({'pkg/beta.py'}, {'pkg/beta.py'})
    assert got['absent_name'] == (set(), set())
    at_rev = labels.grep(tree, ['parse_header'], rev=pin)
    assert at_rev['parse_header'] == got['parse_header']


def test_classify_kinds():
    before = {'new_name': (set(), set()), 'gone_name': ({'a.py'}, {'a.py', 'b.py'}),
              'moved_name': ({'old.py'}, {'old.py'}), 'kept_name': ({'a.py'}, {'a.py'}),
              'tiny': (set(), set())}
    after = {'new_name': ({'c.py'}, {'c.py', 'd.py'}), 'gone_name': (set(), set()),
             'moved_name': ({'new.py'}, {'new.py'}), 'kept_name': ({'a.py'}, {'a.py'}),
             'tiny': ({'x.py'}, {'x.py'})}
    got = labels.classify(before, after, moves=[('old.py', 'new.py')],
                          exists=lambda p: p != 'a.py')
    assert got['added'] == [dict(symbol='new_name', answers=['c.py'], stale=[])]
    # b.py still exists (it may hold a renamed symbol), so only the deleted a.py is stale.
    assert got['removed'] == [dict(symbol='gone_name', answers=[], stale=['a.py'])]
    assert got['moved'] == [dict(symbol='moved_name', answers=['new.py'], stale=['old.py'])]


def test_classify_skips_a_name_mentioned_before_or_defined_widely():
    before = {'reused_name': (set(), {'doc.py'}), 'common_name': (set(), set())}
    after = {'reused_name': ({'a.py'}, {'a.py'}),
             'common_name': ({'a.py', 'b.py', 'c.py', 'd.py'}, {'a.py'})}
    got = labels.classify(before, after)
    assert got == {'added': [], 'removed': [], 'moved': []}


def test_sample_is_seeded_and_capped():
    found = {'added': [dict(symbol=f'name_{i}', answers=['a'], stale=[]) for i in range(9)],
             'removed': [], 'moved': []}
    one = labels.sample(found, 'seed', per_kind=3)
    assert one == labels.sample(found, 'seed', per_kind=3)
    assert len(one) == 3 and all(q['kind'] == 'added' for q in one)


def test_commit_deltas_step_over_commits_that_raise_nothing(repo):
    tree, pin, (c1, c2, c3) = repo
    before = Path(f'{tree}-before')
    sh(tree, 'worktree', 'add', '-q', '--detach', str(before), pin)
    steps = labels.commit_deltas(tree, before, 'r', pin, c3)
    assert [s['commit'] for s in steps] == [c1, c3]
    assert steps[1]['commits'] == 2  # c2 (docs only) was stepped over
    first = {(q['kind'], q['symbol']) for q in steps[0]['questions']}
    assert first == {('added', 'render_footer')}
    second = {(q['kind'], q['symbol']): q for q in steps[1]['questions']}
    # alpha.py lost strip_spaces but still exists: no stale file.
    assert second[('removed', 'strip_spaces')]['stale'] == []
    assert second[('moved', 'handle_request')]['answers'] == ['pkg/handlers.py']
    assert second[('moved', 'handle_request')]['stale'] == ['pkg/beta.py']
    assert second[('moved', 'RequestQueue')]['stale'] == ['pkg/beta.py']
    assert steps[1]['id'] == 'r/c2'
    assert all(q['id'].startswith('r/c2/') for q in steps[1]['questions'])


def test_apply_edit_each_op(tmp_path):
    write(tmp_path, 'a.py', 'def old_name():\n    pass\n\nold_name()\nold_names = 1\n')
    write(tmp_path, 'A.java', 'class A {\n    void f() {}\n}\n')
    write(tmp_path, 'gone.py', 'x = 1\n')
    write(tmp_path, 'sub/m.py', 'y = 2\n')
    labels.apply_edit(tmp_path, dict(op='rename', old='old_name', new='new_name',
                                     paths=['a.py']))
    assert (tmp_path / 'a.py').read_text() == \
        'def new_name():\n    pass\n\nnew_name()\nold_names = 1\n'
    labels.apply_edit(tmp_path, dict(op='add', path='A.java', text='\n    int g() {}\n',
                                     before_last_brace=True))
    assert (tmp_path / 'A.java').read_text().endswith('void f() {}\n\n    int g() {}\n}\n')
    labels.apply_edit(tmp_path, dict(op='delete', path='gone.py'))
    assert not (tmp_path / 'gone.py').exists()
    labels.apply_edit(tmp_path, dict(op='move', path='sub/m.py', to='sub/moved_m.py'))
    assert (tmp_path / 'sub/moved_m.py').read_text() == 'y = 2\n'
    with pytest.raises(labels.LabelError):
        labels.apply_edit(tmp_path, dict(op='chmod'))


def test_edit_deltas_raise_their_questions(repo):
    tree, _pin, (_c1, _c2, c3) = repo
    steps = labels.edit_deltas(tree, 'r', c3)
    by_op = {s['edit']['op']: s for s in steps}
    assert set(by_op) <= set(labels.EDITS)
    add = by_op['add']
    assert [q['kind'] for q in add['questions']] == ['added']
    assert add['questions'][0]['symbol'] == 'reconcile_ledger_watermark'
    for step in steps:
        assert step['questions'], step['id']
    if 'move' in by_op:
        q = by_op['move']['questions'][0]
        assert q['kind'] == 'moved' and Path(q['answers'][0]).name.startswith('moved_')
    if 'delete' in by_op:
        gone = by_op['delete']['edit']['path']
        assert all(q['kind'] == 'removed' and q['stale'] == [gone]
                   for q in by_op['delete']['questions'])


def test_main_language_needs_a_known_one():
    assert labels.main_language(['a.py', 'b.py', 'c.go']) == 'python'
    with pytest.raises(labels.LabelError):
        labels.main_language(['README.md'])


def test_write_keeps_other_repositories(tmp_path):
    path = tmp_path / 'labels.json'
    labels.write({'a': dict(deltas=[])}, path)
    labels.write({'b': dict(deltas=[])}, path)
    assert set(labels.read(path)) == {'a', 'b'}


def git_tree(tmp_path, files):
    tree = tmp_path / 't'
    tree.mkdir()
    sh(tree, 'init', '-q', '-b', 'main')
    for path, text in files.items():
        write(tree, path, text)
    return tree


def test_choose_edits_skips_dunder_names(tmp_path):
    # `__init__` is long enough to be a rename pick but is never askable, so it has no usage.
    files = {f'pkg/m{i}.py': f'class Widget{i}Store:\n    def __init__(self):\n        pass\n'
             for i in range(4)}
    tree = git_tree(tmp_path, files)
    edits = labels.choose_edits(tree, 'r', sorted(files))
    assert {e['op'] for e in edits} >= {'add', 'rename'}
    assert all(e.get('old') != '__init__' for e in edits)


def test_choose_edits_adds_only_to_java_not_kotlin(tmp_path):
    files = {f'src/K{i}.kt': f'class KotlinThing{i}(val x: Int)\n' for i in range(6)}
    files['src/J.java'] = 'class JavaThing {\n    void f() {}\n}\n'
    tree = git_tree(tmp_path, files)
    edits = labels.choose_edits(tree, 'r', sorted(files))
    add = next(e for e in edits if e['op'] == 'add')
    assert add['path'] == 'src/J.java'


def test_apply_edit_add_needs_a_closing_brace(tmp_path):
    write(tmp_path, 'K.kt', 'class Plain(val x: Int)\n')
    with pytest.raises(labels.LabelError):
        labels.apply_edit(tmp_path, dict(op='add', path='K.kt', text='\n  fun g() = 1\n',
                                         before_last_brace=True))
    assert (tmp_path / 'K.kt').read_text() == 'class Plain(val x: Int)\n'


def test_apply_edit_keeps_bytes_that_are_not_utf8(tmp_path):
    raw = b'# caf\xe9\ndef old_name():\n    pass\n'
    (tmp_path / 'a.py').write_bytes(raw)
    (tmp_path / 'b.py').write_bytes(raw)
    labels.apply_edit(tmp_path, dict(op='add', path='a.py', text='\ndef g():\n    pass\n'))
    assert (tmp_path / 'a.py').read_bytes() == raw + b'\ndef g():\n    pass\n'
    labels.apply_edit(tmp_path, dict(op='rename', old='old_name', new='new_name',
                                     paths=['b.py']))
    assert (tmp_path / 'b.py').read_bytes() == raw.replace(b'old_name', b'new_name')


def test_ensure_commit_fetches_a_commit_the_clone_lacks(tmp_path):
    upstream = git_tree(tmp_path, {'a.py': 'x = 1\n'})
    commit(upstream, 'one')
    clone = tmp_path / 'clone'
    sh(tmp_path, 'clone', '-q', str(upstream), str(clone))
    write(upstream, 'a.py', 'x = 2\n')
    later = commit(upstream, 'two')
    labels.ensure_commit(clone, later)
    assert sh(clone, 'cat-file', '-t', later) == 'commit'
    with pytest.raises(labels.LabelError, match='not in'):
        labels.ensure_commit(clone, '0' * 40)
