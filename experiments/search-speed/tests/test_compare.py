"""The quick tier: two codecite binaries interleaved call by call (#460)."""

import json
from pathlib import Path

import pytest

from search_speed import bench, compare


def q(qid, cls='exact-symbol', text='parse_config'):
    return {'id': qid, 'class': cls, 'text': text, 'rule': 'defines', 'answers': ['a.rs']}


# --- the plan -------------------------------------------------------------------------------

def test_default_plan_is_warm_everywhere_and_cold_on_the_small_repositories():
    plan = compare.plan(None, None)
    assert [r for r, s in plan if s == 'warm'] == list(compare.DEFAULT_REPOS)
    assert [r for r, s in plan if s == 'cold'] == [r for r in compare.DEFAULT_REPOS
                                                    if r not in compare.LARGE_REPOS]
    assert 'linux' not in compare.DEFAULT_REPOS


def test_plan_keeps_to_the_repositories_and_states_asked_for():
    assert compare.plan(['keycloak'], ['warm']) == [('keycloak', 'warm')]
    # A large repository is measured cold only when asked for by name.
    assert compare.plan(['keycloak', 'codecite'], ['cold']) == [('keycloak', 'cold'),
                                                                ('codecite', 'cold')]


def test_only_codecite_tools():
    assert compare.TOOLS == ('codecite-search', 'codecite-def')


# --- the order of the two arms --------------------------------------------------------------

def test_arm_order_is_reproducible_and_balanced():
    keys = [('codecite', 'warm', rnd, f'q{i}', 'codecite-search') for rnd in range(4)
            for i in range(50)]
    orders = [compare.arm_order(*k) for k in keys]
    assert orders == [compare.arm_order(*k) for k in keys]
    assert all(sorted(o) == ['base', 'head'] for o in orders)
    first = sum(o[0] == 'base' for o in orders)
    assert 70 < first < 130  # neither binary always goes first


def test_one_call_flips_its_order_from_round_to_round():
    a = compare.arm_order('codecite', 'warm', 1, 'q1', 'codecite-def')
    b = compare.arm_order('codecite', 'warm', 2, 'q1', 'codecite-def')
    assert a == list(reversed(b))


# --- the statistics -------------------------------------------------------------------------

def test_sign_test():
    assert compare.sign_test(10, 0) == pytest.approx(2 / 1024)
    assert compare.sign_test(5, 5) == pytest.approx(1.0)
    assert compare.sign_test(0, 0) == 1.0
    # Large counts stay finite and symmetric.
    assert compare.sign_test(700, 600) == pytest.approx(compare.sign_test(600, 700))
    assert 0 < compare.sign_test(700, 600) < 0.01


def rows(base_ms, head_ms, repo='codecite', state='warm', tool='codecite-search',
         right=(True, True), start_round=1):
    out = []
    for i, (b, h) in enumerate(zip(base_ms, head_ms, strict=True)):
        for arm, ms, ok in (('base', b, right[0]), ('head', h, right[1])):
            out.append(dict(repo=repo, state=state, tool=tool, id=f'q{i % 3}',
                            round=start_round + i // 3, arm=arm, ms=ms, right=ok, error=None))
    return out


def test_summary_pairs_calls_and_calls_a_clear_change():
    data = rows([10.0] * 30, [12.0] * 30)
    [line] = compare.summarize(data)
    assert line['group'] == 'small'
    assert line['base_p50'] == 10.0 and line['head_p50'] == 12.0
    assert line['change'] == pytest.approx(0.2)
    assert (line['faster'], line['slower']) == (0, 30)
    assert line['verdict'] == 'slower'


def test_too_few_pairs_get_no_verdict():
    # Ten pairs can all lean one way by chance: the same binary as both arms once did.
    [line] = compare.summarize(rows([10.0] * 10, [12.0] * 10))
    assert (line['faster'], line['slower']) == (0, 10) and line['p'] < compare.ALPHA
    assert line['verdict'] == 'too few pairs'
    [line] = compare.summarize(rows([10.0] * compare.MIN_PAIRS, [12.0] * compare.MIN_PAIRS))
    assert line['verdict'] == 'slower'
    text = compare.report(rows([10.0] * 10, [12.0] * 10),
                          dict(seconds=1, load=dict(start=[1, 1, 1], end=[1, 1, 1])))
    assert f'Under {compare.MIN_PAIRS} pairs a line gets no verdict' in text
    assert '| too few pairs |' in text
    assert ('**No verdict on 1 line(s): too few pairs.** A line needs 30 matched pairs, and '
            'these have fewer: small warm codecite-search (10).') in text
    assert compare.too_few(rows([10.0] * 30, [12.0] * 30)) == []


def test_a_line_whose_every_head_call_failed_gets_no_verdict_and_is_named():
    data = rows([10.0] * 30, [10.0] * 30)
    for row in data:
        if row['arm'] == 'head':
            row.update(ms=None, right=False, error='exit 101: boom')
    assert [line['verdict'] for line in compare.summarize(data)] == ['no pairs']
    assert compare.too_few(data) == []
    assert compare.no_pairs(data) == ['small warm codecite-search']
    text = compare.report(data, dict(seconds=1))
    assert ('**No verdict on 1 line(s): no call worked with both binaries.** small warm '
            'codecite-search. Each failed call has its error in `calls.jsonl`.') in text
    assert 'more rounds' not in text


def test_summary_calls_noise_unchanged():
    base = [10.0, 11.0] * 15
    head = [11.0, 10.0] * 15
    [line] = compare.summarize(rows(base, head))
    assert line['verdict'] == 'same'


def test_summary_leaves_out_round_zero_and_failed_calls():
    data = rows([10.0] * 3, [99.0] * 3, start_round=0) + rows([10.0] * 30, [10.0] * 30)
    data.append(dict(repo='codecite', state='warm', tool='codecite-search', id='q0', round=9,
                     arm='head', ms=None, right=False, error='boom'))
    [line] = compare.summarize(data)
    assert line['head_p50'] == 10.0
    assert line['pairs'] == 30
    assert line['errors'] == {'base': 0, 'head': 1}


def test_summary_pools_the_small_repositories_and_keeps_large_ones_apart():
    data = (rows([10.0] * 6, [10.0] * 6, repo='codecite')
            + rows([10.0] * 6, [10.0] * 6, repo='identity-model')
            + rows([100.0] * 6, [100.0] * 6, repo='keycloak'))
    groups = [line['group'] for line in compare.summarize(data)]
    assert groups == ['small', 'keycloak']


def test_flips_name_every_call_whose_verdict_changed():
    data = rows([10.0] * 3, [10.0] * 3, right=(True, False))
    flips = compare.flips(data)
    assert {(f['repo'], f['id'], f['tool'], f['state']) for f in flips} == {
        ('codecite', f'q{i}', 'codecite-search', 'warm') for i in range(3)}
    assert all(f['base_right'] == 1.0 and f['head_right'] == 0.0 for f in flips)
    assert compare.flips(rows([10.0] * 3, [10.0] * 3)) == []


def test_report_names_slower_lines_and_flips():
    data = rows([10.0] * 30, [12.0] * 30) + rows([5.0] * 3, [5.0] * 3, tool='codecite-def',
                                                 right=(True, False))
    text = compare.report(data, dict(seconds=61.2, load=dict(start=[1.0, 1.0, 1.0],
                                                             end=[2.0, 2.0, 2.0])))
    assert 'slower' in text and '+20.0%' in text
    assert 'codecite-def' in text and 'right' in text
    assert '61 s' in text


# --- measuring ------------------------------------------------------------------------------

def fake_call(out='a.rs:1:fn parse_config\n', exit=0):
    return dict(ms=1.0, cpu_ms=1.0, rss_kb=1, bytes=len(out),
                exit=exit, timed_out=False, stderr='', stdout=out)


@pytest.fixture
def arms(tmp_path):
    tree = tmp_path / 'trees' / 'codecite'
    tree.mkdir(parents=True)
    (tree / 'a.rs').write_text('fn parse_config() {}\n')
    out = {}
    for name in ('base', 'head'):
        binary = tmp_path / name / 'codecite'
        binary.parent.mkdir()
        binary.write_text('#!/bin/sh\n')
        out[name] = compare.Arm(name, binary, tmp_path / name, {'codecite': str(binary),
                                                                 'rg': 'rg', 'git': 'git'})
    return tree, out


def test_measure_interleaves_both_arms_on_every_call(monkeypatch, arms):
    tree, two = arms
    calls = []

    def call(cmd, cwd, env, evict, timeout=None):
        calls.append((cmd[0], env['XDG_DATA_HOME']))
        return fake_call()

    monkeypatch.setattr(bench, 'run_call', call)
    monkeypatch.setattr(compare, 'parse', lambda tool, out, tree: [compare.Hit('a.rs')])
    emitted = []
    compare.measure_state('codecite', 'warm', 2, [q('q1')], tree, two, emitted.append,
                          answers={'q1': {'a.rs'}})
    # 3 rounds (one untimed) x 2 commands x 2 arms; each binary reads its own data home.
    assert len(calls) == 12
    for arm in two.values():
        mine = [c for c in calls if c[0] == str(arm.binary)]
        assert len(mine) == 6
        assert {env for _b, env in mine} == {str(arm.run / 'data')}
    # Both arms of one call run back to back.
    for first, second in zip(emitted[::2], emitted[1::2], strict=True):
        assert (first['id'], first['tool'], first['round']) == (
            second['id'], second['tool'], second['round'])
        assert {first['arm'], second['arm']} == {'base', 'head'}
    assert all(r['right'] for r in emitted)


def test_cold_calls_evict_the_tree_and_that_arms_own_index_and_binary(monkeypatch, arms):
    tree, two = arms
    for arm in two.values():
        db = arm.run / 'data' / 'codecite' / 'codecite.db'
        db.parent.mkdir(parents=True)
        db.write_text('')
    evicted = []
    monkeypatch.setattr(bench, 'evict_files', lambda paths: evicted.append(set(paths)))

    def call(cmd, cwd, env, evict, timeout=None):
        evict()
        return fake_call()

    monkeypatch.setattr(bench, 'run_call', call)
    rows_ = []
    compare.measure_state('codecite', 'cold', 1, [q('q1')], tree, two, rows_.append,
                          answers={'q1': {'a.rs'}})
    for row, files in zip(rows_, evicted, strict=True):
        arm = two[row['arm']]
        other = two['head' if row['arm'] == 'base' else 'base']
        assert tree / 'a.rs' in files
        assert arm.binary.resolve() in files
        assert arm.run / 'data' / 'codecite' / 'codecite.db' in files
        assert other.run / 'data' / 'codecite' / 'codecite.db' not in files


def test_a_compare_row_has_exactly_its_keys(monkeypatch, arms):
    tree, two = arms
    # The real `run_call`, over a faked process.
    monkeypatch.setattr(bench.side_run, 'measured', lambda cmd, cwd, env, timeout=None:
                        bench.side_run.Measured(0, b'a.rs:1:fn parse_config\n', b'', 1.0, 1.0,
                                                1, False))
    monkeypatch.setattr(compare, 'parse', lambda tool, out, tree: [compare.Hit('a.rs')])
    emitted = []
    compare.measure_state('codecite', 'warm', 1, [q('q1')], tree, two, emitted.append,
                          answers={'q1': {'a.rs'}}, call_timeout=60)
    assert emitted
    for row in emitted:
        assert set(row) == {'repo', 'id', 'class', 'tool', 'state', 'round', 'arm',
                            'ms', 'cpu_ms', 'rss_kb', 'bytes', 'exit', 'right',
                            'answer_at', 'files', 'error'}


def test_a_failed_call_is_recorded_not_raised(monkeypatch, arms):
    tree, two = arms
    monkeypatch.setattr(bench, 'run_call',
                        lambda cmd, *a, **k: fake_call(out='', exit=2)
                        if cmd[0] == str(two['head'].binary) else fake_call())
    monkeypatch.setattr(compare, 'parse', lambda tool, out, tree: [compare.Hit('a.rs')])
    emitted = []
    compare.measure_state('codecite', 'warm', 1, [q('q1')], tree, two, emitted.append,
                          answers={'q1': {'a.rs'}})
    head = [r for r in emitted if r['arm'] == 'head']
    assert head and all(r['error'] and not r['right'] for r in head)
    assert all(r['right'] for r in emitted if r['arm'] == 'base')


def test_the_run_stops_at_its_budget_with_what_it_has(monkeypatch, tmp_path):
    clock = iter([0.0, 0.0, 50.0, 200.0, 200.0, 200.0])
    monkeypatch.setattr(compare.time, 'monotonic', lambda: next(clock))
    done = []
    stopped = compare.run_plan([('a', 'warm'), ('b', 'warm'), ('c', 'warm')],
                               lambda repo, state: done.append(repo), budget=100)
    assert done == ['a', 'b']
    assert stopped == [('c', 'warm')]


def test_write_keeps_calls_metadata_and_report(tmp_path):
    data = rows([10.0] * 3, [10.0] * 3)
    compare.write(tmp_path, data, dict(seconds=1.0, load=dict(start=[0, 0, 0], end=[0, 0, 0])))
    assert len(Path(tmp_path, 'calls.jsonl').read_text().splitlines()) == len(data)
    assert json.loads(Path(tmp_path, 'metadata.json').read_text())['seconds'] == 1.0
    assert 'base' in Path(tmp_path, 'report.md').read_text()


def test_settle_checks_the_tree_is_clean_then_settles_it_as_the_full_run_does(
        monkeypatch, tmp_path):
    settled = []
    monkeypatch.setattr(compare.bench, 'git', lambda *a, cwd: '')
    monkeypatch.setattr(compare.side_run, 'settle', settled.append)
    compare.settle(tmp_path)
    assert settled == [tmp_path]


def test_settle_refuses_a_dirty_tree(monkeypatch, tmp_path):
    monkeypatch.setattr(compare.bench, 'git', lambda *a, cwd: ' M a.rs')
    with pytest.raises(bench.BenchError, match='dirty'):
        compare.settle(tmp_path)


def test_cold_calls_start_from_a_synced_disk(monkeypatch, arms):
    # A page not yet written back can't be evicted, so a binary or index
    # written moments before would stay cached through "cold" calls.
    tree, two = arms
    synced = []
    monkeypatch.setattr(compare.os, 'sync', lambda: synced.append(True))
    monkeypatch.setattr(bench, 'run_call', lambda *a, **k: fake_call())
    compare.measure_state('codecite', 'cold', 1, [q('q1')], tree, two, lambda row: None)
    assert synced == [True]
    synced.clear()
    compare.measure_state('codecite', 'warm', 1, [q('q1')], tree, two, lambda row: None)
    assert synced == []
