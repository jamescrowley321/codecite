"""Questions shaped like real work (#500): labels from history, frozen queries, a metric per
job, failures kept apart."""

import json
import subprocess
from collections import Counter
from pathlib import Path

import pytest
from click.testing import CliRunner
from side_by_side import tools

from search_speed import bench, cli, results, work

PROGRAMS = {'rg': '/opt/rg', 'git': '/usr/bin/git', 'codecite': '/opt/codecite',
            'zoekt': '/opt/zoekt'}
CTX = tools.Context(tree=Path('/w/kc'), corpus='kc', run=Path('/r'), programs=PROGRAMS)
SHA = 'a' * 40


def question(job='feature', text='Add a thing.', answers=('src/A.java',), neutral=()):
    return dict(id='q1', job=job, text=text, source=dict(commit=SHA),
                label=dict(answers=list(answers), neutral=list(neutral), hand=False))


def queries(**changed):
    return {'q1': {'codecite-search': 'thing', 'codecite-def': None, 'rg-l': ['thing'],
                   'git-grep-l': ['thing'], 'zoekt': 'thing', **changed}}


# Labels.
def test_a_feature_label_sets_tests_docs_and_ci_aside():
    got = work.label('feature', [
        'services/src/main/java/A.java', 'services/src/test/java/ATest.java',
        'tests/base/src/test/java/BTest.java', 'docs/guides/a.adoc', '.github/workflows/ci.yml',
        'js/apps/admin-ui/test/a.spec.ts', 'test-framework/core/src/main/java/F.java',
        'testsuite/utils/src/main/java/T.java', 'themes/src/main/resources/a.ftl', 'README.md'])
    assert got['answers'] == ['services/src/main/java/A.java', 'themes/src/main/resources/a.ftl']
    assert len(got['neutral']) == 8


@pytest.mark.parametrize('path', [
    'quarkus/tests/integration/src/main/java/X.java',  # a nested tests/ module
    'js/apps/admin-ui/src/user/User.spec.ts', 'js/apps/admin-ui/src/user/User.test.tsx',
    'js/libs/ui-shared/src/a.test.js', 'operator/src/it/java/OperatorIT.java',
    'test/a.ts', 'src/test/java/ATest.java', 'src/it/java/AIT.java',  # at the root
])
def test_test_code_in_less_usual_places_is_set_aside_too(path):
    assert work.label('feature', [path, 'src/A.java']) == dict(answers=['src/A.java'],
                                                               neutral=[path])


@pytest.mark.parametrize('path', [
    'services/src/main/java/org/keycloak/protocol/AttestationService.java',
    'js/apps/admin-ui/src/context/latest.ts', 'core/src/main/java/Iterator.java',
    'js/apps/admin-ui/src/spec/Schema.ts',
])
def test_source_that_only_looks_like_test_code_stays_an_answer(path):
    assert work.label('question', [path]) == dict(answers=[path], neutral=[])


def test_a_refactor_label_keeps_tests_and_sets_only_docs_aside():
    got = work.label('refactor', ['core/src/main/java/A.java', 'core/src/test/java/ATest.java',
                                  'docs/documentation/upgrading/changes.adoc'])
    assert got == dict(answers=['core/src/main/java/A.java', 'core/src/test/java/ATest.java'],
                       neutral=['docs/documentation/upgrading/changes.adoc'])


def git(repo, *args):
    return subprocess.run(['git', '-C', str(repo), '-c', 'user.name=t', '-c', 'user.email=t@t',
                           *args], check=True, capture_output=True, text=True).stdout.strip()


def test_labels_come_from_the_files_a_later_commit_changed_that_exist_at_the_pin(tmp_path):
    repo = tmp_path / 'repo'
    repo.mkdir()
    git(repo, 'init', '-q')
    for name in ('src/A.java', 'src/B.java', 'docs/a.adoc'):
        (repo / name).parent.mkdir(parents=True, exist_ok=True)
        (repo / name).write_text('one\n')
    git(repo, 'add', '.')
    git(repo, 'commit', '-q', '-m', 'pin')
    pin = git(repo, 'rev-parse', 'HEAD')
    (repo / 'src/A.java').write_text('two\n')
    (repo / 'docs/a.adoc').write_text('two\n')
    (repo / 'src/New.java').write_text('new\n')
    (repo / 'src/B.java').unlink()
    git(repo, 'add', '-A')
    git(repo, 'commit', '-q', '-m', 'work')
    commit = git(repo, 'rev-parse', 'HEAD')
    # The added file is not at the pin; the deleted one is.
    assert work.touched_at_pin(repo, pin, commit) == ['docs/a.adoc', 'src/A.java', 'src/B.java']
    assert work.touched_at_pin(repo, pin[:12], commit) == ['docs/a.adoc', 'src/A.java',
                                                          'src/B.java']
    with pytest.raises(bench.BenchError, match='not after the pin'):
        work.touched_at_pin(repo, commit, pin)
    with pytest.raises(bench.BenchError, match='not after the pin'):
        work.touched_at_pin(repo, pin[:12], pin)
    # A commit or a pin the clone does not hold is its own error, with git's words.
    with pytest.raises(bench.BenchError, match='has no commit ' + 'e' * 40):
        work.touched_at_pin(repo, 'e' * 40, commit)
    # A merge commit lists no files of its own: refused, not labelled empty.
    git(repo, 'checkout', '-q', '-b', 'side', pin)
    (repo / 'src/C.java').write_text('c\n')
    git(repo, 'add', '-A')
    git(repo, 'commit', '-q', '-m', 'side')
    git(repo, 'merge', '-q', '--no-ff', '-m', 'merge', commit)
    with pytest.raises(bench.BenchError, match='merge commit'):
        work.touched_at_pin(repo, pin, git(repo, 'rev-parse', 'HEAD'))
    git(repo, 'commit', '-q', '--allow-empty', '-m', 'empty')
    with pytest.raises(bench.BenchError, match='changed no file'):
        work.touched_at_pin(repo, pin, git(repo, 'rev-parse', 'HEAD'))
    head = git(repo, 'rev-parse', 'HEAD')

    empty = tmp_path / 'empty'
    empty.mkdir()
    git(empty, 'init', '-q')
    nothing = tmp_path / 'nothing.json'
    nothing.write_text(json.dumps(dict(repo='r', commit=pin, questions=[])))
    with pytest.raises(bench.BenchError, match='has no HEAD'):
        work.write_labels(empty, nothing)
    for broken, why in [
            (dict(repo='r', questions=[]), 'no commit'),
            (dict(repo='r', commit=pin), 'no questions'),
            (dict(commit=pin, questions=[]), 'no repo'),
            (dict(repo='r', commit=pin, questions=[dict(id='q9', job='feature')]),
             'q9: no source commit'),
            (dict(repo='r', commit=pin, questions=[dict(id='q9', source=dict(commit=commit))]),
             'q9: job None'),
            (dict(repo='r', commit=pin, questions=[dict(job='feature')]), 'no id')]:
        nothing.write_text(json.dumps(broken))
        with pytest.raises(bench.BenchError, match=why):
            work.write_labels(repo, nothing)

    path = tmp_path / 'questions.json'
    kept = dict(question(), id='q2', label=dict(answers=['x'], neutral=[], hand=True))
    path.write_text(json.dumps(dict(repo='r', commit=pin, questions=[
        dict(id='q1', job='feature', text='t', source=dict(commit=commit[:10])), kept])))
    assert work.write_labels(repo, path) == ['q1']
    assert work.write_labels(repo, path) == []
    written = json.loads(path.read_text())
    assert written['labels_from'] == dict(clone_head=head)
    first, second = written['questions']
    assert first['source']['commit'] == commit
    assert first['label'] == dict(answers=['src/A.java', 'src/B.java'], neutral=['docs/a.adoc'],
                                  hand=False)
    assert second['label'] == dict(answers=['x'], neutral=[], hand=True)
    path.write_text(json.dumps(dict(repo='r', commit=pin, questions=[
        dict(id='q1', job='feature', text='t', source=dict(commit='f' * 40))])))
    with pytest.raises(bench.BenchError, match='has no commit'):
        work.write_labels(repo, path)


# The check.
def test_a_well_formed_set_passes():
    assert work.check(dict(questions=[question()]), queries()) == []


def test_a_question_with_null_text_fails_cleanly():
    failures = work.check(dict(questions=[dict(question(), text=None)]), queries())
    assert failures == ['q1: no text']


@pytest.mark.parametrize('change, why', [
    (dict(job='audit'), 'job'),
    (dict(text=' '), 'no text'),
    (dict(source=dict(commit='abc')), 'full commit id'),
    (dict(label=dict(answers=[], neutral=[], hand=False)), 'no answer file'),
    (dict(label=dict(answers=['x/B.java'], neutral=[])), 'by hand'),
    (dict(label=dict(answers=['x/B.java'], neutral=['x/B.java'], hand=False)), 'both'),
])
def test_a_question_without_its_fields_fails(change, why):
    failures = work.check(dict(questions=[dict(question(), **change)]), queries())
    assert len(failures) == 1 and why in failures[0]


def test_a_missing_or_malformed_query_fails():
    q = dict(questions=[question()])
    assert 'no queries' in work.check(q, {})[0]
    broken = queries()
    del broken['q1']['zoekt']
    assert work.check(q, broken) == ['q1: no zoekt query']
    assert 'not a list' in work.check(q, queries(**{'rg-l': 'thing'}))[0]
    assert 'not text' in work.check(q, queries(**{'codecite-search': None}))[0]
    assert 'not in the set' in work.check(q, dict(queries(), other=queries()['q1']))[0]


def test_a_label_must_name_files_at_the_pin(tmp_path):
    (tmp_path / 'src').mkdir()
    (tmp_path / 'src/A.java').write_text('x')
    assert work.check(dict(questions=[question()]), queries(), tmp_path) == []
    failures = work.check(dict(questions=[question(answers=['src/Gone.java'])]), queries(),
                          tmp_path)
    assert failures == ['q1: src/Gone.java is not a file at the pin']


def test_a_question_may_not_name_its_answer_file():
    answers = ['services/DeviceGrantType.java', 'themes/login/template.ftl']
    leak = question(text='Enforce PKCE in DeviceGrantType when a code is redeemed.',
                    answers=answers)
    assert 'names the answer file' in work.check(dict(questions=[leak]), queries())[0]
    name = question(text='Change template.ftl.', answers=answers)
    assert 'names the answer file' in work.check(dict(questions=[name]), queries())[0]
    # An everyday word that is also a file's stem is no leak, and a refactor names its symbol.
    plain = question(text='Let a theme override the template of the device page.',
                     answers=answers)
    assert work.check(dict(questions=[plain]), queries()) == []
    refactor = question('refactor', 'Delete the class DeviceGrantType.', answers)
    assert work.check(dict(questions=[refactor]), queries()) == []


# Command lines.
def test_each_tool_runs_its_frozen_query():
    assert work.argv('codecite-search', 'feature', 'pkce device', CTX) == [
        '/opt/codecite', 'search', '--limit', '50', '--', 'kc', 'pkce device']
    assert work.argv('codecite-search', 'refactor', 'A', CTX)[2:4] == ['--limit', '50']
    assert work.argv('codecite-def', 'refactor', 'A.b', CTX) == ['/opt/codecite', 'def', '--',
                                                                 'kc', 'A.b']
    assert work.argv('codecite-def', 'question', None, CTX) is None
    assert work.argv('rg-l', 'question', ['-i', 'x'], CTX) == ['/opt/rg', '-l', '--sort',
                                                               'path', '-i', 'x']
    assert work.argv('git-grep-l', 'question', ['-E', 'x|y', '--', '*.java'], CTX) == [
        '/usr/bin/git', 'grep', '-l', '-E', 'x|y', '--', '*.java']
    assert work.argv('zoekt', 'question', 'x lang:java', CTX) == [
        '/opt/zoekt', '-index_dir', '/r/zoekt/kc', '-l', '--', 'x lang:java']
    # A query that opens with zoekt's negation is still a query, not a flag.
    assert work.argv('zoekt', 'question', '-file:test x', CTX)[-2:] == ['--', '-file:test x']


@pytest.mark.parametrize('tool, args, why', [
    ('rg-l', ['-i', '-e', 'a|b', '-t', 'java', '-g', '!**/src/test/**'], None),
    ('rg-l', ['--type=java', 'x'], None),
    ('rg-l', ['--', '-x'], None),
    ('rg-l', ['-c', 'x'], '-c is not an allowed flag'),
    ('rg-l', ['--pre=cat', 'x'], '--pre=cat is not an allowed flag'),
    ('rg-l', ['x', '-e'], '-e has no value'),
    ('git-grep-l', ['-i', '-E', '-e', 'a', '--and', '-e', 'b', '--', '*.java', ':!*/test/*'],
     None),
    ('git-grep-l', ['-O', 'x'], '-O is not an allowed flag'),
    # A pattern may hold dots and slashes; a path may not leave the tree.
    ('rg-l', ['a..b|/x', 'services/src'], None),
    ('rg-l', ['-e', '/x', 'services', 'themes/a..b'], None),
    ('rg-l', ['x', '/etc'], '/etc is a path outside the tree'),
    ('rg-l', ['-e', 'x', '../other'], '../other is a path outside the tree'),
    ('rg-l', ['-e', 'x', 'a/../../b'], 'a/../../b is a path outside the tree'),
    ('rg-l', ['--', 'x', '/'], '/ is a path outside the tree'),
    ('git-grep-l', ['-e', 'x', '--', '*.java', ':!*/src/test/*', ':(glob)**/a..b'], None),
    ('git-grep-l', ['x', '/etc/passwd'], '/etc/passwd is a path outside the tree'),
    ('git-grep-l', ['-e', 'x', '--', '../sibling'], '../sibling is a path outside the tree'),
    # `:!/abs` is git's short magic for "exclude, from the top": inside the tree.
    ('git-grep-l', ['-e', 'x', '--', ':!/abs'], None),
    ('git-grep-l', ['-e', 'x', '--', ':(exclude)/abs'],
     ':(exclude)/abs is a path outside the tree'),
    ('git-grep-l', ['-e', 'x', '--', ':(top)../x'], ':(top)../x is a path outside the tree'),
])
def test_a_grep_query_holds_only_allowed_flags(tool, args, why):
    assert work.refused(tool, args) == why


def fake(monkeypatch, stdout=b'', code=0, stderr=b'', seen=None):
    def run(cmd, **kwargs):
        if seen is not None:
            seen.append(cmd)
        return subprocess.CompletedProcess(cmd, code, stdout, stderr)

    monkeypatch.setattr(work.subprocess, 'run', run)


def test_a_call_returns_its_distinct_files_in_order(monkeypatch):
    fake(monkeypatch, b'b.java\na.java\nb.java\n')
    assert work.call('git-grep-l', 'question', ['x'], CTX) == (['b.java', 'a.java'], 3, 21, None)


@pytest.mark.parametrize('tool, query, code, stderr, error', [
    ('rg-l', ['x('], 2, b'regex parse error', 'exit 2: regex parse error'),
    ('zoekt', 'x', 1, b'bad query', 'exit 1: bad query'),
    ('codecite-def', 'A', 1, b'Error: the corpus is locked',
     'exit 1: Error: the corpus is locked'),
])
def test_a_failed_call_is_a_failure(monkeypatch, tool, query, code, stderr, error):
    fake(monkeypatch, b'', code, stderr)
    assert work.call(tool, 'question', query, CTX) == (None, None, None, error)


def test_a_refused_query_is_a_failed_call_that_never_runs(monkeypatch):
    seen = []
    fake(monkeypatch, seen=seen)
    assert work.call('rg-l', 'question', ['--files'], CTX) == (
        None, None, None, 'query not run: --files is not an allowed flag')
    assert seen == []


def test_a_timeout_is_a_failed_call(monkeypatch):
    def run(cmd, **kwargs):
        raise subprocess.TimeoutExpired(cmd, kwargs['timeout'])

    monkeypatch.setattr(work.subprocess, 'run', run)
    assert work.call('zoekt', 'question', 'x', CTX)[3] == 'timed out after 60 s'


def test_no_definition_is_an_answer_with_no_file(monkeypatch):
    fake(monkeypatch, b'', 1, b'Error: the corpus defines no symbol `A`')
    assert work.call('codecite-def', 'refactor', 'A', CTX) == ([], 0, 0, None)


# Metrics.
def test_the_expected_reciprocal_rank_of_an_unranked_list():
    assert work.expected_rr(5, 0) == 0
    assert work.expected_rr(1, 1) == 1
    assert work.expected_rr(2, 1) == pytest.approx(0.75)
    # Two answers among three: first at place 1 two times in three, else at place 2.
    assert work.expected_rr(3, 2) == pytest.approx(2 / 3 + 1 / 6)
    assert work.expected_rr(3, 3) == 1
    assert work.expected_rr(4000, 1) == pytest.approx(sum(1 / r for r in range(1, 4001)) / 4000)


def test_the_chance_an_unranked_list_has_an_answer_near_the_top():
    assert work.expected_within(4, 1, 5) == 1
    assert work.expected_within(10, 1, 5) == pytest.approx(0.5)
    assert work.expected_within(10, 0, 5) == 0


LABEL = dict(answers=['a', 'b', 'c', 'd'], neutral=['n'])


def test_a_feature_scores_the_share_of_answer_files_in_the_first_ten():
    found = ['x1', 'a', 'x2', 'b', *[f'y{i}' for i in range(6)], 'c']
    got = work.measure('feature', 'zoekt', found, LABEL)
    assert (got['score'], got['rr'], got['near'], got['hits']) == (0.5, 0.5, 1.0, 3)
    assert got['scored'] == 10
    # The denominator is capped at ten.
    many = dict(answers=[f'a{i}' for i in range(13)])
    assert work.measure('feature', 'zoekt', many['answers'], many)['score'] == 1


def test_an_unranked_feature_list_scores_its_expected_share():
    found = ['a', 'b', *[f'y{i}' for i in range(18)]]
    assert work.measure('feature', 'rg-l', found, LABEL)['score'] == pytest.approx(
        2 * 10 / 20 / 4)
    assert work.measure('feature', 'git-grep-l', ['b', 'a', 'x'], LABEL)['score'] == 0.5


@pytest.mark.parametrize('job', ['conformance', 'question'])
def test_a_gap_and_a_question_score_the_reciprocal_rank(job):
    lab = dict(answers=['a'], neutral=[])
    assert work.measure(job, 'codecite-search', ['x', 'y', 'a'], lab)['score'] == 1 / 3
    assert work.measure(job, 'codecite-search', ['x'], lab)['score'] == 0
    assert work.measure(job, 'zoekt', [], lab)['score'] == 0
    assert work.measure(job, 'rg-l', ['a', 'x'], lab)['score'] == pytest.approx(0.75)
    six = work.measure(job, 'zoekt', [f'x{i}' for i in range(5)] + ['a'], lab)
    assert (six['near'], six['rr'], six['scored']) == (0.0, 1 / 6, 6)


@pytest.mark.parametrize('job', ['feature', 'conformance', 'question'])
def test_every_tool_is_scored_on_its_first_ten_files(job):
    lab = dict(answers=['a'], neutral=[])
    late = [f'x{i}' for i in range(10)] + ['a']
    for tool in ('codecite-search', 'zoekt'):
        got = work.measure(job, tool, late, lab)
        assert (got['score'], got['rr'], got['hits'], got['scored']) == (0, 0, 1, 10)
    # An unranked list: the chance the answer is in the first ten, and its place there.
    got = work.measure(job, 'rg-l', late, lab)
    assert got['scored'] == 10
    assert got['rr'] == pytest.approx(sum(1 / r for r in range(1, 11)) / 11)
    assert work.expected_rr(11, 1, top=10) == pytest.approx(got['rr'])
    assert work.expected_rr(3, 2, top=10) == work.expected_rr(3, 2)


def test_a_refactor_is_scored_on_every_file_returned():
    found = [f'x{i}' for i in range(30)] + ['a']
    got = work.measure('refactor', 'zoekt', found, dict(answers=['a'], neutral=[]))
    assert (got['score'], got['scored']) == (1, 31)


def test_a_refactor_scores_recall_over_every_answer_file_whatever_the_order():
    found = ['x', 'd', 'n', 'a', *[f'y{i}' for i in range(20)], 'b']
    got = work.measure('refactor', 'rg-l', found, LABEL)
    assert got['score'] == 0.75 and got['whole'] is False and got['rr'] is None
    # A neutral file is neither right nor wrong.
    assert got['precision'] == pytest.approx(3 / 24)
    whole = work.measure('refactor', 'zoekt', ['a', 'b', 'c', 'd', 'n'], LABEL)
    assert (whole['score'], whole['whole'], whole['precision']) == (1, True, 1)
    assert work.measure('refactor', 'zoekt', [], LABEL)['precision'] is None


def run_with(answers):
    def run(tool, job, query, ctx):
        got = answers.get(tool, ([], 0, 0, None))
        return got if isinstance(got, tuple) else (got, len(got), 10, None)
    return run


def test_a_question_goes_through_every_tool_that_is_asked_it():
    q = question('refactor', 'Remove A.', ['a', 'b'])
    rows = work.score_question(q, queries()['q1'], CTX, run_with({
        'codecite-search': (['a'], 50, 900, None), 'rg-l': ['a', 'b', 'x'],
        'zoekt': (None, None, None, 'exit 1: bad query')}))
    by = {r['tool']: r for r in rows}
    assert list(by) == ['codecite-search', 'rg-l', 'git-grep-l', 'zoekt']  # no def query
    assert (by['codecite-search']['score'], by['codecite-search']['cut']) == (0.5, True)
    assert (by['rg-l']['score'], by['rg-l']['whole'], by['rg-l']['files']) == (1.0, True, 3)
    assert by['rg-l']['scored'] == 3
    assert by['rg-l']['precision'] == pytest.approx(2 / 3, abs=1e-6)
    assert by['git-grep-l']['score'] == 0
    assert by['zoekt'] == dict(id='q1', job='refactor', tool='zoekt', files=None, printed=None,
                               bytes=None, error='exit 1: bad query', score=None, hits=None,
                               rr=None, near=None, precision=None, whole=None, cut=None,
                               scored=None)


# The report.
def rows_for(job, scores):
    """Rows for questions q0.. with {tool: [score or None for failed]}."""
    out = []
    for tool, values in scores.items():
        for i, value in enumerate(values):
            failed = value is None
            out.append(dict(id=f'q{i}', job=job, tool=tool, files=None if failed else 3,
                            bytes=None if failed else 30, error='exit 2: boom' if failed else None,
                            score=value, hits=None, rr=value, near=value, precision=value,
                            whole=None if failed else value == 1, cut=None,
                            scored=None if failed else 3))
    return out


def test_a_failed_call_is_counted_and_left_out_of_the_mean():
    got = work.line(rows_for('question', {'zoekt': [1.0, None, 0.5]}), 'zoekt')
    assert (got['questions'], got['failed'], got['score']) == (3, 1, 0.75)
    assert work.line([], 'zoekt') is None


def test_the_paired_difference_is_over_the_questions_both_answered():
    rows = rows_for('question', {'codecite-search': [1.0] * 6, 'rg-l': [0.25] * 5 + [None],
                                 'zoekt': [1.0, 0.0, 1.0, 0.0, 1.0, 0.0],
                                 'git-grep-l': [0.5, 0.5, None, None, None, None]})
    lower = work.difference(rows, 'codecite-search', 'rg-l')
    assert (lower['questions'], lower['mean'], lower['verdict']) == (5, 0.75, 'higher')
    assert (lower['low'], lower['high']) == (0.75, 0.75)
    assert work.difference(rows, 'codecite-search', 'zoekt')['verdict'] == 'higher'
    assert work.difference(rows, 'zoekt', 'codecite-search')['verdict'] == 'lower'
    assert work.difference(rows, 'codecite-search', 'git-grep-l')['verdict'] == 'too few questions'
    assert work.difference(rows, 'codecite-search', 'codecite-def') is None
    mixed = rows_for('question', {'codecite-search': [1.0, 0.0, 1.0, 0.0, 0.5],
                                  'rg-l': [0.0, 1.0, 0.0, 1.0, 0.5]})
    assert work.difference(mixed, 'codecite-search', 'rg-l')['verdict'] == 'no difference'


def test_the_summary_gives_each_job_its_tables_and_names_every_failure():
    data = dict(questions=[dict(question('question'), id=f'q{i}') for i in range(2)]
                + [dict(question('refactor', answers=['a', 'b']), id='r0')])
    rows = rows_for('question', {'codecite-search': [1.0, 0.5], 'rg-l': [0.25, None]})
    rows += [dict(r, id='r0') for r in rows_for('refactor', {'codecite-search': [0.5],
                                                             'codecite-def': [1.0]})]
    rows[-2]['cut'] = True
    meta = dict(pins=[dict(repo='keycloak', commit=SHA)], versions=dict(rg='ripgrep 15.1.0'))
    text = work.summarize(rows, meta, data)
    assert '3 questions on keycloak at `' + SHA in text
    assert '## Ask a question about the code: reciprocal rank of the first answer file' in text
    assert '| rg -l | 2 | 1 | 0.25 | 25% | 3 | 3 |' in text
    assert '| codecite search | 1 | 0 | 0.50 | 0 | 0.50 | 3 | 1 |' in text
    # codecite search with fewer than ten files to score, by name.
    assert 'fewer than 10 distinct files in its 50 results on 2 of these questions' in text
    assert '- `q0`: 3 files' in text and '- `q1`: 3 files' in text
    assert '| `q1` | `aaaaaaaaaa` | 1 | 0.50 (3) | — | failed | — | — |' in text
    assert '| `r0` | `aaaaaaaaaa` | 2 | 0.50 (3, cut) | 1.00 (3) | — | — | — |' in text
    assert '| codecite search | — | 0.75 (n=2) | 0.50 (n=1) | — |' not in text  # job order
    assert '| codecite search | — | — | 0.50 (n=1) | 0.75 (n=2) |' in text
    assert '| rg -l | — | — | — | 0.25 (n=1) |' in text
    assert '- rg -l, `q1`: exit 2: boom' in text
    assert '## Implement a feature' not in text
    assert work.summarize(rows, meta, data) == text
    assert work.summarize([], meta, data) == ''


def test_a_short_list_says_how_many_results_were_printed():
    q = question('question', answers=['a'])
    [row, *_rest] = work.score_question(q, queries()['q1'], CTX, run_with({
        'codecite-search': (['a', 'b'], 12, 900, None)}))
    head, _blank, line, _end = work.short_lists([row])
    assert 'fewer than 10 distinct files on 1 of these' in head
    assert line == '- `q1`: 2 files from 12 results'


def test_a_summary_is_refused_when_the_questions_have_changed(tmp_path):
    questions = tmp_path / 'questions.json'
    questions.write_text(json.dumps(dict(questions=[dict(question('question'), id='q0')])))
    out = tmp_path / 'work'
    out.mkdir()
    rows = rows_for('question', {'zoekt': [1.0]})
    (out / 'score.jsonl').write_text(results.jsonl(rows))
    meta = dict(pins=[dict(repo='keycloak', commit=SHA)], versions={},
                questions_sha256=work.sha256(questions))
    (out / 'metadata.json').write_text(results.json_text(meta))
    assert work.write_summary(out, questions).read_text().startswith('# search-speed')
    questions.write_text(questions.read_text() + '\n')
    with pytest.raises(bench.BenchError, match='has changed since'):
        work.write_summary(out, questions)


def test_a_run_that_passes_five_minutes_says_so():
    assert work.slow(299.0) is None
    assert 'took 301 s, over the 300 s' in work.slow(301.2)


def fake_tools(monkeypatch, max_results=50):
    """Every tool as a canned process: the corpus list, a cited search hit, or a path."""
    def run(cmd, **kwargs):
        if cmd[1] == 'corpora':
            out = json.dumps(dict(corpora=[dict(corpus='other', max_results=7),
                                           dict(corpus='kc', max_results=max_results)]))
        elif cmd[1] == 'search':
            out = '2 results\nkc@abc123:src/A.java#L1-L2 · x\nkc@abc123:src/B.java#L3 · y\n'
        else:
            out = 'src/B.java\nsrc/A.java\n'
        return subprocess.CompletedProcess(cmd, 0, out.encode(), b'')

    monkeypatch.setattr(work.subprocess, 'run', run)


def test_the_cap_is_read_from_the_corpus_and_a_different_one_is_refused(monkeypatch):
    fake_tools(monkeypatch)
    assert work.corpus_limit(CTX) == 50
    fake_tools(monkeypatch, max_results=20)
    with pytest.raises(bench.BenchError, match='max_results is 20, not 50'):
        work.corpus_limit(CTX)
    monkeypatch.setattr(work.subprocess, 'run', lambda cmd, **kw: subprocess.CompletedProcess(
        cmd, 0, b'{"corpora": []}', b''))
    with pytest.raises(bench.BenchError, match='no corpus kc'):
        work.corpus_limit(CTX)
    monkeypatch.setattr(work.subprocess, 'run', lambda cmd, **kw: subprocess.CompletedProcess(
        cmd, 1, b'', b'boom'))
    with pytest.raises(bench.BenchError, match='boom'):
        work.corpus_limit(CTX)


def test_a_corpus_list_that_hangs_or_is_not_an_object_is_one_error(monkeypatch):
    def hang(cmd, **kwargs):
        raise subprocess.TimeoutExpired(cmd, kwargs['timeout'])

    monkeypatch.setattr(work.subprocess, 'run', hang)
    with pytest.raises(bench.BenchError, match='codecite corpora timed out after 60 s'):
        work.corpus_limit(CTX)
    fake(monkeypatch, b'[]')
    with pytest.raises(bench.BenchError, match='codecite corpora printed no JSON object'):
        work.corpus_limit(CTX)


def test_a_question_file_without_its_fields_is_refused_before_it_is_scored(tmp_path):
    questions = tmp_path / 'questions.json'
    questions.write_text('{"questions": []}')
    with pytest.raises(bench.BenchError, match='questions.json: no repo, commit'):
        work.score(tmp_path, PROGRAMS, tmp_path / 'out', questions)


@pytest.mark.parametrize('text, why', [
    ('[]', 'not a JSON object'), ('null', 'not a JSON object'),
    ('{"repo": "r", "commit": "c", "questions": {"id": "q1"}}', 'questions is not a list'),
    ('{"repo": "r", "commit": "c", "questions": "q1"}', 'questions is not a list'),
])
def test_a_question_file_of_the_wrong_shape_is_refused_by_name(tmp_path, text, why):
    path = tmp_path / 'questions.json'
    path.write_text(text)
    with pytest.raises(bench.BenchError, match=f'questions.json: {why}'):
        work.read(path)


def test_two_scoring_runs_write_the_same_bytes_and_no_time(monkeypatch, tmp_path, capsys):
    run_dir = tmp_path / 'run'
    tree = run_dir / 'trees' / 'kc'
    (tree / 'src').mkdir(parents=True)
    (tree / 'src/A.java').write_text('a')
    questions, frozen = tmp_path / 'questions.json', tmp_path / 'queries.json'
    asked = [dict(question('feature'), id='f1'), dict(question('refactor', 'Remove A.'), id='r1')]
    questions.write_text(json.dumps(dict(repo='kc', commit=SHA, questions=asked)))
    frozen.write_text(json.dumps(dict(queries={
        'f1': queries()['q1'], 'r1': dict(queries()['q1'], **{'codecite-def': 'A'})})))
    monkeypatch.setattr(work, 'QUERIES_SHA256', work.sha256(frozen))
    ready = []
    monkeypatch.setattr(work.bench, 'check_ready', lambda run, data, repo, programs: ready.append(
        (repo, data['repos'][repo]['commit'])))
    monkeypatch.setattr(work.bench, 'versions', lambda programs: dict(rg='ripgrep 15.1.0'))
    fake_tools(monkeypatch)
    clock = iter([0.0, 5.0, 100.0, 500.0, 600.0])
    monkeypatch.setattr(work, 'clock', lambda: next(clock))

    outs = [tmp_path / 'one', tmp_path / 'two']
    for out in outs:
        assert work.score(run_dir, PROGRAMS, out, questions, frozen) == out / 'work/summary.md'
    assert ready == [('kc', SHA)] * 2
    names = ['metadata.json', 'score.jsonl', 'summary.md']
    assert sorted(p.name for p in (outs[0] / 'work').iterdir()) == names
    for name in names:
        assert (outs[0] / 'work' / name).read_bytes() == (outs[1] / 'work' / name).read_bytes()
    meta = json.loads((outs[0] / 'work/metadata.json').read_text())
    assert sorted(meta) == ['max_results', 'pins', 'queries_sha256', 'questions_sha256',
                            'versions']
    assert meta['max_results'] == 50
    rows = results.read_jsonl(outs[0] / 'work/score.jsonl')
    assert [(r['id'], r['tool']) for r in rows] == [
        ('f1', 'codecite-search'), ('f1', 'rg-l'), ('f1', 'git-grep-l'), ('f1', 'zoekt'),
        *[('r1', tool) for tool in results.TOOLS]]
    assert rows[0]['score'] == 1 and rows[1]['score'] == 1
    # The first run took 5 s; the second 400 s, and says so.
    assert capsys.readouterr().err.count('warning: the scoring run took 400 s') == 1

    # A label naming a file that is not in the tree stops the run before any call.
    asked[0]['label']['answers'] = ['src/Gone.java']
    questions.write_text(json.dumps(dict(repo='kc', commit=SHA, questions=asked)))
    with pytest.raises(bench.BenchError, match='src/Gone.java is not a file at the pin'):
        work.score(run_dir, PROGRAMS, tmp_path / 'three', questions, frozen)
    assert not (tmp_path / 'three').exists()


def test_summarize_reports_changed_questions_as_one_line(monkeypatch, tmp_path):
    (tmp_path / 'work').mkdir()
    (tmp_path / 'work/score.jsonl').write_text('{}\n')

    def refuse(out):
        raise bench.BenchError('questions.json has changed since it was scored')

    monkeypatch.setattr(cli.work, 'write_summary', refuse)
    got = CliRunner().invoke(cli.main, ['summarize', '--results', str(tmp_path)])
    assert got.exit_code == 1
    assert got.output == 'Error: questions.json has changed since it was scored\n'
    assert not isinstance(got.exception, bench.BenchError)


# The committed set.
def test_the_committed_set_is_30_well_formed_questions_with_frozen_queries():
    data, queries_ = work.load()
    assert work.check(data, queries_) == []
    assert data['commit'] == bench.load_questions()['repos'][data['repo']]['commit']
    assert len(data['questions']) == 30
    assert Counter(q['job'] for q in data['questions']) == dict(
        feature=10, conformance=8, refactor=6, question=6)
    for q in data['questions']:
        for tool in work.ALLOWED:
            assert work.refused(tool, queries_[q['id']][tool]) is None, (q['id'], tool)


def test_changed_queries_are_refused(tmp_path):
    path = tmp_path / 'queries.json'
    path.write_text(work.QUERIES.read_text() + '\n')
    with pytest.raises(bench.BenchError, match='frozen'):
        work.load(queries=path)


def test_the_committed_results_are_the_committed_set_scored():
    out = bench.RESULTS / 'work'
    rows = results.read_jsonl(out / 'score.jsonl')
    meta = results.read_json(out / 'metadata.json')
    data, queries_ = work.load()
    assert meta['queries_sha256'] == work.QUERIES_SHA256 == work.sha256(work.QUERIES)
    assert meta['max_results'] == work.SEARCH_LIMIT
    assert meta['questions_sha256'] == work.sha256(work.QUESTIONS)
    asked = {(q['id'], tool) for q in data['questions'] for tool in results.TOOLS
             if queries_[q['id']][tool] is not None}
    assert {(r['id'], r['tool']) for r in rows} == asked
    assert (out / 'summary.md').read_text() == work.summarize(rows, meta, data)


# The command.
def test_score_takes_the_work_set(monkeypatch, tmp_path):
    seen = []
    monkeypatch.setattr(cli.bench, 'resolve_tools', lambda binary: PROGRAMS)
    monkeypatch.setattr(cli.work, 'score', lambda run, programs, out: seen.append(
        (run, programs, out)) or out / 'work' / 'summary.md')
    monkeypatch.setattr(cli, 'do_validate', lambda *args: seen.append('lookup'))
    got = CliRunner().invoke(cli.main, ['score', '--set', 'work', '--run-dir', str(tmp_path),
                                        '--results', str(tmp_path / 'out')])
    assert got.exit_code == 0, got.output
    assert seen == [(tmp_path, PROGRAMS, tmp_path / 'out')]
    assert 'work/summary.md' in got.output
