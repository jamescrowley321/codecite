"""The tools search-speed times, built on experiments/side-by-side's adapters (#441, #427).

`side_by_side.tools.ADAPTERS` gives every tool's command line, environment, index steps,
index paths and output parser; this module adds only what side-by-side does not time: the
three tools that print matching lines instead of files (`rg -n`, `git grep -n`,
`codecite grep`), the request each long-lived server takes for the hot state, and a parser
for each server's reply.
"""

import re

from side_by_side import tools
from side_by_side.tools import Adapter, Hit, Query, relative


def grep_mode(query):
    """As side-by-side's grep adapters: a symbol is a case-sensitive word, keywords are
    case-insensitive substrings."""
    return ['-w'] if query.symbol else ['-i']


def patterns(query):
    return [a for k in query.keywords for a in ('-e', k)]


# `path:line:text`, as rg (not on a terminal) and git grep print with -n.
LINE = re.compile(r'^(?P<path>[^\n:]+):(?P<start>\d+):', re.M)


def line_hits(out, tree):
    return [Hit(relative(m['path'], tree), int(m['start'])) for m in LINE.finditer(out)]


class RgLines(Adapter):
    """`rg -n`: every matching line, in rg's own (parallel, unranked) order."""

    name, program, takes = 'rg-n', 'rg', 'keywords'
    clean_exits = (0, 1)

    def argv(self, query, ctx):
        if not query.keywords:
            return None
        return [ctx.program('rg'), '-n', *grep_mode(query), '-F', *patterns(query)]

    def parse(self, out, tree):
        return line_hits(out, tree)


class GitGrepLines(Adapter):
    """`git grep -n`: every matching line of the tracked files, in path order."""

    name, program, takes = 'git-grep', 'git', 'keywords'
    clean_exits = (0, 1)

    def argv(self, query, ctx):
        if not query.keywords:
            return None
        return [ctx.program('git'), 'grep', '-n', *grep_mode(query), '-F', *patterns(query)]

    def parse(self, out, tree):
        return line_hits(out, tree)


class CodeciteGrep(tools.CodeciteSearch):
    """`codecite grep`: matching lines from the index's text, in index order, at its default
    limit. One symbol is exact text; keywords become one case-insensitive alternation, since
    it takes one pattern."""

    name, takes = 'codecite-grep', 'keywords'
    # `<corpus>@<sha>:<path>#L<n>: <line>`, one match per line after the header.
    MATCH = re.compile(r'^[^\s@]+@[0-9a-f]+:(?P<path>[^\s#]+?)#L(?P<start>\d+): ', re.M)

    def parse(self, out, tree):
        return [Hit(relative(m['path'], tree), int(m['start'])) for m in self.MATCH.finditer(out)]

    def argv(self, query, ctx):
        if not query.keywords:
            return None
        if query.symbol:
            return [ctx.program('codecite'), 'grep', '-F', '--', ctx.corpus, query.symbol]
        return [ctx.program('codecite'), 'grep', '-i', '--', ctx.corpus, alternation(query)]

    def index_argv(self, ctx):
        return []  # codecite-search's index

    def index_paths(self, ctx):
        return []  # codecite-search's index, counted there


def alternation(query):
    return '|'.join(re.escape(k) for k in query.keywords)


# side-by-side's adapters, less `codecite-codegraph` (#455): a reader of CodeGraph's index, scored
# for quality in side-by-side, not yet one of the tools timed here.
ADAPTERS = {**{k: a for k, a in tools.ADAPTERS.items() if k != 'codecite-codegraph'},
            **{a.name: a for a in (RgLines(), GitGrepLines(), CodeciteGrep())}}
# Tools whose failure stops the run: a fast failure must never be recorded as a fast answer
# from codecite or from the grep it is set against. Any other tool's failure is recorded on
# its row, scored wrong, and left out of its latency.
STRICT = ('rg-n', 'rg-l', 'git-grep', 'git-grep-l', 'codecite-search', 'codecite-grep',
          'codecite-def')
# Tools that share another's index: they fail with it, and their cold call evicts it.
SHARED_INDEX = {'codecite-def': 'codecite-search', 'codecite-grep': 'codecite-search',
                'codegraph-explore': 'codegraph-query'}


def query_for(question):
    """A question as the adapters take it. A one-token question is a symbol to every tool
    (grep tools match it as a case-sensitive word, as search-speed always has); a
    natural-language one gives grep-like tools its committed keywords."""
    if question['class'] == 'natural-language':
        return Query(text=question['text'], keywords=tuple(question['keywords']))
    text = question['text']
    return Query(text=text, keywords=(text,), symbol=text)


# Hot state: the long-lived server each tool has, and the request one call sends it.
SERVERS = ('codecite', 'codegraph', 'zoekt')
HOT_TOOLS = {
    'codecite-search': ('codecite', 'search'),
    'codecite-grep': ('codecite', 'grep'),
    'codecite-def': ('codecite', 'definition'),
    'codegraph-explore': ('codegraph', 'codegraph_explore'),
    'zoekt': ('zoekt', 'search'),
}
# Servers that answer a strict tool: one that fails to start stops the run. Any other is
# recorded as skipped for the hot state.
STRICT_SERVERS = {server for tool, (server, _name) in HOT_TOOLS.items() if tool in STRICT}


def hot_arguments(tool, query, ctx):
    """The arguments of one hot call, mirroring the tool's command line, or None when the
    tool has no server or does not take this question."""
    if tool not in HOT_TOOLS or ADAPTERS[tool].argv(query, ctx) is None:
        return None
    if tool == 'codecite-search':
        return dict(query=query.text, corpus=ctx.corpus, limit=tools.TOP)
    if tool == 'codecite-grep':
        if query.symbol:
            return dict(pattern=query.symbol, corpus=ctx.corpus, fixed=True)
        return dict(pattern=alternation(query), corpus=ctx.corpus, ignore_case=True)
    if tool == 'codecite-def':
        return dict(symbol=query.symbol, corpus=ctx.corpus)
    if tool == 'codegraph-explore':
        return dict(query=query.text, projectPath=str(ctx.tree))
    if tool == 'zoekt':
        # zoekt-webserver's JSON API with the CLI's options: none, so no result cap.
        return dict(Q=tools.Zoekt.query(query), Opts={})
    raise KeyError(tool)


def server_argv(server, ctx, port=None):
    """The long-lived server a hot state starts once per repository."""
    if server == 'codecite':
        return [ctx.program('codecite'), 'mcp']
    if server == 'codegraph':
        return [ctx.program('codegraph'), 'serve', '--mcp', '-p', str(ctx.tree), '--no-watch']
    if server == 'zoekt':
        # -rpc turns on the JSON API (/api/search): with -html=false alone that path is a
        # 404, and with neither flag it answers 200 with an HTML page.
        return [ctx.program('zoekt-webserver'), '-index', str(tools.Zoekt.index_dir(ctx)),
                '-listen', f'127.0.0.1:{port}', '-html=false', '-rpc']
    raise KeyError(server)


def server_env(server, ctx):
    tool = {'codecite': 'codecite-search', 'codegraph': 'codegraph-query', 'zoekt': 'zoekt'}
    return ADAPTERS[tool[server]].env(ctx)


CITATION = re.compile(r'@[0-9a-f]+:(?P<path>[^\s#]+?)(?:#L(?P<start>\d+)(?:-L(?P<end>\d+))?)?$')


def citations(value):
    """Every `citation` string in a JSON value, in document order."""
    if isinstance(value, dict):
        for key, item in value.items():
            if key == 'citation' and isinstance(item, str):
                yield item
            else:
                yield from citations(item)
    elif isinstance(value, list):
        for item in value:
            yield from citations(item)


def hot_hits(tool, reply, tree):
    """The hits in one server reply, best first."""
    if tool == 'zoekt':
        files = ((reply or {}).get('Result') or {}).get('Files') or []
        return [Hit(relative(f['FileName'], tree)) for f in files]
    result = (reply or {}).get('result') or {}
    if tool == 'codegraph-explore':
        text = '\n'.join(c.get('text', '') for c in result.get('content', []))
        return ADAPTERS['codegraph-explore'].parse(text, tree)
    hits = []
    for citation in citations(result.get('structuredContent') or {}):
        m = CITATION.search(citation)
        if m:
            hits.append(Hit(relative(m['path'], tree), m['start'] and int(m['start']),
                            m['end'] and int(m['end'])))
    return hits
