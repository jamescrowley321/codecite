"""Paired statistics over questions."""

from search_speed import paired


def rows(tool, times, error=None):
    """One row per (question, round): `times` is {question: [ms per round]}."""
    return [dict(tool=tool, id=qid, ms=ms, error=error)
            for qid, values in times.items() for ms in values]


def test_a_questions_time_is_the_median_of_its_rounds():
    assert paired.per_question(rows('a', {'q1': [1, 2, 30], 'q2': [5]}), 'a') == {
        'q1': 2, 'q2': 5}


def test_a_failed_call_has_no_time_and_is_counted():
    mixed = rows('a', {'q1': [1, 3]}) + rows('a', {'q1': [900], 'q2': [900]}, error='exit 2')
    assert paired.per_question(mixed, 'a') == {'q1': 2}
    line = paired.tool_line(mixed, 'a')
    assert (line['questions'], line['calls'], line['failed'], line['median_ms']) == (1, 2, 2, 2)


def test_a_tool_with_no_call_has_no_line():
    assert paired.tool_line(rows('a', {'q1': [1]}), 'b') is None
    assert paired.difference(rows('a', {'q1': [1]}), 'a', 'b') is None


def questions(offsets):
    return {f'q{i}': [10 + offset] for i, offset in enumerate(offsets)}


def test_the_difference_is_paired_per_question():
    # Question times differ a hundredfold; each pair differs by 1 ms. Pooled medians could
    # say anything, the pairs say 1 ms slower.
    base = {f'q{i}': [10.0 ** i] for i in range(6)}
    ours = {qid: [ms[0] + 1] for qid, ms in base.items()}
    line = paired.difference(rows('a', ours) + rows('b', base), 'a', 'b')
    assert line['questions'] == 6
    assert round(line['median_ms'], 6) == 1
    assert line['verdict'] == 'slower'


def test_an_interval_that_spans_zero_is_no_difference():
    ours = questions([-3, -2, -1, 1, 2, 3, -1, 1])
    line = paired.difference(rows('a', ours) + rows('b', questions([0] * 8)), 'a', 'b')
    assert line['low'] < 0 < line['high']
    assert line['verdict'] == 'no difference'


def test_an_interval_below_zero_is_faster():
    ours = questions([-5, -6, -7, -5, -6, -7])
    line = paired.difference(rows('a', ours) + rows('b', questions([0] * 6)), 'a', 'b')
    assert line['high'] < 0 and line['verdict'] == 'faster'


def test_only_questions_both_tools_answered_are_paired():
    ours = rows('a', {'q1': [1], 'q2': [1]})
    theirs = rows('b', {'q1': [2]}) + rows('b', {'q2': [2]}, error='exit 2')
    line = paired.difference(ours + theirs, 'a', 'b')
    assert (line['questions'], line['failed']) == (1, 1)


def test_too_few_questions_get_no_verdict():
    ours = questions([-5, -6])
    line = paired.difference(rows('a', ours) + rows('b', questions([0, 0])), 'a', 'b')
    assert line['verdict'] == 'too few questions'


def test_no_pairs_is_said():
    both = rows('a', {'q1': [1]}) + rows('b', {'q2': [1]})
    assert paired.difference(both, 'a', 'b')['verdict'] == 'no pairs'


def test_the_same_calls_give_the_same_interval():
    values = [-3.0, 1.5, 0.2, -0.7, 4.0, -2.2, 0.9]
    assert paired.bootstrap(values) == paired.bootstrap(values)
