#!/usr/bin/env python3
"""What a one-token lookup costs an agent with each tool it might reach for (#335).

Subcommands: validate, prepare, measure, summarize. See README.md.
"""

import argparse
import gzip
import json
import math
import os
from pathlib import Path
import random
import re
import shutil
import statistics
import subprocess
import sys
import time
import tomllib

HERE = Path(__file__).resolve().parent
REPO_ROOT = HERE.parent.parent
# Where each source's clone lives: the large repositories' own checkouts, and the history
# benchmark's clones (made by evals/history/run.sh).
CLONE_ROOTS = dict(local=Path.home() / 'repos', history=Path.home() / '.cache/codecite/history')
REPOS = ('blind-peer-review', 'codecite', 'identity-model', 'identity-stack',
         'terraform-provider-descope', 'keycloak', 'kubernetes', 'linux')
CLASSES = ('exact-symbol', 'ambiguous-symbol', 'rare-term', 'broad-term', 'miss')

# The tools, in table order. Each runs at the work tree's root.
TOOLS = ('rg-n', 'rg-l', 'git-grep', 'codecite-search', 'codecite-grep', 'codecite-def', 'codegraph')
DEF_CLASSES = {'exact-symbol', 'ambiguous-symbol', 'miss'}


def argv(tool, question, ctx):
    """The command line for one call, or None when the tool does not take this class."""
    text = question['text']
    builders = {
        'rg-n': lambda: [ctx['rg'], '-n', '-w', '-F', '--', text],
        'rg-l': lambda: [ctx['rg'], '-l', '-w', '-F', '--', text],
        'git-grep': lambda: ['git', 'grep', '-n', '-w', '-F', '--', text],
        'codecite-search': lambda: [ctx['binary'], 'search', ctx['corpus'], text],
        'codecite-grep': lambda: [ctx['binary'], 'grep', ctx['corpus'], '-F', text],
        'codecite-def': lambda: ([ctx['binary'], 'def', ctx['corpus'], text]
                                 if question['class'] in DEF_CLASSES else None),
        'codegraph': lambda: ['codegraph', 'query', text, '-p', str(ctx['tree'])],
    }
    return builders[tool]()


def ok_codes(tool):
    """Exit codes that mean the call worked. rg, git grep and codecite def exit 1 on no match."""
    return {0, 1} if tool in ('rg-n', 'rg-l', 'git-grep', 'codecite-def') else {0}


def p50(values):
    return statistics.median(values)


def p95(values):
    """Nearest rank, as experiments/fts-tuning/search_baseline.py."""
    ordered = sorted(values)
    return ordered[math.ceil(0.95 * len(ordered)) - 1]


def cold_files(tree, db, binary):
    """Every regular file a cold call may read: the work tree (with .git and .codegraph),
    the corpus database with its -wal and -shm, and the tool's binary. Symlinks are skipped."""
    for root, _dirs, files in os.walk(tree):
        for name in sorted(files):
            path = Path(root) / name
            if not path.is_symlink() and path.is_file():
                yield path
    if db is not None:
        db = Path(db)
        for path in (db, db.with_name(db.name + '-wal'), db.with_name(db.name + '-shm')):
            if path.is_file():
                yield path
    if binary is not None:
        yield Path(binary)


def load_questions(path=HERE / 'questions.json'):
    return json.loads(Path(path).read_text())


def validate_question(cls, counts, frozen=False):
    """The class rule on a question's counts, or None when it holds. `lines`/`files` come from
    `git grep -w -F` at the pin; `defs`/`def_files` from `codecite def`, absent for the frozen
    large-repository labels (already source-verified in experiments/fts-tuning/queries.json).
    A frozen rare term keeps the stratum it was drawn from there, 1-200 matches, so `frozen`
    widens the rare-term rule from 1-20 lines to 1-200."""
    lines = counts['lines']
    if cls == 'exact-symbol':
        if 'defs' in counts and counts['defs'] < 1:
            return 'no definition'
        return None if lines >= 1 else 'no matching line'
    if cls == 'ambiguous-symbol':
        if 'def_files' in counts and counts['def_files'] < 2:
            return f"defined in {counts['def_files']} file(s), not 2 or more"
        return None if lines >= 1 else 'no matching line'
    if cls == 'rare-term':
        top = 200 if frozen else 20
        return None if 1 <= lines <= top else f'{lines} lines, not 1-{top}'
    if cls == 'broad-term':
        return None if lines >= 200 else f'{lines} lines, fewer than 200'
    if cls == 'miss':
        return None if lines == 0 else f'{lines} lines, not 0'
    return f'unknown class {cls}'


# Run directory layout, shared by prepare, validate and measure.
def tree_dir(run, repo):
    return Path(run) / 'trees' / repo


def data_dir(run):
    return Path(run) / 'data'


def db_path(run, repo):
    return data_dir(run) / 'codecite' / f'{repo}.db'


def results_dir(run):
    return Path(run) / 'results'


def codecite_env(run):
    return dict(os.environ, XDG_DATA_HOME=str(data_dir(run)))


def grep_counts(tree, text):
    """Matching lines and files for `git grep -w -F` in the work tree."""
    result = subprocess.run(['git', 'grep', '-c', '-w', '-F', '--', text], cwd=tree,
                            capture_output=True, text=True)
    if result.returncode not in (0, 1):
        raise SystemExit(f'git grep failed in {tree}: {result.stderr.strip()}')
    per_file = [int(line.rsplit(':', 1)[1]) for line in result.stdout.splitlines()]
    return {'lines': sum(per_file), 'files': len(per_file)}


def def_counts(run, binary, repo, text):
    """Definitions and the files they sit in, from `codecite def --json`."""
    result = subprocess.run([str(binary), 'def', repo, text, '--json'], env=codecite_env(run),
                            capture_output=True, text=True)
    if result.returncode == 1 and not result.stdout.strip():
        return {'defs': 0, 'def_files': 0}
    if result.returncode != 0:
        raise SystemExit(f'codecite def failed for {repo} {text}: {result.stderr.strip()}')
    defs = json.loads(result.stdout)['results']
    files = {re.sub(r'#.*$', '', d['citation']) for d in defs}
    return {'defs': len(defs), 'def_files': len(files)}


def codegraph_env(run):
    """CodeGraph under the run's own HOME, quiet and offline, as retrieval-generalization does."""
    return dict(os.environ, HOME=str(Path(run) / 'home'), DO_NOT_TRACK='1',
                CODEGRAPH_NO_UPDATE_CHECK='1', CODEGRAPH_TELEMETRY='0', NO_COLOR='1')


def git(*args, cwd):
    return subprocess.run(['git', *args], cwd=cwd, check=True, capture_output=True,
                          text=True).stdout.strip()


def clone_for(repo, entry, roots=CLONE_ROOTS):
    return Path(roots[entry['source']]) / repo


def make_tree(clone, run, repo, commit):
    """A private work tree detached at `commit`, shared with `clone`'s objects, so CodeGraph's
    .codegraph/ and the cold runs' evictions never touch a primary checkout. Reused if present."""
    tree = tree_dir(run, repo)
    if tree.exists():
        head = git('rev-parse', 'HEAD', cwd=tree)
        if head != commit:
            raise SystemExit(f'{tree} is at {head}, not {commit}; remove it and rerun')
        return tree
    probe = subprocess.run(['git', 'cat-file', '-e', f'{commit}^{{commit}}'], cwd=clone,
                           capture_output=True)
    if probe.returncode != 0:
        raise SystemExit(f'{clone} lacks commit {commit}; fetch it first')
    tree.parent.mkdir(parents=True, exist_ok=True)
    git('clone', '-q', '--shared', '--no-checkout', str(clone), str(tree), cwd=tree.parent)
    git('checkout', '-q', '--detach', commit, cwd=tree)
    # CodeGraph writes .codegraph/ into the tree; keep it out of git's view (and codecite's).
    with (tree / '.git' / 'info' / 'exclude').open('a') as stream:
        stream.write('.codegraph/\n')
    return tree


def write_manifest(run, repo, tree, use):
    """A one-source local manifest; the corpus is named for the repository."""
    path = Path(run) / 'manifests' / f'{repo}.toml'
    path.parent.mkdir(parents=True, exist_ok=True)
    source = dict(kind='local', name=repo, path=str(tree), use=use)
    path.write_text(f'name = "{repo}"\n\n[[source]]\n' + ''.join(
        f'{key} = {json.dumps(value)}\n' for key, value in source.items()))
    return path


def local_uses():
    """The `use` of each large repository, from experiments/fts-tuning/corpora.toml."""
    corpora = tomllib.loads((REPO_ROOT / 'experiments/fts-tuning/corpora.toml').read_text())
    return {c['name']: c['use'] for c in corpora['corpus']}


def timed(cmd, **kwargs):
    start = time.monotonic()
    result = subprocess.run(cmd, capture_output=True, text=True, **kwargs)
    return result, round(time.monotonic() - start, 3)


def prepare(run, data, repos, roots=CLONE_ROOTS, binary=None, index=True):
    uses = local_uses()
    out = results_dir(run)
    for repo in repos:
        entry = data['repos'][repo]
        tree = make_tree(clone_for(repo, entry, roots), run, repo, entry['commit'])
        manifest = write_manifest(run, repo, tree, uses.get(repo, 'adapt'))
        if not index:
            continue
        env = dict(codecite_env(run), XDG_CACHE_HOME=str(Path(run) / 'cache'))
        fresh = not db_path(run, repo).exists()
        print(f'{repo}: codecite index', flush=True)
        cc, cc_s = timed([str(binary), 'index', repo, '--manifest', str(manifest)], env=env)
        if cc.returncode != 0:
            raise SystemExit(f'{repo}: codecite index failed: {cc.stderr.strip()}')
        print(f'{repo}: codegraph init', flush=True)
        cg, cg_s = timed(['codegraph', 'init', '--yes', str(tree)], env=codegraph_env(run))
        if cg.returncode != 0:
            raise SystemExit(f'{repo}: codegraph init failed: {cg.stderr.strip()}')
        if git('status', '--porcelain', cwd=tree):
            raise SystemExit(f'{tree} is dirty after indexing')
        out.mkdir(parents=True, exist_ok=True)
        record = dict(repo=repo, commit=entry['commit'], codecite_seconds=cc_s,
                      codegraph_seconds=cg_s, database_bytes=db_path(run, repo).stat().st_size)
        record['fresh'] = fresh
        # One row per repository: a rerun replaces it (and is marked not fresh).
        log = out / 'index.jsonl'
        rows = [r for r in (log.read_text().splitlines() if log.exists() else [])
                if json.loads(r)['repo'] != repo]
        log.write_text(''.join(r + '\n' for r in rows + [json.dumps(record, sort_keys=True)]))
        print(f'{repo}: codecite {cc_s} s, codegraph {cg_s} s', flush=True)


def cmd_prepare(args):
    binary = args.binary.resolve(strict=True) if args.index else None
    prepare(args.run_dir.resolve(), load_questions(), args.repo or REPOS, binary=binary,
            index=args.index)


def cmd_validate(args):
    data = load_questions()
    checks, failures = [], []
    for repo in args.repo or REPOS:
        entry = data['repos'][repo]
        tree = tree_dir(args.run_dir, repo)
        for q in entry['questions']:
            counts = grep_counts(tree, q['text'])
            symbol = q['class'] in ('exact-symbol', 'ambiguous-symbol')
            if entry['source'] == 'history' and symbol:
                counts.update(def_counts(args.run_dir, args.binary, repo, q['text']))
            error = validate_question(q['class'], counts, frozen=entry['source'] == 'local')
            checks.append(dict(repo=repo, id=q['id'], text=q['text'], error=error,
                               **{'class': q['class']}, **counts))
            if error:
                failures.append(f"{repo} {q['id']} ({q['class']}, {q['text']}): {error}")
    out = results_dir(args.run_dir)
    out.mkdir(parents=True, exist_ok=True)
    (out / 'questions-check.json').write_text(json.dumps(checks, indent=2) + '\n')
    for failure in failures:
        print(failure, file=sys.stderr)
    if failures:
        raise SystemExit(f'{len(failures)} question(s) fail their class rule')
    print(f'{len(checks)} questions hold their class rules')


# Measuring.
GREP_TOOLS = ('rg-n', 'rg-l', 'git-grep')
CODECITE_TOOLS = ('codecite-search', 'codecite-grep', 'codecite-def')
STATES = ('warm', 'cold')


def pairs(questions):
    """Every (question, tool) call one round makes, in question then tool order."""
    probe = dict(rg='rg', binary='codecite', corpus='c', tree='t')
    return [(q, tool) for q in questions for tool in TOOLS if argv(tool, q, probe) is not None]


def round_order(calls, repo, state, rnd):
    """The round's calls shuffled with a fixed seed, so a load swing doesn't land on one tool."""
    shuffled = list(calls)
    random.Random(f'{repo}/{state}/{rnd}').shuffle(shuffled)
    return shuffled


def evict_files(paths):
    """Drop each file's pages from the page cache; returns how many files it reached."""
    reached = 0
    for path in paths:
        try:
            fd = os.open(path, os.O_RDONLY)
        except FileNotFoundError:
            continue
        try:
            os.posix_fadvise(fd, 0, 0, os.POSIX_FADV_DONTNEED)
            reached += 1
        finally:
            os.close(fd)
    return reached


def run_call(cmd, cwd, env, evict):
    """One timed call: wall milliseconds around the whole process, start included."""
    if evict is not None:
        evict()
    start = time.monotonic()
    result = subprocess.run(cmd, cwd=cwd, env=env, capture_output=True)
    ms = (time.monotonic() - start) * 1000
    return dict(ms=round(ms, 3), bytes=len(result.stdout), lines=result.stdout.count(b'\n'),
                exit=result.returncode, stderr=result.stderr.decode(errors='replace').strip())


def tool_binary(tool, ctx):
    """The executable a cold call of `tool` loads, resolved through symlinks."""
    name = {'rg-n': ctx['rg'], 'rg-l': ctx['rg'], 'git-grep': 'git',
            'codegraph': 'codegraph'}.get(tool, ctx['binary'])
    found = shutil.which(str(name))
    return Path(found).resolve() if found else None


def versions(ctx):
    def first_line(cmd):
        result = subprocess.run(cmd, capture_output=True, text=True)
        lines = (result.stdout or result.stderr).strip().splitlines()
        return lines[0] if lines else f'(no version output, exit {result.returncode})'
    return dict(rg=first_line([ctx['rg'], '--version']), git=first_line(['git', '--version']),
                codecite=first_line([ctx['binary'], '--version']),
                codegraph=first_line(['codegraph', '--version']))


def calls_path(run, repo):
    return results_dir(run) / f'calls-{repo}.jsonl'


def measure(run, data, repos, binary, rg, rounds, cold_rounds, states):
    out = results_dir(run)
    out.mkdir(parents=True, exist_ok=True)
    meta_path = out / 'metadata.json'
    meta = json.loads(meta_path.read_text()) if meta_path.exists() else {'repos': {}}
    for repo in repos:
        entry = data['repos'][repo]
        tree = tree_dir(run, repo)
        ctx = dict(rg=rg, binary=str(binary), corpus=repo, tree=tree)
        meta['versions'] = versions(ctx)
        envs = dict(codecite=codecite_env(run), codegraph=codegraph_env(run), other=os.environ)
        work = pairs(entry['questions'])
        path = calls_path(run, repo)
        # A rerun of a state replaces that state's rows.
        kept = [line for line in (path.read_text().splitlines() if path.exists() else [])
                if json.loads(line)['state'] not in states]
        path.write_text(''.join(line + '\n' for line in kept))
        load_before = os.getloadavg()
        with path.open('a') as stream:
            for state in states:
                tree_files = list(cold_files(tree, db_path(run, repo), None)) if state == 'cold' else []
                timed_rounds = rounds if state == 'warm' else cold_rounds
                for rnd in range(timed_rounds + 1):
                    print(f'{repo}: {state} round {rnd}/{timed_rounds}', flush=True)
                    for q, tool in round_order(work, repo, state, rnd):
                        cmd = argv(tool, q, ctx)
                        env = envs['codecite' if tool.startswith('codecite') else
                                   'codegraph' if tool == 'codegraph' else 'other']
                        evict = None
                        if state == 'cold':
                            files = tree_files + [b for b in [tool_binary(tool, ctx)] if b]
                            evict = lambda files=files: evict_files(files)
                        got = run_call(cmd, tree, env, evict)
                        if got['exit'] not in ok_codes(tool):
                            raise SystemExit(f"{repo}: exit {got['exit']} from {cmd}: {got['stderr']}")
                        del got['stderr']
                        row = dict(repo=repo, id=q['id'], tool=tool, state=state, round=rnd,
                                   **{'class': q['class']}, **got)
                        stream.write(json.dumps(row, sort_keys=True) + '\n')
        meta['repos'][repo] = dict(commit=entry['commit'], load_before=load_before,
                                   load_after=os.getloadavg(), rounds=rounds,
                                   cold_rounds=cold_rounds)
        meta_path.write_text(json.dumps(meta, indent=2, sort_keys=True) + '\n')


def fmt_ms(value):
    return f'{value:.1f}'


def summarize_calls(calls):
    """Markdown: per repository, a tool x state table, then where a grep tool beats codecite."""
    timed_calls = [c for c in calls if c['round'] > 0]
    order = {name: i for i, name in enumerate(REPOS)}
    repos = sorted({c['repo'] for c in timed_calls}, key=lambda r: (order.get(r, len(order)), r))
    lines = []
    for repo in repos:
        mine = [c for c in timed_calls if c['repo'] == repo]
        lines += [f'## {repo}', '',
                  '| tool | state | calls | p50 ms | p95 ms | median bytes |',
                  '| --- | --- | ---: | ---: | ---: | ---: |']
        for state in STATES:
            for tool in TOOLS:
                rows = [c for c in mine if c['tool'] == tool and c['state'] == state]
                if not rows:
                    continue
                ms = [c['ms'] for c in rows]
                size = statistics.median(c['bytes'] for c in rows)
                lines.append(f'| {tool} | {state} | {len(rows)} | {fmt_ms(p50(ms))} | '
                             f'{fmt_ms(p95(ms))} | {size:g} |')
        wins = []
        for cls in CLASSES:
            for state in STATES:
                def p50_of(tool):
                    ms = [c['ms'] for c in mine
                          if c['tool'] == tool and c['class'] == cls and c['state'] == state]
                    return p50(ms) if ms else None
                ours = [(p50_of(t), t) for t in CODECITE_TOOLS if p50_of(t) is not None]
                if not ours:
                    continue
                best_ms, best = min(ours)
                theirs = [f'{t} {fmt_ms(p50_of(t))} ms' for t in GREP_TOOLS
                          if p50_of(t) is not None and p50_of(t) < best_ms]
                if theirs:
                    wins.append(f"- {cls}, {state}: {', '.join(theirs)}; "
                                f'best codecite {best} {fmt_ms(best_ms)} ms')
        heading = 'Where rg or git grep has a lower p50 than every codecite command:'
        lines += ['', heading, '', *wins] if wins else ['', f'{heading} none.']
        lines.append('')
    return '\n'.join(lines)


def read_calls(run):
    calls = []
    for path in sorted(results_dir(run).glob('calls-*.jsonl*')):
        opener = gzip.open if path.suffix == '.gz' else open
        with opener(path, 'rt') as stream:
            calls += [json.loads(line) for line in stream if line.strip()]
    return calls


def cmd_measure(args):
    states = [args.state] if args.state else list(STATES)
    measure(args.run_dir.resolve(), load_questions(), args.repo or REPOS,
            args.binary.resolve(strict=True), args.rg, args.rounds, args.cold_rounds, states)


def cmd_summarize(args):
    text = '# cli-vs-rg results\n\nGenerated by `bench.py summarize`; see README.md.\n\n'
    path = results_dir(args.run_dir) / 'summary.md'
    path.write_text(text + summarize_calls(read_calls(args.run_dir)))
    print(f'wrote {path}')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest='command', required=True)
    p = sub.add_parser('validate', help='check every question against its class rule')
    p.add_argument('run_dir', type=Path)
    p.add_argument('--binary', type=Path, required=True)
    p.add_argument('--repo', action='append', choices=REPOS)
    p.set_defaults(func=cmd_validate)
    p = sub.add_parser('prepare', help='work trees, manifests and both indexes')
    p.add_argument('run_dir', type=Path)
    p.add_argument('--binary', type=Path, required=True)
    p.add_argument('--repo', action='append', choices=REPOS)
    p.add_argument('--no-index', dest='index', action='store_false',
                   help='work trees and manifests only')
    p.set_defaults(func=cmd_prepare)
    p = sub.add_parser('measure', help='time every tool on every question, warm and cold')
    p.add_argument('run_dir', type=Path)
    p.add_argument('--binary', type=Path, required=True)
    p.add_argument('--rg', default=os.environ.get('RG', 'rg'))
    p.add_argument('--repo', action='append', choices=REPOS)
    p.add_argument('--rounds', type=int, default=10, help='timed warm rounds')
    p.add_argument('--cold-rounds', type=int, default=5, help='timed cold rounds')
    p.add_argument('--state', choices=STATES, help='one state only (default both)')
    p.set_defaults(func=cmd_measure)
    p = sub.add_parser('summarize', help='write results/summary.md from the calls')
    p.add_argument('run_dir', type=Path)
    p.set_defaults(func=cmd_summarize)
    args = parser.parse_args()
    args.func(args)


if __name__ == '__main__':
    main()
