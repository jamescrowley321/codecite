#!/usr/bin/env python3
"""What a one-token lookup costs an agent with each tool it might reach for (#335).

Subcommands: validate, prepare, measure, summarize. See README.md.
"""

import math
import os
from pathlib import Path
import statistics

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
