"""Search intents read out of the agent's Bash commands."""

from replay_searches import shell


def only(command, cwd=''):
    found, _ = shell.searches(command, cwd)
    assert len(found) == 1, found
    return found[0]


def test_grep_recursive_with_path():
    s = only('grep -rn "build_resolved_config" py/src')
    assert s == dict(kind='bash-grep', pattern='build_resolved_config', paths=['py/src'],
                     ignore_case=False, word=False, fixed=False, flavour='bre', globs=[],
                     types=[], recursive=True)


def test_grep_flags_and_include():
    s = only("grep -rniw --include='*.py' -e 'foo\\|bar' .")
    assert s['pattern'] == 'foo\\|bar'
    assert s['ignore_case'] and s['word'] and s['globs'] == ['*.py'] and s['paths'] == ['']


def test_grep_reading_a_pipe_is_a_filter_not_a_search():
    found, _ = shell.searches('cargo test 2>&1 | grep FAILED', '')
    assert found == []


def test_rg_without_a_path_searches_the_cwd():
    s = only('cd /work/project/crates && rg -t rust -i "fn main"')
    assert s['paths'] == ['crates'] and s['types'] == ['rust'] and s['ignore_case']
    assert s['flavour'] == 'rust'


def test_cd_carries_to_the_next_command():
    _, cwd = shell.searches('cd /work/project/py && ls', '')
    assert cwd == 'py'
    s = only('grep -rn token src', cwd)
    assert s['paths'] == ['py/src']


def test_git_grep_and_egrep():
    assert only('git grep -n "a|b" -- py')['paths'] == ['py']
    assert only('egrep -r "a|b" py')['flavour'] == 'ere'
    assert only('git grep -E "x" ')['paths'] == ['']


def test_paths_outside_the_project_are_dropped():
    found, _ = shell.searches('grep -r foo /usr/lib/python3', '')
    assert found == []


def test_find_name():
    s = only("find . -name '*disco*.py' -not -path './node_modules/*'")
    assert s == dict(kind='bash-find', pattern='*disco*.py', paths=[''], ignore_case=False)


def test_several_commands_in_one_call():
    found, _ = shell.searches('grep -rn a py; rg b go && find src -iname "*.tf"', '')
    assert [f['kind'] for f in found] == ['bash-grep', 'bash-grep', 'bash-find']
    assert found[2]['ignore_case']


def test_unparseable_commands_give_nothing():
    assert shell.searches('grep "unterminated', '') == ([], '')
    assert shell.searches('cat <<EOF\ngrep x\nEOF', '')[0] == []


def test_bre_to_ere():
    assert shell.ere('a\\|b\\(c\\)+') == 'a|b(c)\\+'
    assert shell.ere('x{2}') == 'x\\{2\\}'


def test_redirect_targets_are_not_paths():
    for cmd in ('grep -rn foo src 2>&1 | head', 'grep -rn foo src >&2',
                'grep -rn foo src &>/dev/null', 'grep -rn foo src 2>/dev/null'):
        assert only(cmd)['paths'] == ['src'], cmd


def test_grep_records_whether_it_recurses():
    assert only('grep -rn foo src')['recursive'] is True
    assert only('grep -n foo src/a.py src')['recursive'] is False
    assert only('rg foo src')['recursive'] is True
    assert only('git grep foo src')['recursive'] is True
