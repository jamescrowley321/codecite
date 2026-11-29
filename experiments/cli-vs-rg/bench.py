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

HERE = Path(__file__).resolve().parent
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
    args = parser.parse_args()
    args.func(args)


if __name__ == '__main__':
    main()
