"""The labels: definition patterns per language, derivation with git grep, and scoring."""

import json
import os
import subprocess

import pytest

from search_speed import labels

ROOT = labels.EXPERIMENT


@pytest.mark.parametrize('path, line, symbol', [
    ('a.go', 'func NewTransport(base http.RoundTripper) *Transport {', 'NewTransport'),
    ('a.go', 'func (s *Server) Run(ctx context.Context) error {', 'Run'),
    ('a.go', 'type PodSpec struct {', 'PodSpec'),
    ('a.go', '\tPodSpec struct {', 'PodSpec'),
    ('a.py', 'async def get_sync_status(request):', 'get_sync_status'),
    ('a.py', 'class CacheEntry(BaseModel):', 'CacheEntry'),
    ('a.py', 'ProviderType = Literal["oidc", "saml"]', 'ProviderType'),
    ('a.rs', 'pub(crate) fn resolve_doc(path: &str) -> Doc {', 'resolve_doc'),
    ('a.rs', 'pub enum ManifestError {', 'ManifestError'),
    ('a.java', 'public class TokenEndpoint {', 'TokenEndpoint'),
    ('a.java', '    public String getName() {', 'getName'),
    ('a.java', '    String getName();', 'getName'),
    ('a.java', '    @Override public final List<String> getName(int x) {', 'getName'),
    ('a.c', 'ssize_t vfs_read(struct file *file, char __user *buf, size_t count)', 'vfs_read'),
    ('a.c', 'static int probe(struct platform_device *pdev)', 'probe'),
    ('a.h', 'struct task_struct {', 'task_struct'),
    ('a.ts', 'export function runParseStep(input: string) {', 'runParseStep'),
    ('a.mjs', 'export const lensManifest = loadLenses();', 'lensManifest'),
    ('a.ts', '  async selectRuns(filter: Filter): Promise<Run[]> {', 'selectRuns'),
    ('a.tsx', 'export type ProviderType = "oidc" | "saml";', 'ProviderType'),
])
def test_a_definition_line_defines(path, line, symbol):
    assert labels.defines(path, line, symbol)


@pytest.mark.parametrize('path, line, symbol', [
    ('a.go', '\treturn NewTransport(base)', 'NewTransport'),
    ('a.py', 'from app.telemetry import shutdown_telemetry', 'shutdown_telemetry'),
    ('a.py', '    status = get_sync_status(request)', 'get_sync_status'),
    ('a.rs', 'use crate::manifest::ManifestError;', 'ManifestError'),
    ('a.java', '        return user.getName();', 'getName'),
    ('a.java', '        String name = getName();', 'getName'),
    ('a.java', '        new TokenEndpoint(session);', 'TokenEndpoint'),
    ('a.c', '\tret = vfs_read(file, buf, count, pos);', 'vfs_read'),
    ('a.h', 'ssize_t vfs_read(struct file *, char __user *, size_t, loff_t *);', 'vfs_read'),
    ('a.ts', '  const result = runParseStep(input);', 'runParseStep'),
    ('a.md', '## runParseStep', 'runParseStep'),
])
def test_a_use_is_not_a_definition(path, line, symbol):
    assert not labels.defines(path, line, symbol)


def git(*args, cwd):
    env = dict(os.environ, GIT_AUTHOR_NAME='t', GIT_AUTHOR_EMAIL='t@t', GIT_COMMITTER_NAME='t',
               GIT_COMMITTER_EMAIL='t@t')
    return subprocess.run(['git', *args], cwd=cwd, env=env, check=True, capture_output=True,
                          text=True).stdout.strip()


@pytest.fixture
def repo(tmp_path):
    root = tmp_path / 'fx'
    root.mkdir()
    git('init', '-q', cwd=root)
    (root / 'lib.rs').write_text('pub fn parse_config() {}\npub struct Config;\n')
    (root / 'main.rs').write_text('fn main() { parse_config(); }\nfn parse_config() {}\n')
    (root / 'README.md').write_text('parse_config reads the config\n')
    git('add', '.', cwd=root)
    git('commit', '-q', '-m', 'one', cwd=root)
    commit = git('rev-parse', 'HEAD', cwd=root)
    (root / 'lib.rs').write_text('changed after the pin\n')
    git('commit', '-q', '-am', 'two', cwd=root)
    return root, commit


def test_derive_reads_the_pinned_commit_not_the_checkout(repo):
    root, commit = repo
    assert not labels.at_pin(root, commit)
    question = {'id': 'x', 'text': 'parse_config', 'class': 'ambiguous-symbol'}
    label = labels.derive(root, commit, question, {})
    assert label == dict(rule='definition', answers=['lib.rs', 'main.rs'],
                         source='definition pattern')
    assert labels.check(question, label) is None


def test_derive_every_rule(repo):
    root, commit = repo
    frozen = {'e': ['src/frozen.rs']}
    exact = labels.derive(root, commit, {'id': 'e', 'text': 'Config', 'class': 'exact-symbol'},
                          frozen)
    assert exact['answers'] == ['lib.rs', 'src/frozen.rs']
    assert exact['source'] == 'definition pattern and fts-tuning'
    rare = labels.derive(root, commit, {'id': 'r', 'text': 'parse_config',
                                        'class': 'rare-term'})
    assert rare == dict(rule='mentions', files=3, answers=['README.md', 'lib.rs', 'main.rs'],
                        source='git grep -l -w -F')
    assert labels.derive(root, commit, {'id': 'm', 'text': 'zz', 'class': 'miss'})['rule'] == \
        'none'


def test_a_broad_term_keeps_only_its_count(repo, monkeypatch):
    root, commit = repo
    monkeypatch.setattr(labels, 'LIST_AT_MOST', 2)
    broad = labels.derive(root, commit, {'id': 'b', 'text': 'parse_config',
                                         'class': 'broad-term'})
    assert broad['files'] == 3 and 'answers' not in broad


def test_worktree_and_objects_agree_at_the_pin(repo):
    root, _commit = repo
    head = git('rev-parse', 'HEAD', cwd=root)
    assert labels.at_pin(root, head)
    assert labels.mention_files(root, head, 'changed', worktree=True) == \
        labels.mention_files(root, head, 'changed') == ['lib.rs']


@pytest.mark.parametrize('cls, label, why', [
    ('exact-symbol', {'answers': []}, 'no file defines it'),
    ('ambiguous-symbol', {'answers': ['a']}, 'defined in 1 file(s), not 2 or more'),
    ('broad-term', {'files': 0}, 'no file holds it'),
    ('miss', {'answers': ['a']}, '1 file(s) hold it'),
])
def test_check_refuses_an_unscorable_label(cls, label, why):
    assert labels.check({'class': cls}, label) == why


def test_write_replaces_only_the_named_repos(tmp_path):
    path = tmp_path / 'labels.json'
    labels.write({'a': {'repo': 'x', 'rule': 'none'}, 'b': {'repo': 'y', 'rule': 'none'}},
                 ['x', 'y'], path)
    labels.write({'c': {'repo': 'x', 'rule': 'none'}}, ['x'], path)
    assert sorted(json.loads(path.read_text())) == ['b', 'c']


def test_differences_name_what_changed():
    committed = {'a': {'rule': 'definition', 'answers': ['x.rs']}}
    derived = {'a': {'rule': 'definition', 'answers': ['y.rs']}, 'b': {'rule': 'none'}}
    lines = labels.differences(committed, derived)
    assert any(line.startswith('a: committed answers') for line in lines)
    assert any('b: not in labels.json' in line for line in lines)
    assert labels.differences(derived, derived) == []


def test_judge():
    assert labels.judge(['a', 'b'], 'definition', {'b'}) == (True, 2)
    files = [f'f{i}' for i in range(11)]
    assert labels.judge(files, 'mentions', {'f10'}) == (False, None)
    assert labels.judge([], 'none', set()) == (True, None)
    assert labels.judge(['a'], 'none', set()) == (False, None)


def test_the_committed_labels_cover_every_one_token_question():
    data = json.loads((ROOT / 'questions.json').read_text())
    committed = labels.read()
    ids = {q['id'] for e in data['repos'].values() for q in e['questions']}
    assert set(committed) == ids
    for qid, label in committed.items():
        assert labels.check(label, label) is None, qid
