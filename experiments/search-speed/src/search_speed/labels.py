"""The labelled answer of every one-token question, and whether a call's output holds it (#427).

Each question class has its own rule, derived from the pinned tree with `git grep` alone, so no
tool this benchmark times decides what counts as right:

- exact-symbol, ambiguous-symbol (`definition`): any file that defines the symbol, found by
  a per-language definition pattern on the lines `git grep -w -F` matches (`DEFINITIONS`),
  joined with the frozen source-verified answers of experiments/fts-tuning/queries.json where
  the question comes from there.
- rare-term, broad-term (`mentions`): any file holding the token as a word. A rare term's files
  are listed; a broad term's (thousands on Linux) are counted, and found again at run time.
- miss (`none`): right only when the tool returns no file.

The natural-language questions keep the labels of the sets they come from (evals/describe and
experiments/retrieval-generalization, through side-by-side's loader).

`search-speed label` writes labels.json; `validate` derives it again and refuses a run when the
committed file and the tree disagree.
"""

import json
import re
import subprocess
from pathlib import Path

EXPERIMENT = Path(__file__).resolve().parents[2]
LABELS = EXPERIMENT / 'labels.json'
FTS_QUERIES = EXPERIMENT.parent / 'fts-tuning' / 'queries.json'
# A call is right when one of the first TOP files it returns is an answer, as side-by-side.
TOP = 10
# Above this many files a `mentions` label keeps the count only.
LIST_AT_MOST = 200

# File extension -> language, for the definition patterns.
LANGUAGES = {
    '.go': 'go', '.py': 'python', '.pyi': 'python', '.rs': 'rust', '.java': 'java',
    '.kt': 'java', '.c': 'c', '.h': 'c', '.ts': 'ts', '.tsx': 'ts', '.js': 'ts', '.jsx': 'ts',
    '.mjs': 'ts', '.cjs': 'ts', '.mts': 'ts', '.cts': 'ts',
}
JAVA_MODIFIERS = ('public|protected|private|static|final|abstract|default|synchronized|native|'
                  'strictfp|override|open|suspend')
TS_MODIFIERS = 'public|private|protected|static|readonly|async|abstract|override|export|default|' \
    'declare|get|set'
# Per language, the patterns of a line that defines `{s}` (the escaped symbol). A line that
# only uses the symbol (a call, an import, a comment) matches none of them.
DEFINITIONS = {
    'go': [r'^\s*func\s+(\([^)]*\)\s*)?{s}\s*[\[(]', r'^\s*type\s+{s}\b',
           r'^\s*{s}\s+(struct|interface)\b', r'^\s*(var|const)\s+{s}\b'],
    'python': [r'^\s*(async\s+)?def\s+{s}\s*\(', r'^\s*class\s+{s}\b', r'^{s}\s*(:[^=]*)?='],
    'rust': [r'\b(fn|struct|enum|trait|type|const|static|mod|union)\s+{s}\b',
             r'\bmacro_rules!\s*{s}\b'],
    'java': [r'\b(class|interface|enum|record|@interface|object)\s+{s}\b',
             r'^\s*(?!return\b|new\b|throw\b|else\b|case\b)(@\w+(\([^)]*\))?\s+)*'
             rf'(({JAVA_MODIFIERS})\s+)*(<[^>]+>\s+)?[\w.$]+(<[^;=()]*>)?(\[\])*\s+{{s}}\s*\(',
             r'^\s*(({m})\s+)*fun\s+(<[^>]+>\s+)?([\w.]+\.)?{s}\s*\('.replace('{m}',
                                                                        JAVA_MODIFIERS)],
    'c': [r'^\s*(typedef\s+)?(struct|union|enum)\s+{s}\s*\{', r'^\s*#\s*define\s+{s}\b',
          r'^typedef\b.*\b{s}\s*;', r'^\}\s*{s}\s*;',
          r'^(?![\s#])([\w*]+[\s*]+)*{s}\s*\((?!.*;\s*$)'],
    'ts': [r'\b(function\*?|class|interface|type|enum|namespace)\s+{s}\b',
           r'\b(const|let|var)\s+{s}\b',
           rf'^\s*(({TS_MODIFIERS})\s+)*\*?{{s}}\s*(<[^>]*>)?\s*\([^;]*\)\s*(:[^=;]+)?\{{',
           rf'^\s*(({TS_MODIFIERS})\s+)*{{s}}\s*[:=]\s*(async\s*)?(function\b|\([^)]*\)\s*=>)'],
}


class LabelError(Exception):
    pass


def language(path):
    return LANGUAGES.get(Path(path).suffix.lower())


def defines(path, line, symbol):
    """Whether `line` of `path` defines `symbol`, by its language's patterns."""
    lang = language(path)
    if lang is None:
        return False
    escaped = re.escape(symbol)
    return any(re.search(p.replace('{s}', escaped), line) for p in DEFINITIONS[lang])


def seconds(left):
    """A git call's timeout: what `left()` says remains of a caller's time limit (it raises
    once none does), or None with no limit. A call still running then raises
    subprocess.TimeoutExpired."""
    return left() if left else None


def at_pin(repo_dir, commit, left=None):
    """Whether `repo_dir` is a work tree checked out at `commit` with no tracked file changed:
    then `git grep` reads the files, much faster on Linux than unpacking every object."""
    head = subprocess.run(['git', '-C', str(repo_dir), 'rev-parse', 'HEAD'], capture_output=True,
                          text=True, timeout=seconds(left)).stdout.strip()
    if head != commit:
        return False
    status = subprocess.run(['git', '-C', str(repo_dir), 'status', '--porcelain', '-uno'],
                            capture_output=True, text=True, timeout=seconds(left))
    return status.returncode == 0 and not status.stdout.strip()


def grep_at(repo_dir, commit, *args, worktree=False, left=None):
    """`git grep` at the pinned commit, one thread so a labelling pass stays small: over the
    work tree when `worktree` (one checked out at the pin), else over the commit's objects.
    Returns its output lines with any `<commit>:` prefix taken off."""
    rev = [] if worktree else [commit]
    cmd = ['git', '-C', str(repo_dir), 'grep', '--threads', '1', '-I', *args, *rev, '--']
    result = subprocess.run(cmd, capture_output=True, text=True, errors='replace',
                            timeout=seconds(left))
    if result.returncode not in (0, 1):
        raise LabelError(f'git grep failed in {repo_dir}: {result.stderr.strip()}')
    prefix = f'{commit}:'
    return [line[len(prefix):] if line.startswith(prefix) else line
            for line in result.stdout.splitlines()]


def definition_files(repo_dir, commit, symbol, worktree=False, left=None):
    """The files whose lines define `symbol`, sorted."""
    found = set()
    for row in grep_at(repo_dir, commit, '-n', '-w', '-F', '-e', symbol, worktree=worktree,
                       left=left):
        path, _, rest = row.partition(':')
        _number, _, text = rest.partition(':')
        if defines(path, text, symbol):
            found.add(path)
    return sorted(found)


def mention_files(repo_dir, commit, token, worktree=False, left=None):
    return sorted(grep_at(repo_dir, commit, '-l', '-w', '-F', '-e', token, worktree=worktree,
                          left=left))


def frozen_answers(path=FTS_QUERIES):
    """{question id: [answer paths]} from the frozen fts-tuning labels."""
    data = json.loads(Path(path).read_text())
    return {q['id']: [a['path'] for a in q.get('answers', [])]
            for corpus in data['corpora'].values() for q in corpus}


def derive(repo_dir, commit, question, frozen=None, worktree=False, left=None):
    """One question's label: its rule, its answer files (or their count) and where they came
    from."""
    cls, text = question['class'], question['text']
    if cls in ('exact-symbol', 'ambiguous-symbol'):
        files = definition_files(repo_dir, commit, text, worktree, left)
        source = 'definition pattern'
        extra = [p for p in (frozen or {}).get(question['id'], []) if p not in files]
        if (frozen or {}).get(question['id']):
            source += ' and fts-tuning'
        return dict(rule='definition', answers=sorted(files + extra), source=source)
    if cls in ('rare-term', 'broad-term'):
        files = mention_files(repo_dir, commit, text, worktree, left)
        label = dict(rule='mentions', files=len(files), source='git grep -l -w -F')
        if len(files) <= LIST_AT_MOST:
            label['answers'] = files
        return label
    if cls == 'miss':
        return dict(rule='none', answers=[], source='no file holds it')
    raise LabelError(f'unknown class {cls}')


def check(question, label):
    """Why a derived label can't be scored, or None. An exact symbol needs a defining file,
    an ambiguous one two, a term a file holding it, a miss none."""
    cls = question['class']
    count = label.get('files', len(label.get('answers', [])))
    if cls == 'exact-symbol' and count < 1:
        return 'no file defines it'
    if cls == 'ambiguous-symbol' and count < 2:
        return f'defined in {count} file(s), not 2 or more'
    if cls in ('rare-term', 'broad-term') and count < 1:
        return 'no file holds it'
    if cls == 'miss' and count:
        return f'{count} file(s) hold it'
    return None


def derive_all(data, repos, repo_dirs, frozen=None, left=None):
    """{id: label} for every one-token question of `repos`; `repo_dirs` maps a repository to a
    git directory holding its pinned commit. `left` holds every git call to a caller's time
    limit (`seconds`)."""
    frozen = frozen_answers() if frozen is None else frozen
    out = {}
    for repo in repos:
        entry = data['repos'][repo]
        worktree = at_pin(repo_dirs[repo], entry['commit'], left)
        for q in entry['questions']:
            out[q['id']] = dict(repo=repo, text=q['text'], **{'class': q['class']},
                                **derive(repo_dirs[repo], entry['commit'], q, frozen, worktree,
                                         left))
    return out


def read(path=LABELS):
    path = Path(path)
    return json.loads(path.read_text()) if path.exists() else {}


def write(labels, repos, path=LABELS):
    """Replace `repos`' labels in the file, keeping every other repository's."""
    path = Path(path)
    kept = {k: v for k, v in read(path).items() if v['repo'] not in set(repos)}
    merged = dict(sorted({**kept, **labels}.items()))
    path.write_text(json.dumps(merged, indent=1, sort_keys=True) + '\n')
    return path


def differences(committed, derived):
    """Where the committed labels and the tree disagree, as lines."""
    out = []
    for qid, label in derived.items():
        old = committed.get(qid)
        if old is None:
            out.append(f'{qid}: not in labels.json; run `search-speed label`')
            continue
        for key in ('rule', 'answers', 'files'):
            if old.get(key) != label.get(key):
                out.append(f'{qid}: committed {key} {old.get(key)!r:.120} but the tree gives '
                           f'{label.get(key)!r:.120}')
    return out


def answer_at(files, answers, top=TOP):
    """Position, from 1, of the first answer among the first `top` files, or None."""
    answers = set(answers)
    return next((i for i, f in enumerate(files[:top], 1) if f in answers), None)


def judge(files, rule, answers, top=TOP):
    """(right, answer_at) for the files one call returned, in order. `answers` is the set the
    rule names: definition or mention files; a `none` rule is right only on no file at all."""
    if rule == 'none':
        return (not files), None
    at = answer_at(files, answers, top)
    return at is not None, at
