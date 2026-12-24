"""Paired statistics: the sample is the question, never the call (#496).

Each tool's time for a question is the median of its timed rounds. Two tools are compared on
the questions both answered, question by question, and the comparison is the median of those
differences with a bootstrap interval over the questions.
"""

import random
import statistics

# Resamples behind each interval, and the seed they are drawn with: the same calls always
# give the same interval.
RESAMPLES = 10_000
BOOTSTRAP_SEED = 496
# Below this many questions no verdict is given: an interval over two or three is no evidence.
MIN_QUESTIONS = 5


def per_question(rows, tool):
    """{question id: its median ms over the calls that answered} for one tool. A question
    whose every call failed has no time and is left out."""
    times = {}
    for row in rows:
        if row['tool'] == tool and not row.get('error') and row.get('ms') is not None:
            times.setdefault(row['id'], []).append(row['ms'])
    return {qid: statistics.median(ms) for qid, ms in times.items()}


def failed(rows, tool):
    return sum(1 for row in rows if row['tool'] == tool and row.get('error'))


def tool_line(rows, tool):
    """One tool's own numbers: the median over its questions' medians, and the questions and
    calls that rests on. None when the tool made no call here."""
    mine = [row for row in rows if row['tool'] == tool]
    if not mine:
        return None
    times = per_question(mine, tool)
    return dict(tool=tool, questions=len(times), calls=len(mine) - failed(mine, tool),
                failed=failed(mine, tool),
                median_ms=statistics.median(times.values()) if times else None)


def bootstrap(values, resamples=RESAMPLES, seed=BOOTSTRAP_SEED):
    """The percentile bootstrap 95% interval of the median of `values`, resampled whole."""
    rng = random.Random(seed)
    n = len(values)
    medians = sorted(statistics.median(rng.choices(values, k=n)) for _ in range(resamples))
    return medians[int(0.025 * resamples)], medians[int(0.975 * resamples) - 1]


def verdict(low, high, questions):
    """faster or slower only when the whole interval is on one side of zero."""
    if questions < MIN_QUESTIONS:
        return 'too few questions'
    if high < 0:
        return 'faster'
    if low > 0:
        return 'slower'
    return 'no difference'


def difference(rows, ours, theirs):
    """`ours` against `theirs` over the questions both answered: the median of the
    per-question differences in ms (negative: `ours` is faster), its bootstrap 95% interval,
    the questions, and a verdict. `failed` counts both tools' failed calls. None when either
    tool made no call here."""
    if not any(r['tool'] == ours for r in rows) or not any(r['tool'] == theirs for r in rows):
        return None
    a, b = per_question(rows, ours), per_question(rows, theirs)
    diffs = [a[qid] - b[qid] for qid in sorted(a) if qid in b]
    line = dict(ours=ours, theirs=theirs, questions=len(diffs),
                failed=failed(rows, ours) + failed(rows, theirs), median_ms=None, low=None,
                high=None, verdict='no pairs')
    if diffs:
        low, high = bootstrap(diffs)
        line.update(median_ms=statistics.median(diffs), low=low, high=high,
                    verdict=verdict(low, high, len(diffs)))
    return line
