"""The labelled questions, read from the sets other benchmarks already froze. No new labels.

- history: evals/history/<repo>/queries.toml, 206 merged PRs' titles and issues on five
  small repositories; the answer is any file the PR changed.
- describe: evals/describe/<repo>/queries.toml, 200 plain-English questions on the same
  repositories at the same pins; the answer is the file that holds the behaviour.
- generic: experiments/retrieval-generalization/cases.json on Linux, Keycloak, Django,
  ripgrep and Excalidraw: its scored cases with an answer, split into `generic-symbol` (exact
  and qualified names, and one-word terms) and `generic-plain` (behaviour described in
  words). Its `path` cases (a path filter not every tool takes) and `no-result` cases (no
  file to find) are left out.
"""

import json
import tomllib
from dataclasses import dataclass, field
from pathlib import Path

from side_by_side import keywords as kw

EXPERIMENT = Path(__file__).resolve().parents[2]
REPO_ROOT = EXPERIMENT.parent.parent
HISTORY = REPO_ROOT / 'evals' / 'history'
DESCRIBE = REPO_ROOT / 'evals' / 'describe'
GENERIC = REPO_ROOT / 'experiments' / 'retrieval-generalization'
KEYWORDS = EXPERIMENT / 'keywords.json'

SMALL = ('blind-peer-review', 'codecite', 'identity-model', 'identity-stack',
         'terraform-provider-descope')
LARGE = ('django', 'ripgrep', 'excalidraw', 'keycloak', 'linux')
REPOS = SMALL + LARGE
SETS = ('history', 'describe', 'generic-symbol', 'generic-plain')
GENERIC_SYMBOL = {'exact', 'qualified'}
GENERIC_TERM = {'term'}
GENERIC_PLAIN = {'behaviour'}


@dataclass(frozen=True)
class Question:
    set: str
    repo: str
    id: str
    cls: str
    text: str
    answers: tuple[str, ...]
    # Whether the question is one symbol (codecite def takes it; grep matches whole words).
    symbol: bool = False
    keywords: tuple[str, ...] = field(default=())


@dataclass(frozen=True)
class Repo:
    name: str
    commit: str
    # Where to clone from: a local clone (history repositories, ~/repos/<name>) or a URL.
    source: str


def repos():
    """Every repository with its pin and where its clone comes from."""
    found = {}
    for name in SMALL:
        manifest = tomllib.loads((HISTORY / name / 'manifest.toml').read_text(encoding='utf-8'))
        found[name] = Repo(name, manifest['source'][0]['commit'],
                           str(Path.home() / '.cache' / 'codecite' / 'history' / name))
    corpora = tomllib.loads((GENERIC / 'corpora.toml').read_text(encoding='utf-8'))
    for entry in corpora['repo']:
        local = Path.home() / 'repos' / entry['name']
        source = str(local) if (local / '.git').exists() else entry['url']
        found[entry['name']] = Repo(entry['name'], entry['commit'], source)
    return found


def _toml_set(root, name):
    out = []
    for repo in SMALL:
        path = root / repo / 'queries.toml'
        for q in tomllib.loads(path.read_text(encoding='utf-8'))['query']:
            out.append(Question(name, repo, q['id'], q['class'], q['text'],
                                tuple(q['answers'])))
    return out


def _generic():
    out = []
    for case in json.loads((GENERIC / 'cases.json').read_text(encoding='utf-8'))['cases']:
        answers = tuple(dict.fromkeys(a['path'] for a in case['answers']))
        if not case['score'] or not answers:
            continue
        cls = case['class']
        if cls in GENERIC_SYMBOL or cls in GENERIC_TERM:
            name = 'generic-symbol'
        elif cls in GENERIC_PLAIN:
            name = 'generic-plain'
        else:
            continue
        out.append(Question(name, case['repo'], case['id'], cls, case['query'], answers,
                            symbol=cls in GENERIC_SYMBOL))
    return out


def raw_questions():
    """Every question, without keywords."""
    return _toml_set(HISTORY, 'history') + _toml_set(DESCRIBE, 'describe') + _generic()


def extract_keywords(questions):
    """{id: {...}} for keywords.json: each question's keywords by the rule in keywords.py."""
    out = {}
    for q in questions:
        words, symbol = kw.extract(q.text, symbol=q.symbol)
        first = q.text.strip().splitlines()[0] if q.text.strip() else ''
        out[q.id] = dict(set=q.set, repo=q.repo, question=first[:100], keywords=words,
                         symbol=symbol)
    return out


def load(path=KEYWORDS, sets=None, repos_=None):
    """Every question with its committed keywords. A question missing from keywords.json is
    an error: rerun `side-by-side keywords`. Keywords that no longer match the rule are caught
    by `side-by-side keywords --check` and its test, not here."""
    table = json.loads(Path(path).read_text(encoding='utf-8'))
    out = []
    for q in raw_questions():
        if sets and q.set not in sets:
            continue
        if repos_ and q.repo not in repos_:
            continue
        if q.id not in table:
            raise KeyError(f'{q.id} is not in {path}; run `side-by-side keywords`')
        out.append(Question(q.set, q.repo, q.id, q.cls, q.text, q.answers, q.symbol,
                            tuple(table[q.id]['keywords'])))
    return out
