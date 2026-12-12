"""The question sets come from the frozen labels, whole, with their committed keywords."""

import collections

from side_by_side import questions as qs


def test_every_set_is_loaded_whole():
    counts = collections.Counter(q.set for q in qs.load())
    assert counts == {'history': 206, 'describe': 200, 'generic-symbol': 50,
                      'generic-plain': 21}


def test_generic_symbols_are_names_and_terms_are_not():
    got = {q.id: q for q in qs.load(sets=['generic-symbol'])}
    assert all(q.symbol == (q.cls in qs.GENERIC_SYMBOL) for q in got.values())
    assert not any(q.symbol for q in qs.load(sets=['generic-plain', 'history', 'describe']))


def test_every_question_has_answers_and_keywords():
    for q in qs.load():
        assert q.answers and q.keywords, q.id
        assert q.repo in qs.REPOS


def test_repos_have_pins_and_sources():
    found = qs.repos()
    assert set(found) == set(qs.REPOS)
    assert all(len(r.commit) == 40 for r in found.values())
