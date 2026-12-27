"""The quick tier (#460): did a change make codecite faster or slower?

Two codecite binaries, base and head, time the same calls interleaved: each call runs once
with each binary, back to back, in an order that alternates from round to round, so both
arms see the same machine. That is what lets it run on a machine in use, with no wait for a
quiet one: a load swing lands on both arms of a pair, and the comparison is made pair by pair.

Only codecite's own commands are timed; rg, git grep and zoekt do not change between two
codecite binaries, and `run` measures them. Each arm has its own index, built by its
own binary, so a change to the index format is measured too.
"""

import json
import math
import os
import random
import statistics
import subprocess
import time
from dataclasses import dataclass
from pathlib import Path

from side_by_side import run as side_run
from side_by_side import tools

from search_speed import adapters, bench, labels, results

Hit = tools.Hit
TOOLS = results.CODECITE_TOOLS
LARGE_REPOS = results.LARGE_REPOS
# Warm on all of these; cold only on the small ones. Linux, and cold on a large repository,
# stay in `run --full`: one cold Linux call evicts ~90k files.
DEFAULT_REPOS = ('blind-peer-review', 'codecite', 'identity-model', 'identity-stack',
                 'terraform-provider-descope', 'keycloak', 'kubernetes')
DEFAULT_STATES = ('warm', 'cold')
STATES = ('warm', 'cold')
# A line is called faster or slower when the sign test over its pairs is below this and the
# median change is at least MIN_CHANGE; otherwise it is the same.
ALPHA = 0.01
MIN_CHANGE = 0.02
# Under this many matched pairs a line gets no verdict. Pairs made in the same round share
# the machine's state, so a handful can all lean one way by chance: the same binary as both
# arms once came out "slower" on 10 pairs (p = 0.002) and the same on every rerun.
MIN_PAIRS = 30


@dataclass
class Arm:
    name: str
    binary: Path
    run: Path
    programs: dict

    def context(self, repo, tree):
        return tools.Context(tree=Path(tree), corpus=repo, run=Path(self.run),
                             programs=self.programs)


def plan(repos, states):
    """(repository, state) in the order they run: every repository warm, then cold. With no
    repositories named, cold runs only on the small ones."""
    states = list(states or DEFAULT_STATES)
    named = bool(repos)
    repos = list(repos or DEFAULT_REPOS)
    out = []
    for state in STATES:
        if state not in states:
            continue
        for repo in repos:
            if state == 'cold' and not named and repo in LARGE_REPOS:
                continue
            out.append((repo, state))
    return out


def arm_order(repo, state, rnd, qid, tool):
    """Which binary goes first for one call in one round: drawn once per call, then flipped
    every round, so each goes first equally often."""
    first = random.Random(f'{repo}/{state}/{qid}/{tool}').random() < 0.5
    order = ['base', 'head'] if first else ['head', 'base']
    return order if rnd % 2 == 0 else order[::-1]


def parse(tool, out, tree):
    return adapters.ADAPTERS[tool].parse(out, tree)


def call(arm, repo, tree, q, tool, state, files, call_timeout=None):
    """One timed call with one arm's binary: the row's measurements and its error, if any."""
    ctx = arm.context(repo, tree)
    adapter = adapters.ADAPTERS[tool]
    evict = None
    if state == 'cold':
        evict = lambda: bench.evict_files(  # noqa: E731
            files + bench.index_files(tool, ctx) + [bench.binary(tool, ctx)])
    try:
        got = bench.run_call(bench.argv(tool, q, ctx), tree, adapter.env(ctx), evict,
                             timeout=call_timeout)
    except OSError as failure:
        return dict(ms=None, cpu_ms=None, rss_kb=None, bytes=None, exit=None), \
            [], f'could not run: {failure}'
    stdout = got.pop('stdout')
    stderr = got.pop('stderr')
    if got.pop('timed_out', False):
        return got, [], f'timed out after {call_timeout} s'
    error = bench.call_error(tool, q['class'], got['exit'], stderr)
    hits = []
    if error is None:
        try:
            hits = parse(tool, stdout, tree)
        except (ValueError, KeyError) as parse_error:
            error = f'unparsable output: {parse_error}'
    return got, hits, error


def calls(questions):
    """Every (question, tool) call one round makes, in question then tool order."""
    probe = bench.probe_context()
    return [(q, tool) for q in questions for tool in TOOLS
            if bench.argv(tool, q, probe) is not None]


def round_order(work, repo, state, rnd):
    """The round's calls shuffled with a fixed seed, so a load swing doesn't land on one tool."""
    shuffled = list(work)
    random.Random(f'{repo}/{state}/{rnd}').shuffle(shuffled)
    return shuffled


def score(row, q, hits, answers, error):
    """Put the call's score on its row: `right` when one of its first ten files is an answer
    (a miss: when it returns none), `answer_at` the answer's rank, `files` how many it listed.
    A failed call is not right, and its `error` says it failed."""
    found = tools.files(hits)
    right, at = labels.judge(found, q['rule'], answers) if error is None else (False, None)
    row.update(right=right, answer_at=at, files=len(found), error=error and error[:300])


def measure_state(repo, state, rounds, questions, tree, arms, emit, answers=None,
                  call_timeout=None):
    """One state's untimed round 0 and `rounds` timed rounds of every codecite call, each made
    by both arms back to back. A failed call is recorded on its row, never raised: a head
    that errors is a finding."""
    tree = Path(tree)
    answers = answers or {}
    files = list(bench.tree_files(tree)) if state == 'cold' else []
    if state == 'cold':
        # posix_fadvise can't drop a page not yet written back: a binary or
        # an index written moments ago would stay cached through every cold
        # call. Write everything back first.
        os.sync()
    work = calls(questions)
    for rnd in range(rounds + 1):
        bench.log(f'{repo}: {state} round {rnd}/{rounds}')
        for q, tool in round_order(work, repo, state, rnd):
            for name in arm_order(repo, state, rnd, q['id'], tool):
                got, hits, error = call(arms[name], repo, tree, q, tool, state, files,
                                        call_timeout)
                row = dict(repo=repo, id=q['id'], tool=tool, state=state, round=rnd,
                           arm=name, **{'class': q['class']}, **got)
                score(row, q, hits, answers.get(q['id'], set()), error)
                emit(row)


def run_plan(items, step, budget=None):
    """Run each (repository, state) until `budget` seconds have gone; returns those left."""
    start = time.monotonic()
    for i, item in enumerate(items):
        if budget and time.monotonic() - start > budget:
            left = list(items[i:])
            bench.log(f'over the {budget} s budget: {len(left)} left unmeasured')
            return left
        step(*item)
    return []


# --- statistics -----------------------------------------------------------------------------

def sign_test(faster, slower):
    """Two-sided exact sign test: the chance of a split at least this uneven if neither arm
    were faster. Ties are left out by the caller."""
    n = faster + slower
    if n == 0:
        return 1.0
    k = min(faster, slower)
    logs = [math.lgamma(n + 1) - math.lgamma(i + 1) - math.lgamma(n - i + 1) - n * math.log(2)
            for i in range(k + 1)]
    top = max(logs)
    tail = math.exp(top) * sum(math.exp(x - top) for x in logs)
    return min(1.0, 2 * tail)


def group_of(repo):
    return repo if repo in LARGE_REPOS else 'small'


def group_order(group):
    return 0 if group == 'small' else 1 + LARGE_REPOS.index(group)


def timed(rows):
    return [r for r in rows if r['round'] >= 1]


def summarize(rows):
    """One line per (group, state, tool): both arms' p50 over matched pairs, the median
    head/base ratio as a change, the sign test and a verdict. The small repositories are
    pooled; each large one stands alone."""
    by_key, errors = {}, {}
    for r in timed(rows):
        key = (group_of(r['repo']), r['state'], r['tool'])
        errors.setdefault(key, {'base': 0, 'head': 0})
        if r.get('error'):
            errors[key][r['arm']] += 1
        if r.get('ms') is not None and not r.get('error'):
            pair = (r['repo'], r['id'], r['round'])
            by_key.setdefault(key, {}).setdefault(pair, {})[r['arm']] = r['ms']
    lines = []
    for key in sorted(errors, key=lambda k: (group_order(k[0]), STATES.index(k[1]),
                                             TOOLS.index(k[2]))):
        pairs = [p for p in by_key.get(key, {}).values() if 'base' in p and 'head' in p]
        line = dict(group=key[0], state=key[1], tool=key[2], pairs=len(pairs),
                    errors=errors[key], base_p50=None, head_p50=None, change=None,
                    faster=0, slower=0, p=1.0, verdict='no pairs')
        if pairs:
            ratios = [p['head'] / p['base'] for p in pairs if p['base'] > 0]
            faster = sum(p['head'] < p['base'] for p in pairs)
            slower = sum(p['head'] > p['base'] for p in pairs)
            change = statistics.median(ratios) - 1 if ratios else 0.0
            p = sign_test(faster, slower)
            verdict = 'same'
            if len(pairs) < MIN_PAIRS:
                verdict = 'too few pairs'
            elif p < ALPHA and abs(change) >= MIN_CHANGE:
                verdict = 'faster' if change < 0 else 'slower'
            line.update(base_p50=statistics.median(p['base'] for p in pairs),
                        head_p50=statistics.median(p['head'] for p in pairs),
                        change=change, faster=faster, slower=slower, p=p, verdict=verdict)
        lines.append(line)
    return lines


def too_few(rows):
    """The lines with pairs but too few for a verdict, named."""
    return [f"{line['group']} {line['state']} {line['tool']} ({line['pairs']})"
            for line in summarize(rows) if line['verdict'] == 'too few pairs']


def no_pairs(rows):
    """The lines where no call worked with both binaries, named."""
    return [f"{line['group']} {line['state']} {line['tool']}"
            for line in summarize(rows) if line['verdict'] == 'no pairs']


def flips(rows):
    """Every call whose share of right answers differs between the arms."""
    rates = {}
    for r in timed(rows):
        key = (r['repo'], r['id'], r['tool'], r['state'])
        rates.setdefault(key, {}).setdefault(r['arm'], []).append(bool(r['right']))
    out = []
    for (repo, qid, tool, state), arms in sorted(rates.items()):
        if 'base' not in arms or 'head' not in arms:
            continue
        base = sum(arms['base']) / len(arms['base'])
        head = sum(arms['head']) / len(arms['head'])
        if base != head:
            out.append(dict(repo=repo, id=qid, tool=tool, state=state, base_right=base,
                            head_right=head))
    return out


def ms(value):
    return '–' if value is None else f'{value:.1f}'


def report(rows, meta):
    """The quick tier's report, as Markdown."""
    load = meta.get('load') or {}
    lines = [
        '# search-speed compare: base vs head',
        '',
        f"- **Wall time:** {meta['seconds']:.0f} s",
        f"- **Load (1, 5, 15 min):** start {fmt_load(load.get('start'))}, "
        f"end {fmt_load(load.get('end'))}",
    ]
    for name in ('base', 'head'):
        if meta.get(name):
            lines.append(f"- **{name}:** `{meta[name]['binary']}` ({meta[name]['version']})")
    if meta.get('unmeasured'):
        left = ', '.join(f'{r} {s}' for r, s in meta['unmeasured'])
        lines.append(f'- **Over budget, not measured:** {left}')
    lines += [
        '',
        f'p50 over matched pairs (round 0 left out). A line is faster or slower when the sign '
        f'test is under {ALPHA} and the median change is at least {MIN_CHANGE:.0%}. Under '
        f'{MIN_PAIRS} pairs a line gets no verdict.',
        '',
        '| Repositories | State | Tool | Base p50 ms | Head p50 ms | Change | Faster / slower '
        '| p | Verdict |',
        '| --- | --- | --- | --- | --- | --- | --- | --- | --- |',
    ]
    for line in summarize(rows):
        change = '–' if line['change'] is None else f"{line['change']:+.1%}"
        verdict = line['verdict']
        if verdict in ('faster', 'slower'):
            verdict = f'**{verdict}**'
        errs = line['errors']
        if errs['base'] or errs['head']:
            verdict += f" (errors: base {errs['base']}, head {errs['head']})"
        lines.append(f"| {line['group']} | {line['state']} | {line['tool']} | "
                     f"{ms(line['base_p50'])} | {ms(line['head_p50'])} | {change} | "
                     f"{line['faster']} / {line['slower']} | {line['p']:.2g} | {verdict} |")
    few = too_few(rows)
    if few:
        lines += ['', f'**No verdict on {len(few)} line(s): too few pairs.** A line needs '
                  f'{MIN_PAIRS} matched pairs, and these have fewer: '
                  f"{', '.join(few)}. A slowdown there would not show. Run more rounds "
                  '(`--rounds`, `--cold-rounds`) or more repositories.']
    if broken := no_pairs(rows):
        lines += ['', f'**No verdict on {len(broken)} line(s): no call worked with both '
                  f"binaries.** {', '.join(broken)}. Each failed call has its error in "
                  '`calls.jsonl`.']
    changed = flips(rows)
    lines += ['', '## Correctness', '']
    if not changed:
        lines.append('Every call is right as often with head as with base.')
    else:
        lines += ['| Repository | Question | Tool | State | Base right | Head right |',
                  '| --- | --- | --- | --- | --- | --- |']
        for f in changed:
            lines.append(f"| {f['repo']} | {f['id']} | {f['tool']} | {f['state']} | "
                         f"{f['base_right']:.0%} | {f['head_right']:.0%} |")
    return '\n'.join(lines) + '\n'


def fmt_load(values):
    return '–' if not values else ', '.join(f'{v:.1f}' for v in values)


def write(out, rows, meta):
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    with (out / 'calls.jsonl').open('w') as stream:
        for row in rows:
            stream.write(json.dumps(row, sort_keys=True) + '\n')
    (out / 'metadata.json').write_text(json.dumps(meta, indent=1, sort_keys=True) + '\n')
    (out / 'report.md').write_text(report(rows, meta))
    return out / 'report.md'


# --- preparing ------------------------------------------------------------------------------

def settle(tree):
    """Refuse a dirty tree, then settle it as `prepare` does before codecite indexes
    (side-by-side's `settle`, #461): nothing in the tree modified within RACY_SECONDS, then
    git's index refreshed."""
    tree = Path(tree)
    if bench.git('status', '--porcelain', cwd=tree):
        raise bench.BenchError(f'{tree} is dirty')
    side_run.settle(tree)


def index(arm, repo, tree):
    """Build `repo`'s index from scratch with this arm's own binary into its own data home,
    after `settle`. Never reused: an index built before git's index was last refreshed would
    send every check to git's full listing. Returns the seconds it took."""
    ctx = arm.context(repo, tree)
    for path in adapters.ADAPTERS['codecite-search'].index_paths(ctx):
        Path(path).unlink(missing_ok=True)
    start = time.monotonic()
    done = subprocess.run([str(arm.binary), 'index'], cwd=tree,
                          env=bench.codecite_env(arm.run), capture_output=True, text=True)
    if done.returncode != 0:
        raise bench.BenchError(f'{repo}: {arm.name} index failed: {done.stderr.strip()}')
    return time.monotonic() - start


def version(binary):
    done = subprocess.run([str(binary), '--version'], capture_output=True, text=True)
    return done.stdout.strip() or done.stderr.strip()


def compare(run, base, head, out, repos=None, states=None, rounds=5, cold_rounds=5,
            budget=900, call_timeout=60):
    """Index both arms, time every planned (repository, state) interleaved, and write the
    calls, metadata and report to `out`. Returns the report's path."""
    run = Path(run)
    data = bench.load_questions()
    items = plan(repos, states)
    arms = {name: Arm(name, Path(binary), run / 'compare' / name,
                      bench.resolve_tools(binary))
            for name, binary in (('base', base), ('head', head))}
    start = time.monotonic()
    meta = dict(load=dict(start=list(os.getloadavg())), machine=bench.machine(),
                rounds=dict(warm=rounds, cold=cold_rounds), plan=items, index={},
                **{n: dict(binary=str(a.binary), version=version(a.binary))
                   for n, a in arms.items()})
    rows, prepared = [], {}

    def step(repo, state):
        if repo not in prepared:
            entry = data['repos'][repo]
            tree = bench.make_tree(bench.clone_for(repo, entry), run, repo, entry['commit'])
            settle(tree)
            for arm in arms.values():
                seconds = index(arm, repo, tree)
                meta['index'].setdefault(repo, {})[arm.name] = round(seconds, 1)
                bench.log(f'{repo}: {arm.name} index {seconds:.1f} s')
            questions = bench.repo_questions(data, repo)
            prepared[repo] = (tree, questions, bench.resolve_answers(questions, tree))
        tree, questions, answers = prepared[repo]
        measure_state(repo, state, rounds if state == 'warm' else cold_rounds, questions,
                      tree, arms, rows.append, answers, call_timeout)

    meta['unmeasured'] = run_plan(items, step, budget)
    meta['seconds'] = round(time.monotonic() - start, 1)
    meta['load']['end'] = list(os.getloadavg())
    meta['too_few_pairs'] = too_few(rows)
    meta['no_pairs'] = no_pairs(rows)
    return write(out, rows, meta)
