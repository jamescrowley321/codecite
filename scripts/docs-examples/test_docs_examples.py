import json
import shutil
import subprocess
from pathlib import Path

import click
import pytest

import docs_examples as de


def git(cwd, *args):
    return subprocess.run(
        ['git', *args], cwd=cwd, check=True, capture_output=True, text=True,
        env={'GIT_AUTHOR_NAME': 't', 'GIT_AUTHOR_EMAIL': 't@example.com',
             'GIT_COMMITTER_NAME': 't', 'GIT_COMMITTER_EMAIL': 't@example.com',
             'PATH': '/usr/bin:/bin', 'HOME': str(cwd)},
    ).stdout.strip()


def test_sanitise_rejects_host_paths(tmp_path):
    for text in ('cloned into /home/someone/repos/x', 'see /tmp/scratch/a.db',
                 'kept in ~/.cache/codecite-docs-examples/cache'):
        with pytest.raises(de.LeakError):
            de.sanitise(text, tmp_path / 'run')


def test_sanitise_rewrites_data_dir(tmp_path):
    run = tmp_path / 'run'
    text = f'indexed corpus `linux` into {run}/data/codecite/linux.db\n'
    assert de.sanitise(text, run) == (
        'indexed corpus `linux` into ~/.local/share/codecite/linux.db\n')


def write_examples(path, body):
    path.write_text(body)
    return path


def test_rejects_unknown_corpus(tmp_path):
    path = write_examples(tmp_path / 'examples.toml', '''
[[example]]
name = "search-other"
corpus = "other"
argv = ["search", "other", "x"]
''')
    with pytest.raises(click.ClickException, match='other'):
        de.load_examples(path)


def test_rejects_corpus_argument_that_differs(tmp_path):
    path = write_examples(tmp_path / 'examples.toml', '''
[[example]]
name = "search-sneaky"
corpus = "linux"
argv = ["search", "other", "x"]
''')
    with pytest.raises(click.ClickException, match='other'):
        de.load_examples(path)


def test_parse_markers():
    doc = '\n'.join([
        '# Title',                     # 1
        '',                            # 2
        '<!-- example: one -->',       # 3
        '```console',                  # 4
        '$ codecite search linux x',   # 5
        'hit',                         # 6
        '```',                         # 7
        'prose',                       # 8
        '<!-- example: two -->',       # 9
        '```text',                     # 10
        'only line',                   # 11
        '```',                         # 12
        '',
    ])
    assert de.parse_markers(doc) == [
        ('one', '$ codecite search linux x\nhit', 3),
        ('two', 'only line', 9),
    ]


def test_parse_markers_needs_a_fence():
    with pytest.raises(ValueError, match='line 1'):
        de.parse_markers('<!-- example: one -->\nprose\n')


def outputs_with(tmp_path, **texts):
    out = tmp_path / 'output'
    out.mkdir()
    for name, text in texts.items():
        (out / f'{name}.txt').write_text(text + '\n')
    return out


def test_check_reports_drift(tmp_path):
    out = outputs_with(tmp_path, one='$ codecite search linux x\nnew hit')
    doc = tmp_path / 'usage.md'
    doc.write_text('<!-- example: one -->\n```console\n$ codecite search linux x\nold hit\n```\n')
    problems = de.check_docs([doc], out)
    assert len(problems) == 1
    assert 'usage.md' in problems[0] and 'one' in problems[0]
    assert '-old hit' in problems[0] and '+new hit' in problems[0]


def test_check_passes_when_equal(tmp_path):
    out = outputs_with(tmp_path, one='a\nb')
    doc = tmp_path / 'usage.md'
    doc.write_text('<!-- example: one -->\n```text\na\nb\n```\n')
    assert de.check_docs([doc], out) == []


def test_check_unknown_example(tmp_path):
    out = outputs_with(tmp_path, one='a')
    doc = tmp_path / 'usage.md'
    doc.write_text('<!-- example: missing -->\n```text\na\n```\n')
    problems = de.check_docs([doc], out)
    assert len(problems) == 1
    assert 'missing' in problems[0] and 'usage.md' in problems[0]


def test_linux_checkout_must_be_at_pin(tmp_path):
    repo = tmp_path / 'linux'
    repo.mkdir()
    git(repo, 'init', '-q')
    (repo / 'Makefile').write_text('all:\n')
    git(repo, 'add', 'Makefile')
    git(repo, 'commit', '-q', '-m', 'init')
    head = git(repo, 'rev-parse', 'HEAD')

    wrong = '0' * 40
    with pytest.raises(click.ClickException) as raised:
        de.check_linux(repo, wrong)
    assert wrong in raised.value.message and head in raised.value.message

    de.check_linux(repo, head)

    (repo / 'stray.c').write_text('int x;\n')
    with pytest.raises(click.ClickException, match='clean'):
        de.check_linux(repo, head)


def test_binary_is_built_first(tmp_path, monkeypatch):
    calls = []

    def fake_run(argv, **kwargs):
        calls.append(list(argv))
        return subprocess.CompletedProcess(argv, 0, stdout='', stderr='')

    class FakePopen:
        def __init__(self, argv, **kwargs):
            calls.append(list(argv))
            self.returncode = 0

        def wait(self, timeout=None):
            return 0

    monkeypatch.setattr(de.subprocess, 'run', fake_run)
    monkeypatch.setattr(de.subprocess, 'Popen', FakePopen)
    for helper in ('check_linux', 'prepare_ripgrep', 'prepare_codecite', 'prepare_shop'):
        monkeypatch.setattr(de, helper, lambda *a, **k: None)
    monkeypatch.setattr(de, 'ripgrep_scip', lambda *a, **k: (tmp_path / 'x.scip', 'a' * 64))

    de.build_all(tmp_path / 'run', tmp_path / 'linux')

    assert calls[0][:3] == ['cargo', 'build', '--release']
    assert '--locked' in calls[0]
    index_calls = [i for i, argv in enumerate(calls) if 'index' in argv]
    assert index_calls and min(index_calls) > 0


def test_build_stops_when_the_binary_fails_to_build(tmp_path, monkeypatch):
    calls = []

    def fake_run(argv, **kwargs):
        calls.append(list(argv))
        raise subprocess.CalledProcessError(101, argv)

    monkeypatch.setattr(de.subprocess, 'run', fake_run)
    monkeypatch.setattr(de.subprocess, 'Popen', lambda *a, **k: pytest.fail('indexed'))
    with pytest.raises(click.ClickException):
        de.build_all(tmp_path / 'run', tmp_path / 'linux')
    assert len(calls) == 1


def test_cut_lines():
    assert de.cut('a\nb\nc\nd', 2) == 'a\nb\n…'
    assert de.cut('a\nb', 2) == 'a\nb'
    assert de.cut('a\nb', None) == 'a\nb'


def test_first_citation():
    out = ('3 results · indexed 2026-12-03T00:00:00Z\n'
           'linux@7d0a66e4bb90:fs/read_write.c#L552-L578 · function vfs_read · ssize_t x\n')
    assert de.first_citation(out) == 'linux@7d0a66e4bb90:fs/read_write.c#L552-L578'


def test_shown_command_quotes_like_the_docs():
    assert de.shown('codecite', ['search', 'codecite', 'detect license file']) == (
        '$ codecite search codecite "detect license file"')
    assert de.shown('codecite', ['grep', 'linux', r'SYSCALL_DEFINE\d\(preadv2']) == (
        r"$ codecite grep linux 'SYSCALL_DEFINE\d\(preadv2'")
    assert de.shown('codecite', ['read', 'linux', 'linux@abc:fs/a.c#L1-L2']) == (
        "$ codecite read linux 'linux@abc:fs/a.c#L1-L2'")


def test_site_json_drift_is_reported(tmp_path):
    out = outputs_with(tmp_path, one='a')
    (out / 'numbers.json').write_text('{"linux_chunks": 1}\n')
    site = tmp_path / 'examples.json'
    site.write_text(json.dumps({'examples': {'one': 'b'}, 'numbers': {'linux_chunks': 1}}))
    problems = de.check_site(site, out)
    assert problems and 'examples.json' in problems[0]
    site.write_text(json.dumps({'examples': {'one': 'a'}, 'numbers': {'linux_chunks': 1}}))
    assert de.check_site(site, out) == []


def test_find_tool_keeps_a_proxy_symlink(tmp_path, monkeypatch):
    # rustup's proxies pick the tool by the name they run as, so a resolved
    # symlink would run rustup itself.
    target = tmp_path / 'rustup'
    target.write_text('#!/bin/sh\n')
    target.chmod(0o755)
    (tmp_path / 'rust-analyzer').symlink_to(target)
    monkeypatch.setattr(de.sysconfig, 'get_path', lambda _: str(tmp_path))
    assert de.find_tool('rust-analyzer') == str(tmp_path / 'rust-analyzer')


def test_sanitise_rejects_a_custom_run_dir_and_home(monkeypatch):
    # Outside every LEAKS prefix, so only host_paths can catch them.
    run = Path('/srv/alice/run')
    with pytest.raises(de.LeakError, match='/srv/alice'):
        de.sanitise(f'log at {run}/index/linux.err', run)
    monkeypatch.setattr(de.Path, 'home', lambda: Path('/srv/alice'))
    with pytest.raises(de.LeakError):
        de.sanitise('cloned into /srv/alice/src/x', run)


def test_sanitise_catches_a_path_ending_a_sentence():
    with pytest.raises(de.LeakError):
        de.sanitise('kernel at /linux.', Path('/srv/run'), extra=[Path('/linux')])


def test_sanitise_ignores_a_home_holding_none_of_the_run(monkeypatch):
    monkeypatch.setattr(de.Path, 'home', lambda: Path('/root'))
    text = 'init_mkdir("/root", 0700);'
    assert de.sanitise(text, Path('/srv/run'), extra=[Path('/srv/linux')]) == text


def test_parse_markers_tab_indented_fence_does_not_close():
    doc = '<!-- example: one -->\n```console\n$ x\n\t```\n```\n'
    assert de.parse_markers(doc) == [('one', '$ x\n\t```', 1)]


def test_sanitise_rejects_extra_paths_and_macos_paths(tmp_path):
    run = tmp_path / 'run'
    with pytest.raises(de.LeakError):
        de.sanitise('kernel at /opt/kernels/linux/fs', run, extra=[Path('/opt/kernels/linux')])
    for text in ('cloned into /Users/someone/x', 'see /private/var/folders/a'):
        with pytest.raises(de.LeakError):
            de.sanitise(text, run)


def test_env_drops_ripgrep_config(tmp_path, monkeypatch):
    monkeypatch.setenv('RIPGREP_CONFIG_PATH', '/somewhere/rgrc')
    assert 'RIPGREP_CONFIG_PATH' not in de.env_for(tmp_path)


def test_scip_cache_is_named_by_pin(tmp_path):
    assert de.scip_path(tmp_path, 'abc123') != de.scip_path(tmp_path, 'def456')


def test_clone_at_fetches_a_moved_pin(tmp_path):
    origin = tmp_path / 'origin'
    origin.mkdir()
    git(origin, 'init', '-q')
    (origin / 'a').write_text('1\n')
    git(origin, 'add', 'a')
    git(origin, 'commit', '-q', '-m', 'one')
    first = git(origin, 'rev-parse', 'HEAD')
    dest = tmp_path / 'clone'
    de.clone_at(str(origin), dest, first)
    (origin / 'a').write_text('2\n')
    git(origin, 'commit', '-q', '-am', 'two')
    second = git(origin, 'rev-parse', 'HEAD')
    de.clone_at(str(origin), dest, second)
    assert git(dest, 'rev-parse', 'HEAD') == second


def test_clone_at_unknown_pin_is_a_clean_error(tmp_path):
    origin = tmp_path / 'origin'
    origin.mkdir()
    git(origin, 'init', '-q')
    (origin / 'a').write_text('1\n')
    git(origin, 'add', 'a')
    git(origin, 'commit', '-q', '-m', 'one')
    with pytest.raises(click.ClickException, match='f' * 40):
        de.clone_at(str(origin), tmp_path / 'clone', 'f' * 40)


def test_checkout_errors_name_the_checkout_not_linux(tmp_path):
    with pytest.raises(click.ClickException) as raised:
        de.check_checkout(tmp_path / 'ripgrep', 'a' * 40)
    assert 'Linux' not in raised.value.message


@pytest.mark.parametrize('entry, match', [
    ('name = "x"\ncorpus = "linux"', 'argv'),
    ('name = "x"\ncorpus = "linux"\nargv = []', 'argv'),
    ('name = "x"\ncorpus = "linux"\nargv = ["graph", "callers"]', 'argv'),
    ('name = "x"\ncorpus = "linux"\nargv = ["search", "linux", "y"]\nmax_lines = 0', 'max_lines'),
    ('name = "x"\ncorpus = "linux"\nargv = ["search", "linux", "y"]\nmax_lines = "3"', 'max_lines'),
])
def test_rejects_malformed_entries(tmp_path, entry, match):
    path = write_examples(tmp_path / 'examples.toml', f'[[example]]\n{entry}\n')
    with pytest.raises(click.ClickException, match=match):
        de.load_examples(path)


def test_from_entry_needs_a_citation_slot(tmp_path):
    path = write_examples(tmp_path / 'examples.toml', '''
[[example]]
name = "a"
corpus = "linux"
argv = ["search", "linux", "y"]

[[example]]
name = "b"
corpus = "linux"
argv = ["read", "linux", "nothing-here"]
from = "a:first_citation"
''')
    with pytest.raises(click.ClickException, match='citation'):
        de.load_examples(path)


def test_parse_markers_accepts_indented_or_spaced_closing_fence():
    doc = '<!-- example: one -->\n```console\n$ x\n  ```  \nafter\n'
    assert de.parse_markers(doc) == [('one', '$ x', 1)]


def test_manifest_escapes_strings(tmp_path):
    import tomllib
    odd = tmp_path / 'we"ird\\path'
    parsed = tomllib.loads(de.manifest('linux', odd))
    assert parsed['source'][0]['path'] == str(odd)


def test_sanitise_root_home_is_not_a_leak(tmp_path, monkeypatch):
    monkeypatch.setattr(de.Path, 'home', lambda: Path('/'))
    assert de.sanitise('fs/read_write.c#L1', tmp_path / 'run') == 'fs/read_write.c#L1'


def test_sanitise_unset_home_is_not_an_error(tmp_path, monkeypatch):
    def no_home():
        raise RuntimeError('no home')
    monkeypatch.setattr(de.Path, 'home', no_home)
    assert de.sanitise('fs/x.c', tmp_path / 'run') == 'fs/x.c'


def test_sanitise_matches_extra_paths_at_boundaries_only(tmp_path):
    run = tmp_path / 'run'
    text = 'linux@7d0a66e4bb90:include/linux/fs.h#L1'
    assert de.sanitise(text, run, extra=[Path('/linux')]) == text
    with pytest.raises(de.LeakError):
        de.sanitise('kernel at /linux/fs/read_write.c', run, extra=[Path('/linux')])


def test_manifest_keeps_non_bmp_characters(tmp_path):
    import tomllib
    odd = tmp_path / 'emoji-\U0001F600'
    parsed = tomllib.loads(de.manifest('linux', odd))
    assert parsed['source'][0]['path'] == str(odd)


def test_parse_markers_code_indented_fence_does_not_close():
    doc = '<!-- example: one -->\n```console\n$ x\n    ```\n```\n'
    assert de.parse_markers(doc) == [('one', '$ x\n    ```', 1)]


def test_sanitise_root_home_with_default_run_dir_allows_quoted_root(monkeypatch):
    monkeypatch.setattr(de.Path, 'home', lambda: Path('/root'))
    text = 'init_mkdir("/root", 0700);'
    assert de.sanitise(text, Path('/root/.cache/x')) == text
    with pytest.raises(de.LeakError):
        de.sanitise('cloned into /root/src/linux', Path('/root/.cache/x'))


def test_manifest_rejects_control_characters(tmp_path):
    with pytest.raises(click.ClickException, match='control'):
        de.manifest('linux', tmp_path / 'a\x7fb')


@pytest.mark.parametrize('argv, corpus', [
    (['search', 'linux', 'x'], 'linux'), (['graph', 'callers', 'ripgrep', 'f'], 'ripgrep'),
    (['cite', 'check', 'shop', 'notes.md'], 'shop'), (['cite', 'shop', 'x'], 'shop'),
    (['codegraph', 'callers', 'f'], 'keycloak'), (['graph', 'callers'], None)])
def test_the_corpus_a_command_names(argv, corpus):
    assert de.named_corpus(argv) == corpus


def test_the_demo_repository_commits_the_same_every_build(tmp_path):
    notes = []
    for name in ('a', 'b'):
        (tmp_path / name).mkdir()
        de.prepare_shop(tmp_path / name)
        shop = tmp_path / name / 'shop'
        assert git(shop, 'status', '--porcelain') == ''
        notes.append((shop / 'notes.md').read_text())
    assert notes[0] == notes[1] and git(shop, 'rev-parse', '--short=12', 'HEAD') in notes[0]


def test_an_example_must_end_with_its_exit_code(tmp_path, monkeypatch):
    monkeypatch.setattr(de, 'BINARY', Path(shutil.which('false')))
    ex = de.Example('x', 'linux', ['def', 'linux', 'x'])
    with pytest.raises(click.ClickException, match=r'x failed \(1\)'):
        de.run_example(ex, tmp_path, tmp_path, tmp_path, {})
    ok = de.Example('x', 'linux', ['def', 'linux', 'x'], exit=1)
    assert de.run_example(ok, tmp_path, tmp_path, tmp_path, {})[1] == ''
