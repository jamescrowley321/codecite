"""The keyword rule grep-like tools get, and the committed keywords.json that follows it."""

import json

import pytest

from side_by_side import keywords as kw
from side_by_side import questions as qs


@pytest.mark.parametrize('text, want', [
    ('Haystack.path', (['Haystack', 'path'], 'Haystack.path')),
    ('vfs_read', (['vfs_read'], 'vfs_read')),
    ('Foo::bar', (['Foo', 'bar'], 'Foo::bar')),
])
def test_a_symbol_gives_its_parts(text, want):
    assert kw.extract(text) == want


def test_a_term_labelled_not_a_name_follows_the_word_rule():
    assert kw.extract('preadv2', symbol=False) == (['preadv2'], None)


def test_code_like_tokens_come_first_in_order():
    words, symbol = kw.extract('fix(mcp): `codecite_search` returns stale results from '
                               'crates/codecite-mcp/src/lib.rs')
    assert symbol is None
    assert words == ['codecite_search', 'lib.rs', 'return']


def test_then_longest_content_words_stemmed():
    assert kw.extract('read file userspace buffer')[0] == ['userspace', 'buffer', 'read']
    assert kw.extract('How does it tell a binary file from a text file so binaries get '
                      'ignored?')[0] == ['binar', 'ignor', 'file']


def test_stop_words_and_short_words_are_dropped():
    words, _ = kw.extract('Why does the thing do it at all?')
    assert words == []


def test_conventional_prefix_drops_its_type_keeps_its_scope():
    words, _ = kw.extract('feat(walker): skip vendored trees')
    assert 'feat' not in words and 'walker' in words


@pytest.mark.parametrize('word, want', [
    ('lenses', 'lens'), ('binaries', 'binar'), ('indexed', 'index'), ('running', 'runn'),
    ('class', 'class'), ('status', 'status'), ('axis', 'axis'), ('retries', 'retr'),
])
def test_stem_cuts_to_a_prefix_both_forms_share(word, want):
    assert kw.stem(word) == want


def test_shorten():
    assert kw.shorten('crates/core/src/walk.rs') == 'walk.rs'
    assert kw.shorten('a::b::Name') == 'Name'
    assert kw.shorten('Queue.push') == 'push'
    assert kw.shorten('--allow-stale') == 'allow-stale'


def test_at_most_three():
    words, _ = kw.extract('`alpha_one` `beta_two` `gamma_three` `delta_four`')
    assert words == ['alpha_one', 'beta_two', 'gamma_three']


def test_committed_keywords_follow_the_rule():
    committed = json.loads(qs.KEYWORDS.read_text())
    assert committed == qs.extract_keywords(qs.raw_questions())
    assert all(v['keywords'] for v in committed.values())


def test_backticked_and_bare_code_tokens_keep_their_order_in_the_text():
    text = 'Why does `first_long_span_name` call `second_span_name` before third_token_name?'
    words, _ = kw.extract(text, symbol=False)
    assert words[:3] == [kw.shorten('first_long_span_name'), kw.shorten('second_span_name'),
                         kw.shorten('third_token_name')]
