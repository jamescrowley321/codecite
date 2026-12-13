"""The deltas each repository replays, and the questions each delta changed, derived from git.

A repository's sequence starts at its pin (evals/history, or Keycloak's from
experiments/retrieval-generalization) and steps forward through real later commits on the
first-parent line, then through four uncommitted working-tree edits: add a function, rename
a symbol, delete a file, move a file. Every question is one symbol whose answer the delta
changed, found by the definition patterns of `defs.py` and `git grep` over the tree before
and after; no tool the benchmark times decides what is right:

- added: a name no file held before the delta, now defined in one to three files. Right when
  a defining file is among the first ten a tool returns.
- removed: a name defined before that no file holds after (a deleted file's, or a renamed
  symbol's old name). A file that held it before and is gone from the tree is stale:
  returning one is a stale hit. A file that still exists (a renamed symbol's, which now holds
  the new name) is not, since at file level a tool may return it for the new name.
- moved: a name defined only in a file the delta moved. The new path is the answer, the old
  path is stale.

Any path a tool returns that does not exist in the tree when it answers also counts as a
stale hit; that is checked at run time.

`deltas derive` writes labels.json; the run replays exactly what it records, so the edits and
commits are reproducible.
"""

import json
import os
import random
import re
import subprocess
from pathlib import Path

from deltas import defs

EXPERIMENT = Path(__file__).resolve().parents[2]
LABELS = EXPERIMENT / 'labels.json'
REPO_ROOT = EXPERIMENT.parent.parent
# How many commit deltas each repository replays, and how far along the first-parent line
# the derivation looks for them.
COMMITS = 6
SCAN = 80
# At most this many questions of each kind per delta, sampled with a fixed seed.
PER_KIND = 4
# A name shorter than this is too generic to ask about.
MIN_NAME = 5
# An added name defined in more files than this is not one new symbol.
MAX_DEFS = 3
EDITS = ('add', 'rename', 'delete', 'move')
# A renamed symbol's other mentions are rewritten too; above this many files it isn't picked.
RENAME_MAX_FILES = 6
CHOOSE_FROM = 300
TEMPLATES = {
    'python': ('reconcile_ledger_watermark',
               '\n\ndef {name}(value):\n    """Added by the deltas benchmark."""\n'
               '    return value\n'),
    'go': ('ReconcileLedgerWatermark',
           '\n// {name} was added by the deltas benchmark.\nfunc {name}(value int) int {{\n'
           '\treturn value\n}}\n'),
    'rust': ('reconcile_ledger_watermark',
             '\n/// Added by the deltas benchmark.\npub fn {name}(value: u32) -> u32 {{\n'
             '    value\n}}\n'),
    'ts': ('reconcileLedgerWatermark',
           '\n/** Added by the deltas benchmark. */\nexport function {name}(value) {{\n'
           '  return value;\n}}\n'),
    'java': ('reconcileLedgerWatermark',
             '\n    /** Added by the deltas benchmark. */\n    static int {name}(int value) {{\n'
             '        return value;\n    }}\n'),
}


class LabelError(Exception):
    pass


# A blob-less clone fetches blobs on checkout; a stalled fetch is abandoned after
# STALL seconds under 1 kB/s and tried again, up to TRIES times.
STALL = 30
TRIES = 3
GIT_ENV = dict(os.environ, GIT_HTTP_LOW_SPEED_LIMIT='1000', GIT_HTTP_LOW_SPEED_TIME=str(STALL))


def git(tree, *args, check=True):
    for attempt in range(1, TRIES + 1):
        result = subprocess.run(['git', '-C', str(tree), *args], capture_output=True,
                                text=True, errors='replace', env=GIT_ENV)
        if result.returncode == 0 or not check:
            return result.stdout
        if attempt == TRIES:
            raise LabelError(f'git {" ".join(args)} failed in {tree}: {result.stderr.strip()}')
    return result.stdout


def grep(tree, symbols, rev=None):
    """{symbol: (defining files, mentioning files)} for `symbols` in the work tree (with
    untracked files) or at `rev`. One `git grep -w -F` pass reads every line holding any of
    them."""
    symbols = sorted(set(symbols))
    out = {s: (set(), set()) for s in symbols}
    if not symbols:
        return out
    where = [rev] if rev else ['--untracked']
    result = subprocess.run(
        ['git', '-C', str(tree), 'grep', '-I', '-n', '-w', '-F', '--no-color',
         *[a for s in symbols for a in ('-e', s)], *where, '--'],
        capture_output=True, text=True, errors='replace')
    if result.returncode not in (0, 1):
        raise LabelError(f'git grep failed in {tree}: {result.stderr.strip()}')
    prefix = f'{rev}:' if rev else ''
    wanted = set(symbols)
    for row in result.stdout.splitlines():
        if prefix and row.startswith(prefix):
            row = row[len(prefix):]
        path, _, rest = row.partition(':')
        _number, _, text = rest.partition(':')
        present = defs.words(text) & wanted
        if not present:
            continue
        defined = set(defs.names(path, text))
        for s in present:
            out[s][1].add(path)
            if s in defined:
                out[s][0].add(path)
    return out


def askable(name):
    return len(name) >= MIN_NAME and not name.startswith('__')


def classify(before, after, moves=(), exists=None):
    """The questions a delta raises, by kind: `before` and `after` map each candidate name to
    (defining files, mentioning files); `moves` lists (old, new) paths the delta moved;
    `exists(path)` says whether a path is still in the tree after the delta."""
    out = {'added': [], 'removed': [], 'moved': []}
    moved_to = dict(moves)
    for name in sorted(before):
        if not askable(name):
            continue
        b_defs, b_mentions = before[name]
        a_defs, a_mentions = after[name]
        if not b_mentions and a_defs and len(a_defs) <= MAX_DEFS:
            out['added'].append(dict(symbol=name, answers=sorted(a_defs), stale=[]))
        elif b_defs and len(b_defs) <= MAX_DEFS and not a_mentions:
            gone = [p for p in sorted(b_mentions) if exists is None or not exists(p)]
            out['removed'].append(dict(symbol=name, answers=[], stale=gone))
        elif len(b_defs) == 1 and len(a_defs) == 1:
            old, new = next(iter(b_defs)), next(iter(a_defs))
            if moved_to.get(old) == new:
                out['moved'].append(dict(symbol=name, answers=[new], stale=[old]))
    return out


def sample(found, seed, per_kind=PER_KIND):
    """Up to `per_kind` questions of each kind, drawn with a fixed seed, as one list."""
    out = []
    for kind in ('added', 'removed', 'moved'):
        items = found[kind]
        picked = random.Random(f'{seed}/{kind}').sample(items, min(per_kind, len(items)))
        out += [dict(kind=kind, **q) for q in sorted(picked, key=lambda q: q['symbol'])]
    return out


def changed_paths(tree, a, b):
    """[(status, old path, new path)] between two commits, renames detected."""
    rows = []
    for line in git(tree, 'diff', '--name-status', '-M', a, b).splitlines():
        parts = line.split('\t')
        status = parts[0][0]
        old, new = (parts[1], parts[2]) if status in 'RC' else (parts[1], parts[1])
        rows.append((status, old, new))
    return rows


def has_commit(tree, rev):
    return subprocess.run(['git', '-C', str(tree), 'cat-file', '-e', f'{rev}^{{commit}}'],
                          capture_output=True).returncode == 0


def ensure_commit(tree, rev):
    """Fetch `rev` into a reused clone that lacks it (one cloned before the recorded tip)."""
    if has_commit(tree, rev):
        return
    git(tree, 'fetch', '-q', 'origin', check=False)
    if not has_commit(tree, rev):
        raise LabelError(f'{rev} is not in {tree}, even after a fetch from origin')


def checkout(tree, rev):
    """Put a work tree at `rev` with nothing else in it. On a blob-less clone this fetches the
    blobs it needs in one batch, where reading them one by one at a revision would fetch each
    on its own."""
    git(tree, 'checkout', '-q', '-f', '--detach', rev)
    git(tree, 'clean', '-q', '-fd')


def read_file(tree, path):
    path = Path(tree) / path
    return path.read_text(errors='replace') if path.is_file() else ''


def commit_questions(before_tree, after_tree, before, after, seed, per_kind=PER_KIND):
    """The questions of stepping from commit `before` (checked out in `before_tree`) to commit
    `after` (checked out in `after_tree`)."""
    rows = [r for r in changed_paths(after_tree, before, after)
            if defs.language(r[1]) or defs.language(r[2])]
    candidates = set()
    for status, old, new in rows:
        if status != 'A':
            candidates.update(defs.defined_in(old, read_file(before_tree, old)))
        if status != 'D':
            candidates.update(defs.defined_in(new, read_file(after_tree, new)))
    candidates = {c for c in candidates if askable(c)}
    moves = [(old, new) for status, old, new in rows if status == 'R']
    found = classify(grep(before_tree, candidates), grep(after_tree, candidates), moves,
                     exists=lambda p: (Path(after_tree) / p).exists())
    return sample(found, seed, per_kind)


def first_parent(tree, pin, tip):
    return git(tree, 'rev-list', '--first-parent', '--reverse', f'{pin}..{tip}').split()


def commit_deltas(tree, before_tree, repo, pin, tip, commits=COMMITS, scan=SCAN,
                  per_kind=PER_KIND):
    """Up to `commits` steps along the first-parent line after `pin`, each to the first later
    commit whose change since the last step raises a question. Commits that raise none are
    stepped over, as a pull of several commits would. `before_tree` is a second work tree of
    the same clone, kept at the last step."""
    out, last = [], pin
    checkout(before_tree, pin)
    for sha in first_parent(tree, pin, tip)[:scan]:
        if len(out) >= commits:
            break
        checkout(tree, sha)
        questions = commit_questions(before_tree, tree, last, sha, f'{repo}/{sha}', per_kind)
        if not questions:
            continue
        n = len(out) + 1
        spanned = len(git(tree, 'rev-list', '--first-parent', f'{last}..{sha}').split())
        subject = git(tree, 'log', '-1', '--format=%s', sha).strip()
        changed = len(changed_paths(tree, last, sha))
        out.append(dict(id=f'{repo}/c{n}', kind='commit', commit=sha, subject=subject,
                        commits=spanned, files_changed=changed,
                        questions=[dict(id=f'{repo}/c{n}/{q["kind"]}/{q["symbol"]}', **q)
                                   for q in questions]))
        last = sha
        checkout(before_tree, sha)
    return out


# Working-tree edits.

def tree_files(tree):
    """Tracked and untracked (not ignored) files that exist in the work tree, sorted."""
    listed = git(tree, 'ls-files', '-co', '--exclude-standard', '-z').split('\0')
    return sorted(p for p in set(listed) if p and (Path(tree) / p).is_file())


def main_language(files):
    counts = {}
    for f in files:
        lang = defs.language(f)
        if lang:
            counts[lang] = counts.get(lang, 0) + 1
    if not counts:
        raise LabelError('the tree holds no file in a language with definition patterns')
    return max(sorted(counts), key=lambda k: counts[k])


def read_source(path):
    """A source file's text. Bytes that are not UTF-8 survive a read and a write unchanged."""
    return Path(path).read_text(encoding='utf-8', errors='surrogateescape')


def write_source(path, text):
    Path(path).write_text(text, encoding='utf-8', errors='surrogateescape')


def apply_edit(tree, edit):
    """Make one recorded edit in the work tree. The run calls this too, so what is timed is
    exactly what was labelled."""
    tree = Path(tree)
    op = edit['op']
    if op == 'add':
        path = tree / edit['path']
        text = read_source(path)
        if edit.get('before_last_brace'):
            cut = text.rstrip().rfind('}')
            if cut < 0:
                raise LabelError(f"{edit['path']} has no closing brace to add before")
            text = text[:cut] + edit['text'] + text[cut:]
        else:
            text = text + edit['text']
        write_source(path, text)
    elif op == 'rename':
        pattern = re.compile(rf'(?<![\w$]){re.escape(edit["old"])}(?![\w$])')
        for rel in edit['paths']:
            path = tree / rel
            write_source(path, pattern.sub(edit['new'], read_source(path)))
    elif op == 'delete':
        (tree / edit['path']).unlink()
    elif op == 'move':
        (tree / edit['path']).rename(tree / edit['to'])
    else:
        raise LabelError(f'unknown edit {op}')


def file_names(tree, files):
    """{path: names it defines} for `files` in the work tree."""
    return {f: defs.defined_in(f, (Path(tree) / f).read_text(errors='replace')) for f in files}


def choose_edits(tree, repo, lang_files):
    """The four edits, chosen with fixed seeds from the files of the tree's main language.
    Each edit touches files no earlier one did."""
    rng = random.Random(f'{repo}/edits')
    order = sorted(lang_files)
    rng.shuffle(order)
    # The first CHOOSE_FROM files of the shuffle are enough to find four edits, and keep one
    # grep over their names small on a large tree.
    order = order[:CHOOSE_FROM]
    used, edits = set(), {}
    per_file = file_names(tree, order)
    all_names = sorted({n for ns in per_file.values() for n in ns if askable(n)})
    usage = grep(tree, all_names)

    # add: a new function in a file that defines something already.
    lang = defs.language(order[0])
    base, template = TEMPLATES[lang]
    name = base
    while grep(tree, [name])[name][1]:
        name += 'X'
    for f in order:
        # The Java template is not Kotlin, and a Kotlin file need not end in a brace.
        if per_file[f] and defs.language(f) == lang and Path(f).suffix.lower() != '.kt':
            edits['add'] = dict(op='add', path=f, symbol=name,
                                text=template.format(name=name),
                                before_last_brace=lang == 'java')
            used.add(f)
            break
    # rename: a symbol defined in one file, mentioned in a few, none of them used yet.
    for f in order:
        if f in used:
            continue
        picks = [n for n in per_file[f] if len(n) >= 8 and usage.get(n) and usage[n][0] == {f}
                 and len(usage[n][1]) <= RENAME_MAX_FILES and not usage[n][1] & used]
        if picks:
            old = sorted(picks)[0]
            new = old + ('_renamed' if '_' in old or old.islower() else 'Renamed')
            edits['rename'] = dict(op='rename', old=old, new=new,
                                   paths=sorted(usage[old][1]))
            used.update(usage[old][1])
            break
    # delete and move: a file whose own names nothing else mentions (delete) or defines
    # (move), so each raises a question.
    for op in ('delete', 'move'):
        for f in order:
            if f in used:
                continue
            if op == 'delete':
                ok = [n for n in per_file[f] if usage.get(n) and usage[n][1] == {f}]
            else:
                ok = [n for n in per_file[f] if usage.get(n) and usage[n][0] == {f}]
            if ok:
                if op == 'delete':
                    edits[op] = dict(op='delete', path=f)
                else:
                    p = Path(f)
                    edits[op] = dict(op='move', path=f, to=str(p.with_name('moved_' + p.name)))
                used.add(f)
                break
    return [edits[op] for op in EDITS if op in edits]


def edit_questions(tree, edit, seed, per_kind=PER_KIND):
    """Apply `edit` to the work tree and return the questions it raised."""
    if edit['op'] == 'add':
        candidates = {edit['symbol']}
    elif edit['op'] == 'rename':
        candidates = {edit['old'], edit['new']}
    else:
        path = edit['path']
        candidates = {n for n in defs.defined_in(path, (Path(tree) / path).read_text(
            errors='replace')) if askable(n)}
    before = grep(tree, candidates)
    apply_edit(tree, edit)
    after = grep(tree, candidates)
    moves = [(edit['path'], edit['to'])] if edit['op'] == 'move' else []
    return sample(classify(before, after, moves, exists=lambda p: (Path(tree) / p).exists()),
                  seed, per_kind)


def edit_deltas(tree, repo, start, per_kind=PER_KIND):
    """The working-tree edits on top of commit `start`, each with its questions. Leaves the
    tree edited; the caller resets it."""
    checkout(tree, start)
    files = tree_files(tree)
    lang = main_language(files)
    lang_files = [f for f in files if defs.language(f) == lang]
    out = []
    for edit in choose_edits(tree, repo, lang_files):
        n = len(out) + 1
        questions = edit_questions(tree, edit, f'{repo}/e{n}', per_kind)
        out.append(dict(id=f'{repo}/e{n}-{edit["op"]}', kind='edit', edit=edit,
                        questions=[dict(id=f'{repo}/e{n}/{q["kind"]}/{q["symbol"]}', **q)
                                   for q in questions]))
    return out


def derive_repo(tree, repo, pin, tip, commits=COMMITS, per_kind=PER_KIND):
    """One repository's whole sequence, from a clone at `tree` holding `pin` and `tip`. A
    second work tree of it, `<tree>-before`, holds the state before each step."""
    before_tree = Path(f'{tree}-before')
    if not before_tree.exists():
        git(tree, 'worktree', 'add', '-q', '--detach', str(before_tree), pin)
    steps = commit_deltas(tree, before_tree, repo, pin, tip, commits=commits,
                          per_kind=per_kind)
    last = steps[-1]['commit'] if steps else pin
    steps += edit_deltas(tree, repo, last, per_kind)
    checkout(tree, pin)
    return dict(pin=pin, tip=tip, deltas=steps)


def read(path=LABELS):
    path = Path(path)
    return json.loads(path.read_text()) if path.exists() else {}


def write(data, path=LABELS):
    """Replace the given repositories' entries, keeping every other one's."""
    path = Path(path)
    merged = {**read(path), **data}
    path.write_text(json.dumps(dict(sorted(merged.items())), indent=1, sort_keys=True) + '\n')
    return path


def questions(entry):
    return [q for d in entry['deltas'] for q in d['questions']]
