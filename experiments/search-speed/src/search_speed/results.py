"""The committed results: per-repository merges and the summary tables.

Every file under results/ holds rows per repository, so a run over some
repositories replaces only theirs, and summary.md is regenerated from the merged
calls rather than copied from one run.
"""

import json
import math
import statistics
from pathlib import Path

REPOS = ('blind-peer-review', 'codecite', 'identity-model', 'identity-stack',
         'terraform-provider-descope', 'keycloak', 'kubernetes', 'linux')
LARGE_REPOS = ('keycloak', 'kubernetes', 'linux')
SINGLE_CLASSES = ('exact-symbol', 'ambiguous-symbol', 'rare-term', 'broad-term', 'miss')
CLASSES = SINGLE_CLASSES + ('natural-language',)
# The tools, in table order. Each runs at the work tree's root.
TOOLS = ('rg-n', 'rg-l', 'git-grep', 'git-grep-l', 'zoekt', 'codecite-search', 'codecite-grep',
         'codecite-def', 'codegraph-query', 'codegraph-explore', 'semble', 'codanna', 'probe')
GREP_TOOLS = ('rg-n', 'rg-l', 'git-grep')
CODECITE_TOOLS = ('codecite-search', 'codecite-grep', 'codecite-def')
STATES = ('warm', 'hot', 'cold')


def repo_key(repo):
    order = {name: i for i, name in enumerate(REPOS)}
    return order.get(repo, len(order)), repo


def replace_repo_rows(rows, repos, new):
    """`rows` without any row of `repos`, plus `new`, ordered by repository (stable within)."""
    kept = [r for r in rows if r['repo'] not in set(repos)]
    return sorted(kept + list(new), key=lambda r: repo_key(r['repo']))


def read_jsonl(path):
    path = Path(path)
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def write_jsonl(path, rows):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(path.name + '.tmp')
    tmp.write_text(''.join(json.dumps(r, sort_keys=True) + '\n' for r in rows))
    tmp.replace(path)


def merge_jsonl(path, repos, new):
    """Replace `repos`' rows of a JSON-lines file (index.jsonl) with `new`."""
    write_jsonl(path, replace_repo_rows(read_jsonl(path), repos, new))


def merge_json_list(path, repos, new):
    """Replace `repos`' rows of a JSON list file (questions-check.json) with `new`."""
    path = Path(path)
    rows = json.loads(path.read_text()) if path.exists() else []
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(replace_repo_rows(rows, repos, new), indent=2) + '\n')


def calls_path(out, repo):
    return Path(out) / f'calls-{repo}.jsonl'


def replace_calls(out, repo, states, rows, tools=None):
    """Write one repository's calls: `rows` for `states` (and `tools`, if given), keeping its
    rows of other states and other tools."""
    path = calls_path(out, repo)
    kept = [r for r in read_jsonl(path) if r['state'] not in set(states)
            or (tools is not None and r['tool'] not in set(tools))]
    order = {s: i for i, s in enumerate(STATES)}
    merged = sorted(kept + list(rows), key=lambda r: order.get(r['state'], len(order)))
    write_jsonl(path, merged)


def merge_metadata(path, repo, entry, states, tools=None):
    """Set one repository's metadata entry. Rounds of states not measured now are kept, and
    so is what their steps recorded (`steps`: rounds completed, timed calls, where a step
    stopped). A run
    of a few `tools` keeps the other tools' versions, skip reasons and servers' peak RSS; the
    run-wide fields (when, load, quiet) are this run's. Servers' peak RSS is kept when the
    hot state is not measured now, and so is a "<tool> (<state>)" skip reason of a state not
    measured now: that state's rows are kept too, and it says where they stop."""
    path = Path(path)
    meta = json.loads(path.read_text()) if path.exists() else {}
    repos = meta.setdefault('repos', {})
    old = repos.get(repo) or {}
    rounds = {s: n for s, n in (old.get('rounds') or {}).items() if s not in set(states)}
    rounds.update(entry.get('rounds', {}))
    entry = dict(entry, rounds=rounds)
    steps = {s: v for s, v in (old.get('steps') or {}).items() if s not in set(states)}
    if steps or 'steps' in entry:
        entry['steps'] = dict(steps, **entry.get('steps', {}))
    if 'hot' not in states and 'server_peak_rss_kb' in old:
        entry['server_peak_rss_kb'] = old['server_peak_rss_kb']  # no server ran now
    other_states = tuple(f' ({s})' for s in STATES if s not in set(states))
    kept = {k: v for k, v in (old.get('skipped') or {}).items() if k.endswith(other_states)}
    if kept or 'skipped' in entry:
        entry['skipped'] = dict(kept, **entry.get('skipped', {}))
    if tools is not None:
        measured = set(tools)
        skipped = {k: v for k, v in (old.get('skipped') or {}).items()
                   if k.split(' (')[0] not in measured}
        entry.update(
            skipped=dict(skipped, **entry.get('skipped', {})),
            versions=dict(old.get('versions') or {}, **entry.get('versions', {})),
            server_peak_rss_kb=dict(old.get('server_peak_rss_kb') or {},
                                    **entry.get('server_peak_rss_kb', {})))
    repos[repo] = entry
    meta['repos'] = dict(sorted(repos.items(), key=lambda item: repo_key(item[0])))
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(meta, indent=2) + '\n')


def read_calls(out):
    calls = []
    for path in sorted(Path(out).glob('calls-*.jsonl')):
        calls += read_jsonl(path)
    return calls


# Statistics.
def p50(values):
    return statistics.median(values)


def p95(values):
    """Nearest rank, as experiments/fts-tuning/search_baseline.py."""
    ordered = sorted(values)
    return ordered[math.ceil(0.95 * len(ordered)) - 1]


def fmt_ms(value):
    return '—' if value is None else f'{value:.1f}'


def answered(call):
    """A call that answered: a failed call (recorded with `error`) has no latency to report."""
    return not call.get('error')


def p50_of(calls, tool, state, cls=None):
    ms = [c['ms'] for c in calls if c['tool'] == tool and c['state'] == state
          and (cls is None or c['class'] == cls) and answered(c)]
    return p50(ms) if ms else None


def scored(calls):
    """Whether these calls were scored for the right answer (#427 on); older ones were not."""
    return any('right' in c for c in calls)


def right_share(calls):
    """The share of calls whose first ten files held an answer, or None when none was scored."""
    marked = [c['right'] for c in calls if 'right' in c]
    return sum(marked) / len(marked) if marked else None


def fmt_share(value):
    return '—' if value is None else f'{value:.0%}'


def headline_table(mine):
    """Per (state, tool): calls, latency, output size and, once scored, the share right and
    the failures."""
    marks = scored(mine)
    extra = ' right | failed |' if marks else ''
    lines = ['| tool | state | calls | p50 ms | p95 ms | median bytes |' + extra,
             '| --- | --- | ---: | ---: | ---: | ---: |' + (' ---: | ---: |' if marks else '')]
    for state in STATES:
        for tool in TOOLS:
            rows = [c for c in mine if c['tool'] == tool and c['state'] == state]
            if not rows:
                continue
            ms = [c['ms'] for c in rows if answered(c)]
            # A failed hot call has no reply, so no size.
            sizes = [c['bytes'] for c in rows if c.get('bytes') is not None]
            size = f'{statistics.median(sizes):g}' if sizes else '—'
            line = (f'| {tool} | {state} | {len(rows)} | {fmt_ms(p50(ms) if ms else None)} | '
                    f'{fmt_ms(p95(ms) if ms else None)} | {size} |')
            if marks:
                failed = sum(not answered(c) for c in rows)
                line += f' {fmt_share(right_share(rows))} | {failed} |'
            lines.append(line)
    return lines


def right_table(mine):
    """The share of calls right per question class and tool, over every state."""
    tools = [t for t in TOOLS if any(c['tool'] == t for c in mine)]
    lines = ['| class | ' + ' | '.join(tools) + ' |',
             '| --- | ' + ' | '.join('---:' for _ in tools) + ' |']
    for cls in CLASSES:
        cells = [right_share([c for c in mine if c['tool'] == t and c['class'] == cls])
                 for t in tools]
        if all(cell is None for cell in cells):
            continue
        lines.append(f'| {cls} | ' + ' | '.join(fmt_share(c) for c in cells) + ' |')
    return lines


def index_table(index, repo):
    """Each tool's index of one repository: wall and CPU seconds, peak RSS and size on disk."""
    entry = index.get(repo) or {}
    if not entry:
        return []
    lines = ['| tool | seconds | CPU seconds | peak RSS MB | size MB |',
             '| --- | ---: | ---: | ---: | ---: |']
    for tool in TOOLS:
        row = entry.get(tool)
        if not row:
            continue
        if row.get('error'):
            lines.append(f"| {tool} | failed: {row['error'][:60]} | | | |")
            continue
        size = row.get('bytes')
        lines.append(f"| {tool} | {row['seconds']:g} | {row['cpu_seconds']:g} | "
                     f"{row['peak_rss_kb'] / 1024:,.0f} | "
                     f"{'—' if size is None else f'{size / 1e6:,.1f}'} |")
    return lines


def read_index(out):
    path = Path(out) / 'index.json'
    return json.loads(path.read_text()) if path.exists() else {}


def class_table(mine):
    """p50 ms per (question class, state) and tool; a dash where a tool has no such call."""
    tools = [t for t in TOOLS if any(c['tool'] == t for c in mine)]
    lines = ['| class | state | ' + ' | '.join(tools) + ' |',
             '| --- | --- | ' + ' | '.join('---:' for _ in tools) + ' |']
    for cls in CLASSES:
        for state in STATES:
            cells = [p50_of(mine, t, state, cls) for t in tools]
            if all(cell is None for cell in cells):
                continue
            lines.append(f'| {cls} | {state} | ' + ' | '.join(fmt_ms(c) for c in cells) + ' |')
    return lines


def grep_wins(mine):
    """Each (class, state) where rg or git grep has a lower p50 than every codecite command.
    rg and git grep have no hot state, so a hot codecite p50 is held to their warm one, their
    best case."""
    wins = []
    for cls in CLASSES:
        for state in STATES:
            ours = [(p50_of(mine, t, state, cls), t) for t in CODECITE_TOOLS]
            ours = [(ms, t) for ms, t in ours if ms is not None]
            if not ours:
                continue
            best_ms, best = min(ours)
            theirs_state = 'warm' if state == 'hot' else state
            theirs = [(t, p50_of(mine, t, theirs_state, cls)) for t in GREP_TOOLS]
            beat = [f'{t} {fmt_ms(ms)} ms' for t, ms in theirs if ms is not None and ms < best_ms]
            if beat:
                label = 'hot (rg and git grep warm)' if state == 'hot' else state
                wins.append(f"- {cls}, {label}: {', '.join(beat)}; "
                            f'best codecite {best} {fmt_ms(best_ms)} ms')
    return wins


def stopped_lines(skipped):
    """One line per tool that was skipped or stopped early, with why: a tool that stopped in
    an untimed round 0 (warm and hot have one) has no row in the tables above."""
    return [f'- {name}: {why}' for name, why in sorted((skipped or {}).items())]


def read_repos(out):
    path = Path(out) / 'metadata.json'
    return (json.loads(path.read_text()).get('repos') or {}) if path.exists() else {}


def read_skipped(out):
    """{repository: {tool or "<tool> (<state>)": why}} from metadata.json."""
    return {repo: entry.get('skipped') or {} for repo, entry in read_repos(out).items()}


def read_steps(out):
    """{repository: {'time_limit': seconds or None, 'steps': {state: what its step recorded}}}
    from metadata.json, for the repositories measured under a time limit or since steps were
    recorded; older entries have neither and are left out."""
    return {repo: dict(time_limit=entry.get('time_limit'), steps=entry['steps'])
            for repo, entry in read_repos(out).items() if entry.get('steps')}


def step_lines(record):
    """What each state's step reached, for a repository whose metadata says: the timed rounds
    completed against the cap, the timed calls, and where a step stopped. The table's `calls`
    column is what each number rests on; this says why it may be fewer than the cap."""
    if not record:
        return []
    limit = record.get('time_limit')
    lines = ['Timed rounds, completed of the most allowed' + (
        f' (the run had a {limit:g} s time limit, shared among its steps)' if limit else '')
        + ':', '']
    for state in STATES:
        step = record['steps'].get(state)
        if not step:
            continue
        line = (f"- {state}: {step.get('completed', '?')} of {step.get('rounds', '?')}, "
                f"{step.get('timed_calls', '?')} timed calls")
        if step.get('share_seconds') is not None and step.get('seconds') is not None:
            line += f" in {step['seconds']:g} of {step['share_seconds']:g} s"
        if step.get('tools'):
            line += f" ({', '.join(step['tools'])} only)"
        if step.get('stopped'):
            line += f"; {step['stopped']}"
        lines.append(line)
    return lines


def summarize_calls(calls, index=None, skipped=None, steps=None):
    """Markdown: per repository, a tool x state table (its `calls` column is how many timed
    calls each number rests on), what each state's step reached when the metadata says, the
    tools skipped or stopped early, the share right per class once scored, each tool's index
    cost, a per-class p50 table for each large repository, then where a grep tool beats
    codecite."""
    timed_calls = [c for c in calls if c['round'] > 0]
    repos = sorted({c['repo'] for c in timed_calls}, key=repo_key)
    lines = []
    for repo in repos:
        mine = [c for c in timed_calls if c['repo'] == repo]
        lines += [f'## {repo}', '', *headline_table(mine)]
        reached = step_lines((steps or {}).get(repo))
        if reached:
            lines += ['', *reached]
        stopped = stopped_lines((skipped or {}).get(repo))
        if stopped:
            lines += ['', 'Skipped or stopped early:', '', *stopped]
        if scored(mine):
            lines += ['', '### Share right by question class', '', *right_table(mine)]
        cost = index_table(index or {}, repo)
        if cost:
            lines += ['', '### Index', '', *cost]
        if repo in LARGE_REPOS:
            lines += ['', '### p50 ms by question class', '', *class_table(mine)]
        wins = grep_wins(mine)
        heading = 'Where rg or git grep has a lower p50 than every codecite command:'
        lines += ['', heading, '', *wins] if wins else ['', f'{heading} none.']
        lines.append('')
    return '\n'.join(lines)


SUMMARY_HEADER = ('# search-speed results\n\nGenerated by `uv run search-speed summarize` '
                  'from the calls-*.jsonl files beside it; see ../README.md.\n\n')


def write_summary(out):
    path = Path(out) / 'summary.md'
    path.write_text(SUMMARY_HEADER + summarize_calls(read_calls(out), read_index(out),
                                                    read_skipped(out), read_steps(out)))
    return path
