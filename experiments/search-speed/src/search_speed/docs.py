"""The performance section of docs/comparison.md, generated from results/.

`search-speed docs` writes it between the BEGIN and END markers, so a rerun updates the page
and nothing on it is copied by hand. Every number is a p50 in ms (or a median in bytes) of
the timed calls, as in summary.md, whose `calls` column says how many each rests on.
"""

import json
import statistics
from pathlib import Path

from search_speed import results

BEGIN = '<!-- search-speed:begin -->'
END = '<!-- search-speed:end -->'
NAMES = {'keycloak': 'Keycloak', 'kubernetes': 'Kubernetes', 'linux': 'Linux'}
COMMAND = ('cd experiments/search-speed && uv run search-speed run --detach '
           '&& uv run search-speed docs')
# How results from before the time limit (#489) were measured, and how a time-limited run is.
QUIET_EACH = 'each repository after a quiet wait'
ROUNDS_FIXED = 'Each number is the p50 of the timed rounds: '


def issue(number):
    return f'[#{number}](https://github.com/jamescrowley321/codecite/issues/{number})'


class DocsError(Exception):
    pass


def read_meta(out):
    path = Path(out) / 'metadata.json'
    if not path.exists():
        return {'repos': {}}
    try:
        return json.loads(path.read_text())
    except json.JSONDecodeError as error:
        raise DocsError(f'{path} is not valid JSON: {error}') from error


def name(repo):
    return NAMES.get(repo, repo)


def ms(value):
    return '—' if value is None else f'{value:,.1f}'


def size(value):
    return '—' if value is None else f'{value:,.0f}'


def p50(calls, repo, tool, state, classes=None):
    values = [c['ms'] for c in calls if c['repo'] == repo and c['tool'] == tool
              and c['state'] == state and (classes is None or c['class'] in classes)
              and results.answered(c)]
    return results.p50(values) if values else None


def median_bytes(calls, repo, tool, state='warm'):
    values = [c['bytes'] for c in calls if c['repo'] == repo and c['tool'] == tool
              and c['state'] == state and c.get('bytes') is not None]
    return statistics.median(values) if values else None


def table(header, rows):
    return ['| ' + ' | '.join(header) + ' |',
            '| --- | ' + ' | '.join('---:' for _ in header[1:]) + ' |',
            *('| ' + ' | '.join(row) + ' |' for row in rows)]


def machine_text(machine):
    """The machine in words, leaving out what wasn't known."""
    parts = [machine.get('cpu'),
             machine.get('threads') and f"{machine['threads']} threads",
             machine.get('memory_gb') and f"{machine['memory_gb']} GB of memory",
             machine.get('os')]
    return ', '.join(p for p in parts if p)


def provenance(repos, meta):
    entries = meta.get('repos', {})
    machines, dates, versions = {}, set(), []
    for repo in repos:
        entry = entries.get(repo) or {}
        if not entry.get('machine'):
            raise DocsError(f'results/metadata.json names no machine for {repo}; rerun measure')
        if not entry.get('measured_at'):
            raise DocsError(f'results/metadata.json names no measured date for {repo}; '
                            'rerun measure')
        machines.setdefault(machine_text(entry['machine']), []).append(name(repo))
        dates.add(entry['measured_at'][:10])
        for tool in ('rg', 'git'):
            version = (entry.get('versions') or {}).get(tool)
            if version and version not in versions:
                versions.append(version)
    if not versions:
        raise DocsError('results/metadata.json records no rg or git version; rerun measure')
    dates = sorted(dates)
    when = dates[0] if len(dates) == 1 else f'{dates[0]} to {dates[-1]}'
    where = next(iter(machines)) if len(machines) == 1 else '; '.join(
        f"{m} ({', '.join(rs)})" for m, rs in machines.items())
    return (f"Measured {when} on {where}, {quiet_text(repos, entries)}, against "
            f"{' and '.join(versions)}. {rounds_text(repos, entries)}"
            'cold evicts the tree, the index and the tool from '
            'the page cache before every call, warm runs a new process with the cache loaded, '
            'and hot is a call to a running server (`codecite mcp`, `codegraph serve` or '
            '`zoekt-webserver`). Cold leaves the embedding tools\' models and Python '
            'libraries cached, so it is fully cold only for the tools without one. '
            'To reproduce it, '
            f'`{COMMAND}`; every table per question class is in '
            '`experiments/search-speed/results/summary.md`.')


def by_method(repos, entries):
    """(time-limited, earlier): the repositories whose metadata records steps, measured by a
    run held to a time limit, and those from before, measured in fixed rounds after a quiet
    wait each. A rerun of a few repositories leaves both kinds in one results directory."""
    limited = [r for r in repos if (entries.get(r) or {}).get('steps')]
    return limited, [r for r in repos if r not in limited]


def names(repos):
    return ', '.join(name(r) for r in repos)


def quiet_text(repos, entries):
    """How the machine was checked: one quiet-machine check per run once runs are held to a
    time limit, a wait before each repository in the results from before. With both kinds of
    result, each is named with its repositories."""
    limited, earlier = by_method(repos, entries)
    if not limited:
        return QUIET_EACH
    if not earlier:
        return 'after one quiet-machine check per run'
    return (f'{names(limited)} after one quiet-machine check per run and {names(earlier)} '
            'each after a quiet wait')


def rounds_text(repos, entries):
    """What a number rests on. A run held to a time limit shares its time among its
    (repository, state) steps, so a step may stop before its cap on rounds: the sentence then
    gives the limit and the fewest and most timed rounds a step completed, and claims no fixed
    count. Results from before the limit keep their sentence. With both kinds, the limit's
    sentence covers only the repositories it names, and the others are named as measured in
    fixed rounds."""
    limited, earlier = by_method(repos, entries)
    steps = [step for r in limited for step in entries[r]['steps'].values()]
    if not steps:
        return ROUNDS_FIXED
    limits = sorted({entries[r]['time_limit'] for r in limited if entries[r].get('time_limit')})
    done = [step.get('completed', 0) for step in steps]
    short = sum(1 for step in steps if step.get('stopped'))
    held = (f"The run was held to {' and '.join(f'{n:g}' for n in limits)} s, shared among its "
            'repository-and-state steps, so a step stops when its share is spent: '
            if limits else 'Rounds are a cap: ')
    if earlier:
        return (f'For {names(limited)}: {held[0].lower()}{held[1:]}{short} of {len(steps)} '
                f'steps stopped before their cap, and a step completed {min(done)} to '
                f'{max(done)} timed rounds, so each number is the p50 of the timed calls its '
                'step made, counted in the `calls` column of `summary.md`. For '
                f'{names(earlier)}, measured before runs had a time limit, each number is the '
                'p50 of a fixed number of timed rounds. In every case '
                )
    return (f'{held}{short} of {len(steps)} steps stopped before their cap, and a step '
            f'completed {min(done)} to {max(done)} timed rounds. Each number is the p50 of the '
            'timed calls its step made, counted in the `calls` column of `summary.md`; ')


def groups(repos):
    """The table columns: each large repository, then the small ones pooled."""
    large = [(name(r), [r]) for r in repos if r in results.LARGE_REPOS]
    small = [r for r in repos if r not in results.LARGE_REPOS]
    return large + ([(f'{len(small)} small, pooled', small)] if small else [])


def right_and_time(timed, repos):
    """Per kind of question, each tool's share of calls right beside its warm p50: what a fast
    answer is worth. Empty for results from before calls were scored (#427)."""
    if not results.scored(timed):
        return []
    lines = []
    kinds = (('One-token questions', results.SINGLE_CLASSES, ' (for a miss: that return no file)'),
             ('Natural-language questions', ('natural-language',), ''))
    for kind, classes, miss in kinds:
        mine = [c for c in timed if c['class'] in classes]
        tools = [t for t in results.TOOLS if any(c['tool'] == t for c in mine)]
        if not tools:
            continue
        rows = []
        for tool in tools:
            cells = []
            for _label, members in groups(repos):
                calls = [c for c in mine if c['tool'] == tool and c['repo'] in members]
                warm = [c['ms'] for c in calls if c['state'] == 'warm' and results.answered(c)]
                cells.append('—' if not calls else
                             f'{results.fmt_share(results.right_share(calls))} · '
                             f'{ms(results.p50(warm) if warm else None)}')
            rows.append([f'`{tool}`', *cells])
        lines += [f'**{kind}: right, and how fast.** Share of calls whose first ten files hold '
                  f'the labelled answer{miss}, then the warm p50 in ms:', '',
                  *table(['tool', *[g for g, _m in groups(repos)]], rows), '']
    return lines


def states_table(timed, repos):
    """Cold, warm and hot p50 for every tool with a server, on the large repositories."""
    large = [r for r in repos if r in results.LARGE_REPOS]
    tools = [t for t in results.TOOLS
             if any(c['tool'] == t and c['state'] == 'hot' for c in timed)]
    if not results.scored(timed) or not large or not tools:
        return []
    rows = [[f'`{t}`', *[' / '.join(ms(p50(timed, r, t, s)) for s in ('cold', 'warm', 'hot'))
                         for r in large]] for t in tools]
    return ['**Cold, warm and as a server.** p50 ms over every question, cold / warm / hot '
            '(hot is a call to a running server: `codecite mcp`, `codegraph serve`, '
            '`zoekt-webserver`):', '', *table(['tool', *map(name, large)], rows), '']


def index_cost(index, repos):
    """Each tool's index on each large repository: time, size and peak memory."""
    large = [r for r in repos if r in results.LARGE_REPOS and index.get(r)]
    if not large:
        return []
    tools = [t for t in results.TOOLS if any(t in index[r] for r in large)]

    def cell(row):
        if not row:
            return '—'
        if row.get('error'):
            return 'failed'
        size = row.get('bytes')
        return (f"{row['seconds']:,.0f} s · "
                f"{'—' if size is None else f'{size / 1e6:,.0f} MB'} · "
                f"{row['peak_rss_kb'] / 1024:,.0f} MB RSS")
    rows = [[f'`{t}`', *[cell(index[r].get(t)) for r in large]] for t in tools]
    return ['**Building the index.** Wall time, size on disk and peak memory, from scratch:',
            '', *table(['tool', *map(name, large)], rows), '']


def section(calls, meta, index=None):
    """The markdown between the markers, ending in a newline."""
    timed = [c for c in calls if c['round'] > 0]
    if not timed:
        raise DocsError('no timed calls in the results; check --results')
    repos = sorted({c['repo'] for c in timed}, key=results.repo_key)
    large = [r for r in repos if r in results.LARGE_REPOS]
    small = [r for r in repos if r not in results.LARGE_REPOS]
    symbol, miss = {'exact-symbol'}, {'miss'}
    lines = ['<!-- Generated by `uv run search-speed docs` from '
             'experiments/search-speed/results/; edit the generator, not this block. -->',
             '', provenance(repos, meta), '',
             *right_and_time(timed, repos), *states_table(timed, repos),
             *(index_cost(index or {}, repos) if results.scored(timed) else []),
             '**Finding a definition.** `codecite def` against a text search for the same '
             'symbol, p50 ms:', '',
             *table(['repository', '`def` warm', '`def` hot', '`def` cold', '`rg -n` warm',
                     '`rg -n` cold', '`git grep` cold'],
                    [[name(r), ms(p50(timed, r, 'codecite-def', 'warm', symbol)),
                      ms(p50(timed, r, 'codecite-def', 'hot', symbol)),
                      ms(p50(timed, r, 'codecite-def', 'cold', symbol)),
                      ms(p50(timed, r, 'rg-n', 'warm', symbol)),
                      ms(p50(timed, r, 'rg-n', 'cold', symbol)),
                      ms(p50(timed, r, 'git-grep', 'cold', symbol))] for r in large]),
             '', '**A token the repository doesn\'t have.** codecite answers from the index; '
             '`rg` scans the tree. p50 ms:', '',
             *table(['repository', '`def` warm', '`def` cold', '`search` warm',
                     '`search` cold', '`rg -n` warm', '`rg -n` cold'],
                    [[name(r), ms(p50(timed, r, 'codecite-def', 'warm', miss)),
                      ms(p50(timed, r, 'codecite-def', 'cold', miss)),
                      ms(p50(timed, r, 'codecite-search', 'warm', miss)),
                      ms(p50(timed, r, 'codecite-search', 'cold', miss)),
                      ms(p50(timed, r, 'rg-n', 'warm', miss)),
                      ms(p50(timed, r, 'rg-n', 'cold', miss))] for r in large]),
             '', '**What comes back.** Median bytes of output per call, warm, over every '
             'question; this is what lands in an agent\'s context:', '',
             *table(['repository', '`codecite search`', '`codecite def`', '`rg -n`',
                     '`rg -l`'],
                    [[name(r), size(median_bytes(timed, r, 'codecite-search')),
                      size(median_bytes(timed, r, 'codecite-def')),
                      size(median_bytes(timed, r, 'rg-n')),
                      size(median_bytes(timed, r, 'rg-l'))] for r in repos]),
             '', '**Where codecite loses.**', '',
             '- **Cold search on a large repository.** `codecite search` reads more of a cold '
             f'index than `rg` reads of the tree ({issue(352)}). p50 ms over every question, '
             'cold:', '',
             *('  ' + line for line in table(
                 ['repository', '`codecite search`', '`rg -n`', '`git grep`'],
                 [[name(r), ms(p50(timed, r, 'codecite-search', 'cold')),
                   ms(p50(timed, r, 'rg-n', 'cold')),
                   ms(p50(timed, r, 'git-grep', 'cold'))] for r in large])),
             '', '- **Anything cold on a small repository.** Process start and opening the '
             f'index cost more than `git grep` scanning a small tree ({issue(353)}). p50 ms '
             'over every question, cold:', '',
             *('  ' + line for line in table(
                 ['repository', '`codecite def`', '`codecite search`', '`git grep`', '`rg -n`'],
                 [[name(r), ms(p50(timed, r, 'codecite-def', 'cold')),
                   ms(p50(timed, r, 'codecite-search', 'cold')),
                   ms(p50(timed, r, 'git-grep', 'cold')),
                   ms(p50(timed, r, 'rg-n', 'cold'))] for r in small])),
             '', '- **`codecite grep` against `rg`.** `codecite grep` scans the index\'s text '
             f'instead of the tree ({issue(351)}). p50 ms over every question:', '',
             *('  ' + line for line in table(
                 ['repository', '`codecite grep` warm', '`codecite grep` cold', '`rg -n` warm',
                  '`rg -n` cold'],
                 [[name(r), ms(p50(timed, r, 'codecite-grep', 'warm')),
                   ms(p50(timed, r, 'codecite-grep', 'cold')),
                   ms(p50(timed, r, 'rg-n', 'warm')),
                   ms(p50(timed, r, 'rg-n', 'cold'))] for r in large]))]
    return '\n'.join(lines) + '\n'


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
