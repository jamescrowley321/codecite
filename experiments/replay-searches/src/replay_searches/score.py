"""Replay intents with the agent's own tools, and score every engine's ranking.

The agent's own tool is replayed as it ran: a Grep, grep, rg or git grep as
`rg -l` with the same pattern, paths and options; a Glob as a glob from its
path; a find as a match on file names; a Read as the one file it named. None
ranks: rg lists files in path order (Claude Code's Grep and Glob sort by
modification time, which a fresh checkout doesn't keep), so the rank of the
first labelled file is where the agent would meet it reading the list.

codecite and the history benchmark's grep ranking get the same query text,
the intent's words: a regex's escapes (`\\s`, `\\b`) and punctuation become
spaces, and a path or glob splits at `/`, `.`, `*`.
"""

import json
import re
import shutil
import subprocess
import sys
from fnmatch import fnmatchcase
from pathlib import Path

from replay_searches import shell

DEPTH = 10


def rg_program():
    """The rg in this project's environment (the pinned PyPI wheel), else PATH's."""
    scripts = str(Path(sys.executable).parent)
    found = shutil.which('rg', path=scripts) or shutil.which('rg')
    if not found:
        raise RuntimeError('rg not found: run through `uv run`')
    return found


def expand(paths, root):
    """The paths with the shell's globs expanded against the tree, as the
    agent's shell did; a glob that matches nothing stays as written."""
    out = []
    for p in paths:
        if any(c in p for c in '*?['):
            hits = sorted(h.relative_to(root).as_posix() for h in Path(root).glob(p))
            out += hits or [p]
        else:
            out.append(p)
    return out


def paths_exist(intent, root):
    """Whether every path the search names is in the tree. One that isn't is
    most often a relative path from a working directory the replay lost."""
    return all((Path(root) / p).exists() for p in expand(intent['paths'], root))


def in_file(intent, root):
    """Whether a search looks inside named files only, not for a file: a
    Grep, grep or find whose every path is a file."""
    if intent['kind'] == 'read':
        return False
    return all(p and (Path(root) / p).is_file() for p in expand(intent['paths'], root))


def agent_files(intent, root, rg=None):
    """The files the agent's own tool returns for this intent, in path order."""
    root = Path(root)
    kind = intent['kind']
    if kind == 'read':
        return [intent['pattern']] if (root / intent['pattern']).is_file() else []
    if kind in {'glob', 'bash-find'}:
        return names(intent, root)
    args = [rg or rg_program(), '--files-with-matches', '--sort', 'path', '--no-messages',
            '--no-config']
    pattern = intent['pattern']
    if intent['flavour'] == 'bre' and not intent['fixed']:
        pattern = shell.ere(pattern)
    if intent['flavour'] == 'pcre':
        args.append('--pcre2')
    if intent['ignore_case']:
        args.append('--ignore-case')
    if intent['word']:
        args.append('--word-regexp')
    if intent['fixed']:
        args.append('--fixed-strings')
    if intent.get('multiline'):
        args += ['--multiline', '--multiline-dotall']
    for glob in intent['globs']:
        args += ['--glob', glob]
    for type_ in intent['types']:
        args += ['--type', type_]
    args += ['--regexp', pattern, '--']
    args += [p or '.' for p in expand(intent['paths'], root)]
    out = subprocess.run(args, cwd=root, capture_output=True, text=True)
    if out.returncode not in (0, 1):
        return []
    files = (line.removeprefix('./') for line in out.stdout.splitlines())
    return sorted(dict.fromkeys(f for f in files if f))


def names(intent, root):
    """A Glob from its path, or a find's -name match, as the files it lists."""
    found = set()
    for base in intent['paths']:
        start = root / base
        if not start.is_dir():
            continue
        if intent['kind'] == 'glob':
            hits = (p for p in start.glob(intent['pattern']) if p.is_file())
        else:
            pattern = intent['pattern'].lower() if intent['ignore_case'] else intent['pattern']
            hits = (p for p in start.rglob('*') if p.is_file() and fnmatchcase(
                p.name.lower() if intent['ignore_case'] else p.name, pattern))
        found.update(p.relative_to(root).as_posix() for p in hits)
    return sorted(found)


def rank(files, labels):
    """The 1-based rank of the first labelled file, or None."""
    wanted = set(labels)
    return next((i + 1 for i, f in enumerate(files) if f in wanted), None)


def summary(ranks):
    """Recall@1, Recall@10, MRR and the share found at any depth."""
    n = len(ranks)
    if not n:
        return dict(n=0, recall_at_1=0.0, recall_at_10=0.0, found=0.0, mrr=0.0)
    return dict(
        n=n,
        recall_at_1=sum(r == 1 for r in ranks if r) / n,
        recall_at_10=sum(r <= DEPTH for r in ranks if r) / n,
        found=sum(r is not None for r in ranks) / n,
        mrr=sum(1 / r for r in ranks if r) / n,
    )


def query_text(intent):
    """The words codecite and the grep ranking search with."""
    text = intent['pattern']
    if intent['kind'] in {'grep', 'bash-grep'}:
        # Inline flags go; a class of one letter's two cases, `[Rr]`, is the letter.
        text = re.sub(r'\(\?[a-zA-Z]+\)', ' ', text)
        text = re.sub(r'\[([A-Za-z])([A-Za-z])\]',
                      lambda m: m[1] if m[1].lower() == m[2].lower() else m[0], text)
        text = re.sub(r'\\[A-Za-z]', ' ', text)
    return ' '.join(re.findall(r'[A-Za-z0-9_]+', text))


def queries_toml(corpus, queries):
    """A codecite-bench queries file: one query per (id, kind, text, labels),
    as a history class so it takes whole-file answers."""
    out = [f'corpus = {json.dumps(corpus)}', '']
    for qid, kind, text, labels in queries:
        out += ['[[query]]', f'id = {json.dumps(qid)}', f'class = "history-{kind}"',
                f'text = {json.dumps(text, ensure_ascii=False)}',
                f'answers = [{", ".join(json.dumps(label) for label in labels)}]', '']
    return '\n'.join(out)
