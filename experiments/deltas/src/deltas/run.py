"""Replay each repository's deltas through every tool: index at the pin, then per delta ask
before the update, update, and ask again; finally time searches on the updated index and on a
fresh one of the same tree.

Rows go to results/calls-<repo>.jsonl, one per call or update:

- `type: query`, `phase: pre` (before the tool's update) or `post` (after it): the files the
  tool returned (first ten), which of them no longer exist, whether its stderr said the index
  was stale, and its wall time.
- `type: update`: one tool's update after one delta: wall time, CPU time, peak RSS, exit.
- `type: speed`, `state: pin` (fresh index at the pin), `deltas` (the same index after every
  delta) or `fresh` (rebuilt from scratch at the final tree): timed warm calls.

Process timing, the memory cap, the tool adapters and the quiet wait are side-by-side's.
"""

import json
import os
import random
import re
import subprocess
import time
import tomllib
from datetime import UTC, datetime
from pathlib import Path

from side_by_side import run as sbs
from side_by_side import tools

from deltas import labels as lb
from deltas import updates as up

EXPERIMENT = lb.EXPERIMENT
RESULTS = EXPERIMENT / 'results'
# The large repository and where its URL and pin live: retrieval-generalization's corpora.
LARGE = ('keycloak',)
CORPORA = lb.REPO_ROOT / 'experiments' / 'retrieval-generalization' / 'corpora.toml'
# The practical budget (#444): a first index past INDEX_BUDGET seconds, or an update past
# UPDATE_BUDGET, makes the tool "not practical at this size" for the repository, and it is
# skipped there from then on. A call past CALL_TIMEOUT is killed and scored as a failure.
INDEX_BUDGET = 600
UPDATE_BUDGET = 60
CALL_TIMEOUT = 60
# Questions timed per repository for search speed, drawn with a fixed seed.
SPEED_QUESTIONS = 20
STALE = re.compile(r'\bstale\b|out of date|outdated', re.I)

log = sbs.log


def default_run_dir():
    cache = os.environ.get('XDG_CACHE_HOME')
    base = Path(cache) if cache and Path(cache).is_absolute() else Path.home() / '.cache'
    return base / 'deltas'


def manifest_source(repo):
    """{url, commit} of a repository's pin, from the committed manifests: a large one's in
    retrieval-generalization's corpora.toml, a small one's in evals/history."""
    if repo in LARGE:
        found = [r for r in tomllib.loads(CORPORA.read_text())['repo'] if r['name'] == repo]
        if not found:
            raise lb.LabelError(f'{repo} is not in {CORPORA}')
        return found[0]
    manifest = lb.REPO_ROOT / 'evals' / 'history' / repo / 'manifest.toml'
    return tomllib.loads(manifest.read_text())['source'][0]


def source_of(repo):
    """The upstream URL a repository is cloned from, blob-less, so a checkout of a later
    commit fetches what it needs."""
    return manifest_source(repo)['url']


def pin_of(repo):
    return manifest_source(repo)['commit']


def prepare_tree(run_dir, repo, pin):
    """A private work tree at the pin: cloned once, blob-less, from the upstream URL, then
    reset to the pin with every untracked file removed. The tools' in-tree indexes are kept out
    of git's view, and so survive the reset."""
    tree = sbs.tree_dir(run_dir, repo)
    if not tree.exists():
        tree.parent.mkdir(parents=True, exist_ok=True)
        source = source_of(repo)
        log(f'{repo}: cloning {source}')
        lb.git(tree.parent, 'clone', '-q', '--no-checkout', '--filter=blob:none', source,
               str(tree))
    sbs.exclude(tree, sorted({w for a in tools.ADAPTERS.values() for w in a.writes}))
    lb.checkout(tree, pin)
    return tree


def apply_delta(tree, delta):
    if delta['kind'] == 'commit':
        lb.git(tree, 'checkout', '-q', '-f', '--detach', delta['commit'])
    else:
        lb.apply_edit(tree, delta['edit'])


def query_of(symbol):
    return tools.Query(text=symbol, keywords=(symbol,), symbol=symbol)


def ask(adapter, question, ctx, timeout=CALL_TIMEOUT):
    """One call for one question: the first ten files it returned, which of them are gone from
    the tree, and whether it said its index was stale."""
    cmd = adapter.argv(query_of(question['symbol']), ctx)
    row = dict(type='query', tool=adapter.name, id=question['id'], kind=question['kind'])
    try:
        got = sbs.measured(sbs.capped(cmd, adapter.memory_limit), ctx.tree, adapter.env(ctx),
                           timeout)
    except OSError as error:
        return dict(row, ms=None, files=[], missing=[], warned=False, error=str(error))
    out = got.stdout.decode(errors='replace')
    err = got.stderr.decode(errors='replace')
    row.update(ms=got.ms, rss_kb=got.rss_kb, exit=got.returncode, error=None)
    if got.timed_out:
        row['error'] = f'timed out after {timeout} s'
    elif not adapter.clean(got.returncode, err):
        row['error'] = f'exit {got.returncode}: {err.strip()[-300:]}'
    hits = []
    if row['error'] is None:
        try:
            hits = adapter.parse(out, ctx.tree)
        except (ValueError, KeyError) as error:
            row['error'] = f'unparsable output: {error}'
    found = tools.files(hits, tools.TOP)
    row.update(files=found, missing=[f for f in found if not (Path(ctx.tree) / f).exists()],
               warned=bool(STALE.search(err)),
               stderr=[ln[:240] for ln in err.strip().splitlines()[-3:]]
               if STALE.search(err) or row['error'] else [])
    return row


def update(name, ctx, budget=UPDATE_BUDGET):
    """Bring one tool's index up to date; its wall time, CPU time and peak RSS."""
    adapter = tools.ADAPTERS[name]
    row = dict(type='update', tool=name, kind=up.UPDATES[name].kind, ms=0.0, cpu_ms=0.0,
               rss_kb=0, error=None)
    for step in up.UPDATES[name].argv(adapter, ctx):
        left = None if budget is None else max(1.0, budget - row['ms'] / 1000)
        got = sbs.measured(step, ctx.tree, adapter.env(ctx), left)
        row['ms'] = round(row['ms'] + got.ms, 3)
        row['cpu_ms'] = round(row['cpu_ms'] + got.cpu_ms, 1)
        row['rss_kb'] = max(row['rss_kb'], got.rss_kb)
        if got.timed_out:
            row['error'] = f'over the {budget} s update budget'
            row['over_budget'] = True
            break
        if got.returncode != 0:
            row['error'] = f'exit {got.returncode}: ' + \
                got.stderr.decode(errors='replace').strip()[-300:]
            break
    return row


def speed(ctx, names, questions, state, rounds, timeout=CALL_TIMEOUT):
    """`rounds` timed warm calls of every (question, tool), shuffled, after one untimed warm-up
    call each."""
    rows = []
    work = [(q, tools.ADAPTERS[n]) for q in questions for n in names]
    for rnd in range(rounds + 1):
        order = list(work)
        random.Random(f'{ctx.corpus}/{state}/{rnd}').shuffle(order)
        for q, adapter in order:
            row = ask(adapter, q, ctx, timeout)
            if rnd:
                rows.append(dict(row, type='speed', state=state, round=rnd))
    return rows


def speed_questions(entry, count=SPEED_QUESTIONS):
    """The questions timed for search speed: every delta's, drawn with a fixed seed. Only the
    symbol matters for timing, so a removed symbol is timed too (a miss costs a search)."""
    qs = lb.questions(entry)
    return random.Random('speed').sample(qs, min(count, len(qs)))


def index_all(ctx, names, out, budget):
    """Build every tool's index from scratch with side-by-side's index step; {tool: why it
    can't run} for the ones that failed or ran past the budget. A tool that answers from
    another's index (codecite-def, codegraph-explore) has no index step of its own, so the
    index it reads is built too."""
    names = list(names) + [b for b in dict.fromkeys(up.base(n) for n in names)
                           if b not in names]
    status = sbs.index_repo(ctx, names, out, timeout=budget, fresh=True)
    for name, why in list(status.items()):
        if why and 'did not finish' in why:
            status[name] = f'not practical at this size: first index over {budget} s'
    return {k: v for k, v in status.items() if v}


def drop(names, status):
    return [n for n in names if not status.get(n) and not status.get(up.base(n))]


class Rows(list):
    """Rows tagged with their repository as they are added, so a replay that fails part way
    still hands back what it measured."""

    def __init__(self, repo):
        super().__init__()
        self.repo = repo

    def append(self, row):
        super().append(dict(row, repo=self.repo))

    def __iadd__(self, rows):
        for row in rows:
            self.append(row)
        return self


def replay(ctx, entry, names, status, rounds, out, update_budget=UPDATE_BUDGET,
           index_budget=INDEX_BUDGET, timeout=CALL_TIMEOUT, rows=None):
    """Every delta of one repository, then the speed comparison. Adds the rows to `rows` as
    they are measured, and returns it."""
    rows = Rows(ctx.corpus) if rows is None else rows
    live = drop(names, status)
    timed = speed_questions(entry)
    if rounds:
        log(f'{ctx.corpus}: speed at the pin, {len(timed)} questions x {len(live)} tools')
        rows += speed(ctx, live, timed, 'pin', rounds, timeout)
    for delta in entry['deltas']:
        apply_delta(ctx.tree, delta)
        log(f"{ctx.corpus}: {delta['id']} ({len(delta['questions'])} questions)")
        for q in delta['questions']:
            for name in live:
                rows.append(dict(ask(tools.ADAPTERS[name], q, ctx, timeout), phase='pre',
                                 delta=delta['id']))
        for name in up.updaters(live):
            row = dict(update(name, ctx, update_budget), delta=delta['id'])
            rows.append(row)
            log(f"{ctx.corpus}: {name} update {row['ms'] / 1000:.2f} s"
                + (f" ({row['error']})" if row['error'] else ''))
            if row.get('over_budget'):
                status[name] = f'not practical at this size: an update took over ' \
                    f'{update_budget} s'
        live = drop(live, status)
        for q in delta['questions']:
            for name in live:
                rows.append(dict(ask(tools.ADAPTERS[name], q, ctx, timeout), phase='post',
                                 delta=delta['id']))
    if rounds:
        log(f'{ctx.corpus}: speed after {len(entry["deltas"])} deltas')
        rows += speed(ctx, live, timed, 'deltas', rounds, timeout)
        sizes = {n: sbs.disk_bytes(tools.ADAPTERS[n].index_paths(ctx)) for n in live}
        rebuilt = Path(out) / 'final'
        rebuilt.mkdir(parents=True, exist_ok=True)
        failed = index_all(ctx, live, rebuilt, index_budget)
        status.update(failed)
        live = drop(live, status)
        log(f'{ctx.corpus}: speed on a fresh index of the same tree')
        rows += speed(ctx, live, timed, 'fresh', rounds, timeout)
        rows.append(dict(type='sizes', after_deltas=sizes))
    return rows


def write_rows(path, rows, names):
    """The tools run now replace their own rows, and their base tools' update rows (stored
    under the base's name); every other tool's stay. Index sizes merge per tool."""
    path = Path(path)
    kept = [json.loads(ln) for ln in path.read_text().splitlines() if ln.strip()] \
        if path.exists() else []
    bases = {up.base(n) for n in names}
    sizes = {}
    for r in kept + list(rows):
        if r.get('type') == 'sizes':
            sizes.update(r.get('after_deltas') or {})
    kept = [r for r in kept if r.get('type') != 'sizes' and r.get('tool') not in names
            and not (r.get('type') == 'update' and r.get('tool') in bases)]
    new = [r for r in rows if r.get('type') != 'sizes']
    if sizes:
        repo = next((r['repo'] for r in kept + new if 'repo' in r), None)
        new.append(dict(type='sizes', after_deltas=sizes, **({'repo': repo} if repo else {})))
    path.write_text(''.join(json.dumps(r, sort_keys=True) + '\n' for r in kept + new))


def write_meta(path, repo, meta, names):
    """One repository's run record. A partial re-run keeps the other tools' status, and lists
    every run with its tools and time."""
    path = Path(path)
    previous = (json.loads(path.read_text()) if path.exists() else {}).get(repo) or {}
    meta = dict(meta, tools={**(previous.get('tools') or {}), **meta['tools']})
    meta['runs'] = previous.get('runs', []) + [dict(tools=sorted(names),
                                                    measured_at=meta['measured_at'],
                                                    rounds=meta['rounds'])]
    sbs.merge_json(path, repo, meta)


def wait_for_unit(unit, poll=60):
    """Block while a systemd user unit (another timed run) is active."""
    if not unit:
        return
    while subprocess.run(['systemctl', '--user', 'is-active', '--quiet', unit]).returncode == 0:
        log(f'waiting for {unit} to finish')
        time.sleep(poll)


def run(run_dir, repo_names, tool_names, rounds, out=RESULTS, programs=None, wait=None,
        index_budget=INDEX_BUDGET, update_budget=UPDATE_BUDGET, timeout=CALL_TIMEOUT,
        after_unit=None):
    run_dir = sbs.own_run_dir(run_dir)
    out = Path(out)
    out.mkdir(parents=True, exist_ok=True)
    programs = programs or tools.resolve_programs(extra=sbs.EXTRA_BIN)
    data = lb.read()
    sbs.merge_json(out / 'versions.json', 'versions', sbs.versions(programs))
    for repo in repo_names:
        if repo not in data:
            raise sbs.RunError(f'{repo} has no labels; run `deltas derive --repo {repo}`')
        entry = data[repo]
        wait_for_unit(after_unit)
        quiet_record = wait() if wait else None
        tree = prepare_tree(run_dir, repo, entry['pin'])
        ctx = tools.Context(tree=tree, corpus=repo, run=Path(run_dir), programs=programs)
        status = {t: f'not installed: {tools.ADAPTERS[t].program}' for t in tool_names
                  if tools.ADAPTERS[t].program not in programs}
        pin_dir = out / 'pin'
        pin_dir.mkdir(parents=True, exist_ok=True)
        status.update(index_all(ctx, drop(tool_names, status), pin_dir, index_budget))
        started = datetime.now(UTC).isoformat(timespec='seconds')
        load_before = os.getloadavg()
        rows, failure = Rows(repo), None
        try:
            replay(ctx, entry, tool_names, status, rounds, out, update_budget, index_budget,
                   timeout, rows=rows)
        except BaseException as error:
            failure = error
            raise
        finally:
            # What was measured before a failure is kept, and the run is marked partial.
            write_rows(out / f'calls-{repo}.jsonl', rows, tool_names)
            meta = dict(measured_at=started, load_before=list(load_before),
                        load_after=list(os.getloadavg()), rounds=rounds, quiet=quiet_record,
                        machine=sbs.machine(), budgets=dict(index=index_budget,
                                                            update=update_budget,
                                                            call=timeout),
                        tools={t: status.get(t) or status.get(up.base(t)) for t in tool_names})
            if failure is not None:
                meta['partial'] = f'{type(failure).__name__}: {failure}'
            write_meta(out / 'metadata.json', repo, meta, tool_names)
        prepare_tree(run_dir, repo, entry['pin'])
        log(f'{repo}: done')
