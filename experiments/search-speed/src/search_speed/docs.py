"""The "Speed per lookup" section of docs/comparison.md, generated from results/.

`search-speed docs` writes it between the BEGIN and END markers, so a rerun updates the page
and nothing on it is copied by hand. The timings come from the 30-minute plan's committed run
(`results/full/`), the answers from the score pass (`results/score/`), and the index cost
from `prepare` (`results/index.json`) when it is there.
"""

import json
from pathlib import Path

from search_speed import paired, results, score

BEGIN = '<!-- search-speed:begin -->'
END = '<!-- search-speed:end -->'
NAMES = {'keycloak': 'Keycloak', 'kubernetes': 'Kubernetes', 'linux': 'Linux'}
COMMAND = ('`cd experiments/search-speed && uv run search-speed run --full`, then '
           '`uv run search-speed score && uv run search-speed docs`')


class DocsError(Exception):
    pass


def name(repo):
    return NAMES.get(repo, repo)


def code(tool):
    return f'`{results.LABELS[tool]}`'


def table(header, rows):
    return ['| ' + ' | '.join(header) + ' |',
            '| ' + ' | '.join('---' for _ in header) + ' |',
            *('| ' + ' | '.join(str(cell) for cell in row) + ' |' for row in rows)]


def machine_text(machine):
    """The machine in words, leaving out what wasn't known."""
    parts = [machine.get('cpu'),
             machine.get('threads') and f"{machine['threads']} threads",
             machine.get('memory_gb') and f"{machine['memory_gb']} GB of memory",
             machine.get('os')]
    return ', '.join(p for p in parts if p)


def provenance(meta):
    versions = ', '.join(v for v in (meta['versions'].get(p) for p in
                                     ('codecite', 'rg', 'git', 'zoekt')) if v)
    order = ', '.join(code(t) for t in meta['order'])
    return (f"Measured {meta['measured_at'][:10]} (UTC) on {machine_text(meta['machine'])}, "
            f"with {versions}. The run is a fixed plan: it took {meta['seconds']:,.0f} s of its "
            f"{meta['limit_seconds']:,} s limit, and a run that passes the limit fails. It does "
            f"not wait for a quiet machine: the 1-minute load was {meta['load_start'][0]:.2f} "
            f"at the start and {meta['load_end'][0]:.2f} at the end. A round puts each "
            'question through every tool back to back. The order of the programs (codecite, '
            '`rg`, `git` and zoekt) changes with every question and round, through a Williams '
            'design, and codecite\'s two commands run back to back, taking turns to go first. '
            f'Every step has a multiple of {results.ROUNDS} timed rounds, over which, on every '
            'question, each program runs in each position equally often and directly follows '
            'each other program equally often (the tools were drawn as '
            f"{order}; seed {meta['seed']}). Warm is a new process "
            'with the page cache loaded; cold evicts the tree, the index and the tool from the '
            'page cache before every call. Process start counts in both. To reproduce it, '
            f'{COMMAND}; every table per repository and state is in '
            '`experiments/search-speed/results/full/summary.md`, and the 5-minute plan\'s in '
            '`results/quick/summary.md`.')


def steps(meta, states):
    return [s for s in meta['steps'] if s['state'] in states]


def difference_cell(line):
    if line is None or line['median_ms'] is None:
        return '—'
    verdict = line['verdict']
    if verdict in ('faster', 'slower'):
        verdict = f'**{verdict}**'
    return (f"{verdict}: {results.fmt_signed(line['median_ms'])} "
            f"({results.fmt_interval(line)})")


def spread(values):
    """One count, or the fewest and most when they differ."""
    values = sorted(set(values))
    return '—' if not values else str(values[0]) if len(values) == 1 else (
        f'{values[0]}–{values[-1]}')


def differences(rows, meta):
    """codecite's two commands against each other tool, per repository, warm and cold."""
    out = []
    for step in steps(meta, ('warm', 'cold')):
        mine = results.timed(rows, step['repo'], step['state'])
        every = results.step_rows(rows, step['repo'], step['state'])
        for ours in results.CODECITE_TOOLS:
            lines = [paired.difference(mine, ours, theirs) for theirs in results.OTHER_TOOLS]
            found = [line for line in lines if line]
            failed = paired.failed(mine, ours) + sum(paired.failed(mine, t)
                                                     for t in results.OTHER_TOOLS)
            untimed = results.untimed_failed(every, (ours, *results.OTHER_TOOLS))
            out.append([name(step['repo']), step['state'], code(ours),
                        spread(line['questions'] for line in found),
                        *map(difference_cell, lines), results.fmt_failed(failed, untimed)])
    return ['**codecite against each tool, question by question.** A question\'s time with a '
            'tool is the median of its timed rounds. Each cell is the median over the '
            'questions of codecite\'s time minus the other tool\'s, in ms, so negative is '
            'codecite faster, with a bootstrap 95% interval over the questions in brackets. '
            'An interval that spans zero is no difference. `codecite def` takes symbols and '
            'misses only, so it rests on fewer questions:', '',
            *table(['repository', 'state', 'command', 'questions',
                    *(f'against {code(t)}' for t in results.OTHER_TOOLS), 'failed calls'],
                   out), '']


def median_cell(line):
    if line is None:
        return '—'
    return f"{results.fmt_ms(line['median_ms'])} ({line['questions']})"


def medians(rows, meta):
    """Each tool's own median per repository, warm and cold."""
    out = []
    for step in steps(meta, ('warm', 'cold')):
        mine = results.timed(rows, step['repo'], step['state'])
        lines = [paired.tool_line(mine, tool) for tool in results.TOOLS]
        untimed = results.untimed_failed(results.step_rows(rows, step['repo'], step['state']))
        out.append([name(step['repo']), step['state'], step['rounds'],
                    *map(median_cell, lines),
                    results.fmt_failed(sum(line['failed'] for line in lines if line), untimed)])
    return ['**Each tool\'s own median.** ms, the median over its questions, with the number '
            'of questions in brackets. Each question is called once per timed round, so a '
            'number rests on its questions times the rounds, less the failed calls:', '',
            *table(['repository', 'state', 'rounds', *map(code, results.TOOLS),
                    'failed calls'], out), '']


def servers(rows, meta):
    """The server state, its own table: codecite's server against zoekt's, and nothing else."""
    mine_steps = steps(meta, ('server',))
    if not mine_steps:
        return []
    tools, out = (*results.CODECITE_TOOLS, 'zoekt'), []
    for step in mine_steps:
        mine = results.timed(rows, step['repo'], 'server')
        lines = [paired.tool_line(mine, tool) for tool in tools]
        diffs = [paired.difference(mine, ours, 'zoekt') for ours in results.CODECITE_TOOLS]
        untimed = results.untimed_failed(results.step_rows(rows, step['repo'], 'server'))
        out.append([name(step['repo']), step['rounds'], *map(median_cell, lines),
                    *map(difference_cell, diffs),
                    results.fmt_failed(sum(line['failed'] for line in lines if line), untimed)])
    return ['**As a running server.** One request to `codecite mcp` (over stdio) or to '
            '`zoekt-webserver` (over HTTP), timed from the request being written to the reply '
            'being read, before it is parsed. This is its own state: a server is compared '
            'only with a server, never with a tool that starts a process per call, and `rg` '
            'and `git grep` have none. Median ms with the questions in brackets, then '
            'codecite minus zoekt as above:', '',
            *table(['repository', 'rounds', *(f'{code(t)} server' for t in tools),
                    '`search` against zoekt', '`def` against zoekt', 'failed calls'], out), '']


def answers(scored):
    """The score pass's headline, and the classes it leaves out, shown apart."""
    if not scored:
        return []
    repos = len({r['repo'] for r in scored})
    return ['**Are the answers there?** A separate pass, `search-speed score`: one call per '
            f'tool and question on {repos} repositories, each tool printing in a fixed order '
            '(`rg --sort path`), so two runs give the same table. A question scores the '
            'reciprocal rank of the first labelled answer file in the list returned: 1 when '
            'it is first, 0 when it is not there. `rg -l` and `git grep -l` list files in '
            'path order, not by relevance. A failed call is counted as failed, never as a '
            'wrong answer. Symbols and natural-language questions, whose labels no timed tool '
            'wrote:', '',
            *score.rank_table(scored, score.HEADLINE), '',
            'Rare and broad terms are left out of that table: their labels are '
            '`git grep -l -w -F`\'s own output, so `git grep -l` is right by construction. '
            'They are shown here apart:', '',
            *score.rank_table(scored, score.OWN_OUTPUT), '',
            'A miss is a token the repository does not hold, so there is no answer to rank; it '
            'is answered when no file comes back:', '',
            *score.miss_table(scored), '']


def index_cost(index):
    """Each tool's index on each large repository: time, size and peak memory."""
    large = [r for r in results.LARGE_REPOS if index.get(r)]
    tools = [t for t in results.TOOLS if any(t in index[r] for r in large)]
    if not tools:
        return []

    def cell(row):
        if not row:
            return '—'
        if row.get('error'):
            return 'failed'
        size = row.get('bytes')
        return (f"{row['seconds']:,.0f} s · "
                f"{'—' if size is None else f'{size / 1e6:,.0f} MB'} · "
                f"{row['peak_rss_kb'] / 1024:,.0f} MB RSS")
    rows = [[code(t), *[cell(index[r].get(t)) for r in large]] for t in tools]
    return ['**Building the index.** Wall time, size on disk and peak memory, from scratch '
            '(`search-speed prepare`):', '', *table(['tool', *map(name, large)], rows), '']


def section(out):
    """The markdown between the markers, ending in a newline, from the results in `out`."""
    rows, meta = results.read_run(Path(out) / 'full')
    if not meta or not rows:
        raise DocsError(f"no 30-minute run in {Path(out) / 'full'}; run `uv run search-speed "
                        'run --full`')
    scored, _meta = score.read(out)
    lines = ['<!-- Generated by `uv run search-speed docs` from '
             'experiments/search-speed/results/; edit the generator, not this block. -->',
             '', provenance(meta), '', *differences(rows, meta), *medians(rows, meta),
             *servers(rows, meta), *answers(scored), *index_cost(results.read_index(out))]
    return '\n'.join(lines).rstrip('\n') + '\n'


def site(out):
    """The landing page's numbers, as the text of website/src/data/search-speed.json: each
    tool's median ms and its questions per repository, warm and cold, from the 30-minute run
    in `out`. The same medians as the section's table, so the page types no number by hand."""
    rows, meta = results.read_run(Path(out) / 'full')
    if not meta or not rows:
        raise DocsError(f"no 30-minute run in {Path(out) / 'full'}; run `uv run search-speed "
                        'run --full`')
    data = {}
    for step in steps(meta, ('warm', 'cold')):
        mine = results.timed(rows, step['repo'], step['state'])
        lines = {tool: paired.tool_line(mine, tool) for tool in results.TOOLS}
        data.setdefault(step['repo'], {})[step['state']] = {
            tool: dict(median_ms=round(line['median_ms'], 1), questions=line['questions'])
            for tool, line in lines.items() if line and line['median_ms'] is not None}
    return json.dumps(data, indent=2, sort_keys=True) + '\n'


def splice(doc, body):
    """`doc` with the text between the one BEGIN and END line replaced by `body`."""
    if doc.count(BEGIN) != 1 or doc.count(END) != 1:
        raise DocsError(f'the page needs exactly one {BEGIN} and one {END}')
    if doc.index(END) < doc.index(BEGIN):
        raise DocsError(f'{BEGIN} must come before {END}')
    head, rest = doc.split(BEGIN, 1)
    _, tail = rest.split(END, 1)
    if not body.endswith('\n'):
        body += '\n'
    return f'{head}{BEGIN}\n{body}{END}{tail}'
