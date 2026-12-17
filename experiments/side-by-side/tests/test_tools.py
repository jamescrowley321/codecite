"""Each adapter's command line, and its parser on output captured from the real tool (the
samples are one run each at blind-peer-review's pin, with the run directory renamed /run)."""

import json
from pathlib import Path

import pytest

from side_by_side import run, score, tools

SAMPLES = Path(__file__).parent / 'samples'
TREE = Path('/run/trees/blind-peer-review')
PROGRAMS = {p: f'/bin/{p}' for p in tools.PROGRAMS}
CTX = tools.Context(tree=TREE, corpus='blind-peer-review', run=Path('/run'), programs=PROGRAMS)
PLAIN = tools.Query(text='how are review lenses chosen for a diff',
                    keywords=('lens', 'review', 'chosen'))
SYMBOL = tools.Query(text='lensName', keywords=('lensName',), symbol='lensName')


def parse(name):
    return tools.ADAPTERS[name].parse((SAMPLES / f'{name}.txt').read_text(), TREE)


def test_codecite_search_parses_citations_with_line_ranges():
    hits = parse('codecite-search')
    assert len(hits) == 10
    assert hits[0] == tools.Hit('docs/security-hardening.md', 68, 87)
    assert tools.Hit('scripts/run-local.mjs', 90, None) in hits


def test_codecite_def_parses_its_one_definition():
    assert parse('codecite-def') == [tools.Hit('evals/lib/lenses.mjs', 19, None)]


@pytest.mark.parametrize('name, first, count', [
    ('rg-l', 'examples/caller-workflow.yml', 141),
    ('git-grep-l', '.claude-plugin/marketplace.json', 152),
    ('zoekt', 'action.yml', 152),
])
def test_file_lists_parse_one_path_per_line(name, first, count):
    hits = parse(name)
    assert hits[0] == tools.Hit(first)
    assert len(hits) == count


def test_codegraph_query_parses_locations():
    hits = parse('codegraph-query')
    assert hits[0] == tools.Hit('scripts/run-local.mjs', 90)
    assert len(hits) == 10


def test_codegraph_explore_parses_file_blocks_and_their_numbered_lines():
    hits = parse('codegraph-explore')
    assert [h.path for h in hits][:3] == ['scripts/run-local.mjs', 'evals/lib/harness.mjs',
                                          'evals/lib/lenses.mjs']
    assert hits[0].start == 54 and hits[0].end >= 90


def test_semble_parses_json_after_warnings():
    hits = parse('semble')
    assert len(hits) == 10
    assert all(h.start and h.end for h in hits)
    out = 'WARNING: Language diff not found\n' + (SAMPLES / 'semble.txt').read_text()
    assert tools.ADAPTERS['semble'].parse(out, TREE) == hits


def test_codanna_parses_numbered_results():
    hits = parse('codanna')
    assert len(hits) == 10
    assert hits[0].path == 'evals/lib/fixtures.mjs'
    assert hits[1] == tools.Hit('evals/lib/lenses.mjs', 37, 39)


def test_probe_parses_file_and_lines_blocks():
    hits = parse('probe')
    assert hits[0] == tools.Hit('lenses/policy.md', 1, 10)
    assert all(not h.path.startswith('./') for h in hits)


def test_files_keeps_first_occurrence_order_and_caps():
    hits = [tools.Hit('a'), tools.Hit('b', 1), tools.Hit('a', 3), tools.Hit('c')]
    assert tools.files(hits) == ['a', 'b', 'c']
    assert tools.files(hits, top=2) == ['a', 'b']


@pytest.mark.parametrize('raw, want', [
    ('./x/y.rs', 'x/y.rs'), ('/run/trees/blind-peer-review/x.rs', 'x.rs'), ('x.rs', 'x.rs'),
    ('/elsewhere/x.rs', '/elsewhere/x.rs'),
])
def test_relative(raw, want):
    assert tools.relative(raw, TREE) == want


def test_text_tools_get_the_question_and_a_cap_of_ten():
    for name in ('codecite-search', 'codegraph-query', 'codegraph-explore', 'semble',
                 'probe'):
        cmd = tools.ADAPTERS[name].argv(PLAIN, CTX)
        assert PLAIN.text in cmd, name
        assert '10' in cmd, name
    assert '"limit": 10' in tools.ADAPTERS['codanna'].argv(PLAIN, CTX)[-1]


def test_codecite_search_names_the_corpus_after_a_double_dash():
    cmd = tools.ADAPTERS['codecite-search'].argv(
        tools.Query(text='-x codecite index'), CTX)
    assert cmd[-3:] == ['--', 'blind-peer-review', '-x codecite index']


def test_codecite_def_takes_only_symbols():
    assert tools.ADAPTERS['codecite-def'].argv(PLAIN, CTX) is None
    assert tools.ADAPTERS['codecite-def'].argv(SYMBOL, CTX)[-1] == 'lensName'


def test_grep_tools_take_keywords_case_insensitive_or_symbols_as_words():
    rg = tools.ADAPTERS['rg-l'].argv(PLAIN, CTX)
    assert rg == ['/bin/rg', '-l', '-i', '-F', '-e', 'lens', '-e', 'review', '-e', 'chosen']
    assert tools.ADAPTERS['rg-l'].argv(SYMBOL, CTX)[2] == '-w'
    gg = tools.ADAPTERS['git-grep-l'].argv(SYMBOL, CTX)
    assert gg == ['/bin/git', 'grep', '-l', '-w', '-F', '-e', 'lensName']
    assert tools.ADAPTERS['rg-l'].argv(tools.Query(text='x'), CTX) is None


def test_zoekt_query_ors_escaped_keywords():
    assert tools.Zoekt.query(PLAIN) == 'case:no ("lens" or "review" or "chosen")'
    # zoekt's quoted string drops one level of backslashes before its regexp parser sees the
    # pattern (query/parse.go, parseStringLiteral), so a literal dot is `\\.` inside quotes.
    assert tools.Zoekt.query(tools.Query('a.b', ('a.b',))) == r'case:no ("a\\.b")'
    assert tools.Zoekt.query(tools.Query('q', ('say"x', 'a+b'))) == \
        r'case:no ("say\"x" or "a\\+b")'


def test_zoekt_pattern_unquotes_to_a_literal_regexp():
    import re

    def unquote(lit):  # parseStringLiteral: `\c` becomes `c`
        return re.sub(r'\\(.)', r'\1', lit)
    for word in ('fn.main', 'a+b*c', 'x(y)', 'say"x', 'back\\slash', 'q?[z]{2}^$|'):
        quoted = tools.Zoekt.quote(word)
        assert quoted.startswith('"') and quoted.endswith('"')
        pattern = unquote(quoted[1:-1])
        assert re.fullmatch(pattern, word) and not re.fullmatch(pattern, word.replace('.', 'x')
                                                                 if '.' in word else word + 'x')


def test_clean_exits():
    assert tools.ADAPTERS['rg-l'].clean(1, '')
    assert not tools.ADAPTERS['codecite-search'].clean(1, '')
    assert tools.ADAPTERS['codecite-def'].clean(1, 'Error: the corpus defines no symbol `x`')
    assert not tools.ADAPTERS['codecite-def'].clean(1, 'Error: no corpus')


def test_codanna_skips_init_when_configured(tmp_path):
    ctx = tools.Context(tree=tmp_path, corpus='t', run=tmp_path, programs=PROGRAMS)
    assert len(tools.ADAPTERS['codanna'].index_argv(ctx)) == 2
    (tmp_path / '.codanna').mkdir()
    (tmp_path / '.codanna' / 'settings.toml').write_text('')
    assert tools.ADAPTERS['codanna'].index_argv(ctx) == [['/bin/codanna', 'index', '.']]


def test_missing_program_raises_key_error():
    ctx = tools.Context(tree=TREE, corpus='c', run=Path('/run'), programs={})
    with pytest.raises(KeyError):
        tools.ADAPTERS['probe'].argv(PLAIN, ctx)


def test_codegraph_takes_the_question_after_a_double_dash():
    ctx = tools.Context(tree=TREE, corpus='r', run=TREE, programs=dict(codegraph='cg'))
    for name in ('codegraph-query', 'codegraph-explore'):
        cmd = tools.ADAPTERS[name].argv(tools.Query(text='--help me', keywords=()), ctx)
        assert cmd[-2:] == ['--', '--help me']


def test_semble_skips_warning_lines_that_hold_a_brace():
    out = 'WARNING: skipped {weird} file\n' + (SAMPLES / 'semble.txt').read_text()
    assert tools.ADAPTERS['semble'].parse(out, TREE) == parse('semble')


def _hf(root, repo, rev):
    ref = root / f"models--{repo.replace('/', '--')}" / 'refs'
    ref.mkdir(parents=True)
    (ref / 'main').write_text(rev)


def test_embedding_tools_name_their_model_and_revision(tmp_path, monkeypatch):
    tree, run = tmp_path / 'trees' / 'r', tmp_path / 'run'
    tree.mkdir(parents=True)
    ctx = tools.Context(tree=tree, corpus='r', run=run, programs={})
    hf = tmp_path / 'hf'
    monkeypatch.setenv('HF_HOME', str(hf))
    monkeypatch.setenv('HOME', str(tmp_path))
    index = run / 'semble' / 'r' / 'semble' / 'abc' / 'index-code'
    index.mkdir(parents=True)
    (index / 'metadata.json').write_text(json.dumps(
        dict(model_path='org/dense', sparse_model_path='org/sparse')))
    _hf(hf / 'hub', 'org/dense', 'd1')
    _hf(hf / 'hub', 'org/sparse', 's1')
    assert tools.ADAPTERS['semble'].model(ctx) == dict(
        model='org/dense', sparse_model='org/sparse', revisions={'org/dense': 'd1',
                                                                 'org/sparse': 's1'})
    (tree / '.codanna').mkdir()
    (tree / '.codanna' / 'settings.toml').write_text('[semantic_search]\nmodel = "MiniLM"\n')
    _hf(tree / '.fastembed_cache', 'Qdrant/mini-onnx', 'q1')
    assert tools.ADAPTERS['codanna'].model(ctx) == dict(
        model='MiniLM', revisions={'Qdrant/mini-onnx': 'q1'})
    assert tools.ADAPTERS['rg-l'].model(ctx) is None


def test_zoekt_matches_symbols_as_whole_words_like_rg_and_git_grep():
    q = tools.Query('Searcher', ('Searcher', 'new'), 'Searcher')
    assert tools.Zoekt.query(q) == r'case:yes ("\\bSearcher\\b" or "\\bnew\\b")'
    assert tools.Zoekt.query(tools.Query('x', ('a.b',), 'x')) == r'case:yes ("\\ba\\.b\\b")'
    assert tools.Zoekt.query(tools.Query('x', ('~op',), 'x')) == r'case:yes ("~op\\b")'


def test_codecite_codegraph_parses_cited_lines_after_its_header():
    hits = parse('codecite-codegraph')
    assert hits[0] == tools.Hit('scripts/run-local.mjs', 90)
    assert hits[1] == tools.Hit('evals/lib/fixtures.mjs', 314, 325)
    assert len(hits) == 10


def test_codecite_codegraph_reads_codegraph_querys_index():
    adapter = tools.ADAPTERS['codecite-codegraph']
    cmd = adapter.argv(tools.Query(text='--help me', keywords=()), CTX)
    assert cmd == ['/bin/codecite', 'codegraph', 'search', '--limit', '10', '--', '--help me']
    assert adapter.index_argv(CTX) == [] and adapter.index_paths(CTX) == []
    assert adapter.writes == ()
    assert run.SHARED['codecite-codegraph'] == 'codegraph-query'
    assert score.SHARED['codecite-codegraph'] == 'codegraph-query'
