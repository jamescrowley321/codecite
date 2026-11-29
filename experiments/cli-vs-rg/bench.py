#!/usr/bin/env python3
"""What a one-token lookup costs an agent with each tool it might reach for (#335).

Subcommands: validate, prepare, measure, summarize. See README.md.
"""

import argparse
import json
import math
import os
from pathlib import Path
import re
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


def validate_question(cls, counts):
    """The class rule on a question's counts, or None when it holds. `lines`/`files` come from
    `git grep -w -F` at the pin; `defs`/`def_files` from `codecite def`, absent for the frozen
    large-repository labels (already source-verified in experiments/fts-tuning/queries.json)."""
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
        return None if 1 <= lines <= 20 else f'{lines} lines, not 1-20'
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
            error = validate_question(q['class'], counts)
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
    args = parser.parse_args()
    args.func(args)


if __name__ == '__main__':
    main()
