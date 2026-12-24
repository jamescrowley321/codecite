"""The five tools search-speed times (#496), from experiments/side-by-side's adapters.

`side_by_side.tools.ADAPTERS` gives each tool's command line, environment, index steps, index
paths and output parser. This module picks the five, and adds what side-by-side does not
have: the command with a fixed output order for the score pass, the request each long-lived
server takes, and a parser for each server's reply.
"""

import re

from side_by_side import tools
from side_by_side.tools import Hit, Query, relative

from search_speed import results

ADAPTERS = {name: tools.ADAPTERS[name] for name in results.TOOLS}
# `codecite def` reads `codecite search`'s index: it is built, checked and evicted as that.
SHARED_INDEX = {'codecite-def': 'codecite-search'}
# The tools with an index of their own.
INDEXED = ('codecite-search', 'zoekt')


def query_for(question):
    """A question as the adapters take it. A one-token question is a symbol to every tool
    (grep tools match it as a case-sensitive word); a natural-language one gives grep-like
    tools its committed keywords."""
    if question['class'] == 'natural-language':
        return Query(text=question['text'], keywords=tuple(question['keywords']))
    text = question['text']
    return Query(text=text, keywords=(text,), symbol=text)


def score_argv(tool, query, ctx):
    """The command the score pass runs: the timed one, made to print the same list every
    time. `rg` walks the tree in parallel and prints files as it finds them, so it gets
    `--sort path`; the other four already print in a fixed order."""
    cmd = ADAPTERS[tool].argv(query, ctx)
    if cmd and tool == 'rg-l':
        return [cmd[0], '--sort', 'path', *cmd[1:]]
    return cmd


# The server state: the long-lived server a tool has, and the request one call sends it.
# `rg` and `git grep` have none.
SERVERS = ('codecite', 'zoekt')
SERVER_TOOLS = {
    'codecite-search': ('codecite', 'search'),
    'codecite-def': ('codecite', 'definition'),
    'zoekt': ('zoekt', 'search'),
}


def server_arguments(tool, query, ctx):
    """The arguments of one server call, mirroring the tool's command line."""
    if tool == 'codecite-search':
        return dict(query=query.text, corpus=ctx.corpus, limit=tools.TOP)
    if tool == 'codecite-def':
        return dict(symbol=query.symbol, corpus=ctx.corpus)
    if tool == 'zoekt':
        # zoekt-webserver's JSON API with the CLI's options: none, so no result cap.
        return dict(Q=tools.Zoekt.query(query), Opts={})
    raise KeyError(tool)


def server_argv(server, ctx, port=None):
    """The long-lived server a server step starts once per repository."""
    if server == 'codecite':
        return [ctx.program('codecite'), 'mcp']
    if server == 'zoekt':
        # -rpc turns on the JSON API (/api/search): with -html=false alone that path is a
        # 404, and with neither flag it answers 200 with an HTML page.
        return [ctx.program('zoekt-webserver'), '-index', str(tools.Zoekt.index_dir(ctx)),
                '-listen', f'127.0.0.1:{port}', '-html=false', '-rpc']
    raise KeyError(server)


def server_env(server, ctx):
    tool = {'codecite': 'codecite-search', 'zoekt': 'zoekt'}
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


def server_hits(tool, reply, tree):
    """The hits in one server reply, best first."""
    if tool == 'zoekt':
        files = ((reply or {}).get('Result') or {}).get('Files') or []
        return [Hit(relative(f['FileName'], tree)) for f in files]
    result = (reply or {}).get('result') or {}
    hits = []
    for citation in citations(result.get('structuredContent') or {}):
        m = CITATION.search(citation)
        if m:
            hits.append(Hit(relative(m['path'], tree), m['start'] and int(m['start']),
                            m['end'] and int(m['end'])))
    return hits
