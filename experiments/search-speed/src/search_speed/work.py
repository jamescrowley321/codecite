"""Questions shaped like real work (#498, #500): implement a feature, find a conformance gap,
plan a refactor, ask a question about the code.

`work/questions.json` holds 30 questions on Keycloak at the pin `questions.json` uses. Each
comes from one commit made after the pin, and its label is that commit's file list under one
rule (`label`): no label is a tool's output. `work/queries.json` holds one query per tool and
question, written once from the question text alone (`work/QUERIES.md`) and frozen by
`QUERIES_SHA256`.

`search-speed score --set work` makes one call per tool and question and scores it with its
job's metric, at file level:

- feature: the share of the answer files in the first ten files returned;
- conformance, question: the reciprocal rank of the first answer file, in those ten;
- refactor: recall over every answer file, with no cutoff.

Every tool is scored on the same thing: its first ten distinct files, or for a refactor every
file. `codecite search` prints results, and several can sit in one file, so it is asked for
the most the corpus allows and its list is cut to ten files like the others'.

`rg -l` and `git grep -l` print files in path order, not by relevance, so their rank-aware
scores are the expected value over every ordering of the set they returned. A call that failed
is a failure, reported as one and left out of every mean. Nothing here is timed, and a second
run writes the same files.
"""

import hashlib
import json
import math
import random
import re
import statistics
import subprocess
import time
from pathlib import Path

from side_by_side import tools

from search_speed import adapters, bench, paired, results

WORK = bench.EXPERIMENT / 'work'
QUESTIONS = WORK / 'questions.json'
QUERIES = WORK / 'queries.json'
# queries.json is frozen: it was written once, without sight of the labels. A changed file is
# refused until this is changed with it, in a commit that says why.
QUERIES_SHA256 = '733497e2f15b3c1a068897ad89c1c493f8b8961c40b4baaa038fdc2b772ad2a9'

JOBS = ('feature', 'conformance', 'refactor', 'question')
TITLES = {'feature': 'Implement a feature', 'conformance': 'Find a conformance gap',
          'refactor': 'Plan a refactor', 'question': 'Ask a question about the code'}
METRICS = {'feature': 'share of the answer files in the first 10 files',
           'conformance': 'reciprocal rank of the first answer file',
           'refactor': 'recall over every answer file',
           'question': 'reciprocal rank of the first answer file'}
SHORT = {'feature': 'share in first 10', 'conformance': 'reciprocal rank',
         'refactor': 'recall', 'question': 'reciprocal rank'}
TOP = 10
NEAR = 5
# `codecite search` prints at most the corpus's `max_results`, 50 in a prepared corpus.
# Every job asks for all of it: a result is a piece of a file, so ten results can be three
# files, and the other tools print every file they find. A refactor's list that reaches the
# cap is marked as cut.
SEARCH_LIMIT = 50
# The acceptance limit of #500 on one scoring run, in seconds. Passing it is said, not hidden.
RUN_LIMIT = 300
# The tools whose output order says nothing about relevance.
UNRANKED = ('rg-l', 'git-grep-l')
TIMEOUT = 60

# Files that are not what a feature, a fix or a question is about: tests, docs and CI. Test
# code is a `tests/` directory at any depth, `src/test/` or `test/`, `src/it/`, and a
# `.spec` or `.test` JavaScript or TypeScript file wherever it sits.
SUPPORT = re.compile(r'^(docs|testsuite|test-framework|\.github)/|(^|/)(tests?|src/it)/'
                     r'|\.(spec|test)\.[jt]sx?$|\.(adoc|md)$')
# For a refactor every file the commit touched has to change, tests included; only docs are
# set aside (the release notes are in every removal commit).
DOCS = re.compile(r'^docs/|\.(adoc|md)$')

# What a frozen grep query may hold besides patterns and paths. A flag outside the list could
# change what is printed, so the call is refused and counted as failed.
ALLOWED = {
    'rg-l': dict(flags={'-i', '-w', '-F', '-s', '-S', '-U', '--'},
                 valued={'-e', '-g', '--glob', '-t', '--type', '-T', '--type-not'}),
    'git-grep-l': dict(flags={'-i', '-w', '-F', '-E', '-P', '--and', '--or', '--not', '--'},
                       valued={'-e'}),
}


# Labels, from history.
def label(job, touched):
    """One question's label from the files its commit touched that exist at the pin:
    `answers`, the files a tool is scored on, and `neutral`, which neither help nor hurt."""
    rule = DOCS if job == 'refactor' else SUPPORT
    touched = sorted(set(touched))
    neutral = [path for path in touched if rule.search(path)]
    return dict(answers=[path for path in touched if path not in neutral], neutral=neutral)


def touched_at_pin(clone, pin, commit):
    """The files `commit` changed that exist at `pin`, from a clone holding both. A commit
    that is not after the pin has no label: its work is already in the tree. Nor has a merge
    commit, or one that changed no file: neither has a file list of its own."""
    def git(*args):
        return subprocess.run(['git', '-C', str(clone), *args], capture_output=True, text=True)

    def resolve(rev):
        got = git('rev-parse', '--verify', '-q', f'{rev}^{{commit}}')
        if got.returncode:
            raise bench.BenchError(f'{clone} has no commit {rev}')
        return got.stdout.strip()

    pin, commit = resolve(pin), resolve(commit)
    after = git('merge-base', '--is-ancestor', pin, commit)
    if after.returncode not in (0, 1):
        # 128: an object is missing, as in a clone too shallow to join the two.
        raise bench.BenchError(f'git merge-base failed in {clone}: {after.stderr.strip()}')
    if after.returncode == 1 or pin == commit:
        raise bench.BenchError(f'{commit} is not after the pin {pin} in {clone}')
    if len(git('rev-list', '--parents', '-n', '1', commit).stdout.split()) > 2:
        raise bench.BenchError(f'{commit} is a merge commit: it has no file list of its own')
    changed = git('diff-tree', '--no-commit-id', '--name-only', '-r', '-z', commit)
    at_pin = git('ls-tree', '-r', '--name-only', '-z', pin)
    if changed.returncode or at_pin.returncode:
        raise bench.BenchError(f'git failed in {clone}: {changed.stderr or at_pin.stderr}')
    files = [path for path in changed.stdout.split('\0') if path]
    if not files:
        raise bench.BenchError(f'{commit} changed no file')
    there = set(at_pin.stdout.split('\0'))
    return sorted(path for path in files if path in there)


def read(path):
    """The question file at `path`, refused when a field every reader needs is missing."""
    data = json.loads(Path(path).read_text())
    if not isinstance(data, dict):
        raise bench.BenchError(f'{path}: not a JSON object')
    missing = [key for key in ('repo', 'commit', 'questions') if data.get(key) in (None, '')]
    if missing:
        raise bench.BenchError(f"{path}: no {', '.join(missing)}")
    if not isinstance(data['questions'], list):
        raise bench.BenchError(f'{path}: questions is not a list')
    return data


def write_labels(clone, path=QUESTIONS):
    """Write every question's label again from `clone`'s history, and the clone's HEAD the
    labels were read at (`labels_from`). A label marked `hand` is kept as it is. Returns the
    ids whose label changed."""
    path = Path(path)
    data = read(path)
    # The fields read below, checked first: a missing one is a message naming the question.
    for q in data['questions']:
        if not q.get('id'):
            raise bench.BenchError(f'{path}: a question with no id')
        if q.get('job') not in JOBS:
            raise bench.BenchError(f"{q['id']}: job {q.get('job')!r} is not one of "
                                   f"{', '.join(JOBS)}")
        if not (q.get('source') or {}).get('commit'):
            raise bench.BenchError(f"{q['id']}: no source commit")

    def rev(name):
        return subprocess.run(['git', '-C', str(clone), 'rev-parse', '--verify', '-q',
                               f'{name}^{{commit}}'], capture_output=True, text=True
                              ).stdout.strip()

    head = rev('HEAD')
    if not head:
        raise bench.BenchError(f'{clone} has no HEAD commit to record the labels against')
    changed = []
    for q in data['questions']:
        old = q.get('label') or {}
        if old.get('hand'):
            continue
        commit = rev(q['source']['commit'])
        if not commit:
            raise bench.BenchError(f"{q['id']}: {clone} has no commit {q['source']['commit']}")
        q['source']['commit'] = commit
        q['label'] = dict(label(q['job'], touched_at_pin(clone, data['commit'], commit)),
                          hand=False)
        if q['label'] != old:
            changed.append(q['id'])
    data['labels_from'] = dict(clone_head=head)
    path.write_text(json.dumps(data, indent=1) + '\n')
    return changed


# The committed files.
def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def load(questions=QUESTIONS, queries=QUERIES, frozen=None):
    """(the question file, {id: {tool: query}}). Refuses a queries file that is not the
    frozen one."""
    frozen = QUERIES_SHA256 if frozen is None else frozen
    found = sha256(queries)
    if found != frozen:
        raise bench.BenchError(
            f'{queries} is frozen and has changed (sha256 {found}, not {frozen}). A query is '
            'never retuned; for new questions see the README, "Add questions"')
    return (read(questions), json.loads(Path(queries).read_text())['queries'])


def names(path):
    """What in a question's text would give `path` away: its file name, and its stem when
    that is an identifier in mixed case (a class name), not an everyday word."""
    name = Path(path).name
    stem = name.split('.')[0]
    return [name] + ([stem] if re.search(r'[a-z][A-Z]', stem) else [])


def check(data, queries, tree=None):
    """Why the set cannot be scored, as lines: a question without its fields, a label that is
    empty or (given `tree`, the work tree at the pin) names a file that is not there, a
    missing query, or a question whose text names one of its answer files. A refactor is
    asked by its symbol, so its text may."""
    failures, seen = [], set()
    for q in data['questions']:
        qid = q.get('id')
        if not qid or qid in seen:
            failures.append(f'{qid}: missing or repeated id')
            continue
        seen.add(qid)
        if q.get('job') not in JOBS:
            failures.append(f"{qid}: job {q.get('job')!r} is not one of {', '.join(JOBS)}")
        if not (q.get('text') or '').strip():
            failures.append(f'{qid}: no text')
        if not re.fullmatch(r'[0-9a-f]{40}', (q.get('source') or {}).get('commit') or ''):
            failures.append(f'{qid}: its source commit is not a full commit id')
        lab = q.get('label') or {}
        answers, neutral = lab.get('answers') or [], lab.get('neutral') or []
        if not answers:
            failures.append(f'{qid}: no answer file')
        if not isinstance(lab.get('hand'), bool):
            failures.append(f'{qid}: its label does not say whether it was written by hand')
        if set(answers) & set(neutral):
            failures.append(f'{qid}: a file is both an answer and neutral')
        if tree is not None:
            failures += [f'{qid}: {path} is not a file at the pin' for path in answers + neutral
                         if not (Path(tree) / path).is_file()]
        if q.get('job') != 'refactor':
            failures += [f'{qid}: its text names the answer file {path}' for path in answers
                         if any(re.search(rf'(?<!\w){re.escape(name)}(?!\w)', q.get('text') or '')
                                for name in names(path))]
        mine = queries.get(qid)
        if not isinstance(mine, dict):
            failures.append(f'{qid}: no queries')
            continue
        for tool in results.TOOLS:
            if tool not in mine:
                failures.append(f'{qid}: no {tool} query')
            elif tool in ALLOWED and not (isinstance(mine[tool], list) and mine[tool] and all(
                    isinstance(arg, str) for arg in mine[tool])):
                failures.append(f'{qid}: its {tool} query is not a list of arguments')
            elif tool not in ALLOWED and not (isinstance(mine[tool], str) and mine[tool].strip()
                                              or tool == 'codecite-def' and mine[tool] is None):
                failures.append(f'{qid}: its {tool} query is not text')
    failures += [f'{qid}: queries for a question that is not in the set'
                 for qid in queries if qid not in seen]
    return failures


# One call.
PATHSPEC_MAGIC = re.compile(r'^:(\([^)]*\)|[!^/]*)')


def outside(path):
    """Whether a path or git pathspec could name something outside the work tree: it is
    absolute, or climbs with `..`. Pathspec magic (`:!`, `:(glob)`) is looked past."""
    path = PATHSPEC_MAGIC.sub('', path)
    return path.startswith('/') or '..' in path.split('/')


def refused(tool, args):
    """Why a frozen grep query is not run, or None: it holds a flag outside `ALLOWED`, or a
    path that leaves the work tree. The pattern is `-e`'s value, or else the first plain
    argument; every other plain argument is a path, and so is everything after git's `--`."""
    spec, i, plain_only, has_pattern, plain = ALLOWED[tool], 0, False, '-e' in args, []
    while i < len(args):
        arg = args[i]
        if plain_only or not arg.startswith('-'):
            plain.append((arg, plain_only))
        elif arg in spec['flags']:
            plain_only = arg == '--'
        elif arg in spec['valued']:
            i += 1
            if i == len(args):
                return f'{arg} has no value'
        elif not (arg.startswith('--') and arg.split('=', 1)[0] in spec['valued']):
            return f'{arg} is not an allowed flag'
        i += 1
    for arg, after_dashes in plain:
        if not has_pattern and not (after_dashes and tool == 'git-grep-l'):
            has_pattern = True  # the pattern: any text, dots and slashes included
        elif outside(arg):
            return f'{arg} is a path outside the tree'
    return None


def corpus_limit(ctx):
    """The prepared corpus's `max_results`, read from `codecite corpora`. It has to be
    `SEARCH_LIMIT`: every search asks for that many, and `cut` is judged against it, so
    another cap would fail every call or leave no list marked as cut."""
    env = adapters.ADAPTERS['codecite-search'].env(ctx)
    try:
        got = subprocess.run([ctx.program('codecite'), 'corpora'], env=env, capture_output=True,
                             text=True, stdin=subprocess.DEVNULL, timeout=TIMEOUT)
    except subprocess.TimeoutExpired as error:
        raise bench.BenchError(f'codecite corpora timed out after {TIMEOUT} s') from error
    if got.returncode:
        raise bench.BenchError(f'codecite corpora failed: {got.stderr.strip()[:300]}')
    listed = json.loads(got.stdout)
    if not isinstance(listed, dict):
        raise bench.BenchError(f'codecite corpora printed no JSON object: {listed!r:.100}')
    found = [c for c in listed.get('corpora', []) if c.get('corpus') == ctx.corpus]
    if not found:
        raise bench.BenchError(f'codecite lists no corpus {ctx.corpus}; run prepare')
    cap = found[0].get('max_results')
    if cap != SEARCH_LIMIT:
        raise bench.BenchError(
            f"corpus {ctx.corpus}'s max_results is {cap}, not {SEARCH_LIMIT}: the work "
            'questions are scored at that cap; prepare the corpus with the default manifest')
    return cap


def argv(tool, job, query, ctx):
    """The command line for one call, or None when the tool is not asked this question
    (`codecite def` without a symbol). `rg` gets `--sort path`, so it prints the same list
    every time. `--` goes before a query that is one argument, so one that starts with `-`
    (zoekt's `-file:test`) is not read as a flag."""
    if tool == 'codecite-search':
        return [ctx.program('codecite'), 'search', '--limit', str(SEARCH_LIMIT), '--', ctx.corpus,
                query]
    if tool == 'codecite-def':
        return query and [ctx.program('codecite'), 'def', '--', ctx.corpus, query]
    if tool == 'rg-l':
        return [ctx.program('rg'), '-l', '--sort', 'path', *query]
    if tool == 'git-grep-l':
        return [ctx.program('git'), 'grep', '-l', *query]
    if tool == 'zoekt':
        return [ctx.program('zoekt'), '-index_dir', str(tools.Zoekt.index_dir(ctx)), '-l', '--',
                query]
    raise KeyError(tool)


def call(tool, job, query, ctx, timeout=TIMEOUT):
    """One call: (the distinct files returned in order, the results printed, the bytes
    printed, None), or (None, None, None, why it failed)."""
    if tool in ALLOWED and (why := refused(tool, query)):
        return None, None, None, f'query not run: {why}'
    adapter = adapters.ADAPTERS[tool]
    try:
        got = subprocess.run(argv(tool, job, query, ctx), cwd=ctx.tree, env=adapter.env(ctx),
                             capture_output=True, stdin=subprocess.DEVNULL, timeout=timeout)
    except subprocess.TimeoutExpired:
        return None, None, None, f'timed out after {timeout} s'
    except OSError as failure:
        return None, None, None, f'could not run: {failure}'[:300]
    stderr = got.stderr.decode(errors='replace').strip()
    if tool == 'codecite-def' and got.returncode == 1 and bench.NO_SYMBOL in stderr:
        return [], 0, len(got.stdout), None  # it answered, with nothing
    if not adapter.clean(got.returncode, stderr):
        return None, None, None, f'exit {got.returncode}: {stderr}'[:300]
    try:
        hits = adapter.parse(got.stdout.decode(errors='replace'), ctx.tree)
    except (ValueError, KeyError) as failure:
        return None, None, None, f'unparsable output: {failure}'[:300]
    return list(dict.fromkeys(hit.path for hit in hits)), len(hits), len(got.stdout), None


# Metrics.
def expected_rr(n, k, top=None):
    """The expected reciprocal rank of the first of `k` answer files among `n` files in a
    random order: the first answer is at place r with probability C(n-r, k-1) / C(n, k).
    With `top`, an answer past that place scores nothing, as for a ranked list cut there."""
    if not k:
        return 0.0
    total = math.comb(n, k)
    last = n - k + 1 if top is None else min(n - k + 1, top)
    return math.fsum(math.comb(n - r, k - 1) / total / r for r in range(1, last + 1))


def expected_within(n, k, top):
    """The chance that one of `k` answer files is in the first `top` of `n` files in a random
    order."""
    if not k:
        return 0.0
    return 1.0 if n <= top else 1 - math.comb(n - k, top) / math.comb(n, top)


def measure(job, tool, found, lab):
    """One answered call's numbers for its job. `score` is the job's metric; `hits` is how
    many answer files came back at all; `scored` is how many files the score rests on: every
    file for a refactor, else the first ten distinct files, the same for every tool."""
    answers, neutral = set(lab['answers']), set(lab.get('neutral') or [])
    is_hit = [path in answers for path in found]
    n, k, ranked = len(found), sum(is_hit), tool not in UNRANKED
    out = dict(hits=k, rr=None, near=None, precision=None, whole=None, scored=n)
    if job == 'refactor':
        wrong = sum(1 for path in found if path not in answers and path not in neutral)
        return dict(out, score=k / len(answers), whole=k == len(answers),
                    precision=k / (k + wrong) if k + wrong else None)
    if ranked:
        first = next((place for place, hit in enumerate(is_hit[:TOP], 1) if hit), None)
        rr, near = (1 / first if first else 0.0), float(bool(first and first <= NEAR))
        top = sum(is_hit[:TOP])
    else:
        # In a random order: the expected rank within the first ten, and each answer file
        # is among the first ten with chance 10 / n.
        rr, near = expected_rr(n, k, TOP), expected_within(n, k, NEAR)
        top = k if n <= TOP else k * TOP / n
    out.update(rr=rr, near=near, scored=min(n, TOP))
    return dict(out, score=top / min(len(answers), TOP) if job == 'feature' else rr)


def rounded(row):
    return {key: round(value, 6) if isinstance(value, float) else value
            for key, value in row.items()}


def score_question(q, queries, ctx, run=call):
    """One question through every tool that is asked it, in table order."""
    rows = []
    for tool in results.TOOLS:
        query = queries[tool]
        if query is None:
            continue
        bench.log(f"{q['id']} {tool}")
        found, printed, size, error = run(tool, q['job'], query, ctx)
        row = dict(id=q['id'], job=q['job'], tool=tool, files=None, printed=printed, bytes=size,
                   error=error, score=None, hits=None, rr=None, near=None, precision=None,
                   whole=None, cut=None, scored=None)
        if error is None:
            row.update(files=len(found), **measure(q['job'], tool, found, q['label']))
            if q['job'] == 'refactor' and tool == 'codecite-search':
                row['cut'] = printed >= SEARCH_LIMIT
        rows.append(rounded(row))
    return rows


# The clock a scoring run is timed on, for its warning only: no file holds what it reads.
clock = time.monotonic


def slow(seconds):
    """What to say about a scoring run that took `seconds`, or None when it kept inside
    `RUN_LIMIT`."""
    if seconds <= RUN_LIMIT:
        return None
    return (f'warning: the scoring run took {seconds:.0f} s, over the {RUN_LIMIT} s it is '
            'meant to keep inside (#500); look for a stuck tool before trusting a rerun')


def score(run_dir, programs, out=bench.RESULTS, questions=QUESTIONS, queries=QUERIES):
    """Score the set and write `out`/work/ whole: score.jsonl, metadata.json and summary.md.
    No file holds a time or a date. A run that passes `RUN_LIMIT` is warned about on stderr.
    Returns the summary's path."""
    start = clock()
    data, frozen = load(questions, queries)
    repo = data['repo']
    bench.check_ready(run_dir, {'repos': {repo: {'commit': data['commit']}}}, repo, programs)
    ctx = bench.context(run_dir, repo, programs)
    failures = check(data, frozen, ctx.tree)
    if failures:
        raise bench.BenchError('the work questions cannot be scored:\n' + '\n'.join(failures))
    cap = corpus_limit(ctx)
    rows = [row for q in data['questions'] for row in score_question(q, frozen[q['id']], ctx)]
    meta = dict(pins=[dict(repo=repo, commit=data['commit'])], versions=bench.versions(programs),
                max_results=cap,
                questions_sha256=sha256(questions), queries_sha256=sha256(queries))
    out = Path(out) / 'work'
    results.write_dir(out, {'score.jsonl': results.jsonl(rows), 'metadata.json':
                            results.json_text(meta), 'summary.md': summarize(rows, meta, data)})
    if warning := slow(clock() - start):
        bench.eprint(warning)
    return out / 'summary.md'


def write_summary(out, questions=QUESTIONS):
    """Write summary.md again from the scores beside it. Refused when the question file is
    not the one that was scored: the table would set old scores beside new labels."""
    out = Path(out)
    path = out / 'summary.md'
    meta = results.read_json(out / 'metadata.json')
    scored, now = (meta or {}).get('questions_sha256'), sha256(questions)
    if scored != now:
        raise bench.BenchError(
            f'{questions} has changed since {out} was scored (sha256 {now}, not {scored}); '
            'run `search-speed score --set work` again')
    results.write_text(path, summarize(results.read_jsonl(out / 'score.jsonl'), meta,
                                       json.loads(Path(questions).read_text())))
    return path


# Tables.
def mean(values):
    values = [value for value in values if value is not None]
    return statistics.mean(values) if values else None


def line(rows, tool):
    """One tool's numbers over one job's rows: the questions it was asked, the calls that
    failed and, over the ones that answered, each mean. None when it was asked none."""
    mine = [r for r in rows if r['tool'] == tool]
    if not mine:
        return None
    answered = [r for r in mine if not r['error']]
    return dict(tool=tool, questions=len(mine), failed=len(mine) - len(answered),
                score=mean(r['score'] for r in answered), rr=mean(r['rr'] for r in answered),
                near=mean(r['near'] for r in answered),
                precision=mean(r['precision'] for r in answered),
                whole=sum(1 for r in answered if r['whole']),
                cut=sum(1 for r in answered if r['cut']),
                files=statistics.median(r['files'] for r in answered) if answered else None,
                scored=statistics.median(r['scored'] for r in answered) if answered else None)


def bootstrap_mean(values, resamples=paired.RESAMPLES, seed=paired.BOOTSTRAP_SEED):
    """The percentile bootstrap 95% interval of the mean of `values`, resampled whole."""
    rng = random.Random(seed)
    n = len(values)
    means = sorted(statistics.fmean(rng.choices(values, k=n)) for _ in range(resamples))
    return means[int(0.025 * resamples)], means[int(0.975 * resamples) - 1]


def difference(rows, ours, theirs):
    """`ours` against `theirs` on the questions both answered: the mean of the per-question
    score differences (positive: `ours` scores higher), its bootstrap 95% interval and a
    verdict. None when there is no such question."""
    a = {r['id']: r['score'] for r in rows if r['tool'] == ours and not r['error']}
    b = {r['id']: r['score'] for r in rows if r['tool'] == theirs and not r['error']}
    diffs = [a[qid] - b[qid] for qid in sorted(a) if qid in b]
    if not diffs:
        return None
    low, high = bootstrap_mean(diffs)
    if len(diffs) < paired.MIN_QUESTIONS:
        verdict = 'too few questions'
    else:
        verdict = 'higher' if low > 0 else 'lower' if high < 0 else 'no difference'
    return dict(ours=ours, theirs=theirs, questions=len(diffs), mean=statistics.fmean(diffs),
                low=low, high=high, verdict=verdict)


def fmt(value, spec='.2f'):
    return '—' if value is None else format(value, spec)


def tool_table(job, rows):
    found = [got for got in (line(rows, tool) for tool in results.TOOLS) if got]
    if job == 'refactor':
        out = ['| tool | questions | failed | mean recall | found whole | mean precision | '
               'median files returned | cut at the cap |',
               '| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |']
        return out + [
            f"| {results.LABELS[got['tool']]} | {got['questions']} | {got['failed']} | "
            f"{fmt(got['score'])} | {got['whole']} | {fmt(got['precision'])} | "
            f"{fmt(got['files'], 'g')} | "
            f"{got['cut'] if got['tool'] == 'codecite-search' else '—'} |" for got in found]
    first = ('mean share of answer files in first 10 | mean reciprocal rank'
             if job == 'feature' else 'mean reciprocal rank')
    out = [f'| tool | questions | failed | {first} | answer in first {NEAR} | '
           'median files returned | median files scored on |',
           '| --- | ---: | ---: | ---: | ---: | ---: | ---: |'
           + (' ---: |' if job == 'feature' else '')]
    for got in found:
        scores = (f"{fmt(got['score'])} | {fmt(got['rr'])}" if job == 'feature'
                  else fmt(got['score']))
        out.append(f"| {results.LABELS[got['tool']]} | {got['questions']} | {got['failed']} | "
                   f"{scores} | {fmt(got['near'], '.0%')} | {fmt(got['files'], 'g')} | "
                   f"{fmt(got['scored'], 'g')} |")
    return out


def short_lists(rows):
    """The questions where `codecite search`, asked for all the corpus allows, still had
    fewer than ten distinct files to be scored on, as lines. None for a refactor."""
    short = [r for r in rows if r['tool'] == 'codecite-search' and not r['error']
             and r['job'] != 'refactor' and r['scored'] < TOP]
    if not short:
        return []
    # Rows scored before `printed` was recorded keep the wording they were published with.
    old = '' if 'printed' in short[0] else f' in its {SEARCH_LIMIT} results'
    return [f'`codecite search` returned fewer than {TOP} distinct files{old} on {len(short)} of '
            'these questions, and was scored on what it returned:', '',
            *(f"- `{r['id']}`: {r['scored']} files"
              + ('' if old else f" from {r['printed']} results") for r in short), '']


def difference_table(rows):
    out = ['| codecite search minus | questions | mean difference | 95% interval | verdict |',
           '| --- | ---: | ---: | --- | --- |']
    for theirs in results.OTHER_TOOLS:
        got = difference(rows, 'codecite-search', theirs)
        if got:
            out.append(f"| {results.LABELS[theirs]} | {got['questions']} | {got['mean']:+.2f} | "
                       f"{got['low']:+.2f} to {got['high']:+.2f} | {got['verdict']} |")
    return out


def cell(row):
    if row is None:
        return '—'
    if row['error']:
        return 'failed'
    return f"{row['score']:.2f} ({row['files']}{', cut' if row['cut'] else ''})"


def question_table(rows, questions):
    by = {(r['id'], r['tool']): r for r in rows}
    out = ['| question | commit | answer files | '
           + ' | '.join(results.LABELS[tool] for tool in results.TOOLS) + ' |',
           '| --- | --- | ---: |' + ' ---: |' * len(results.TOOLS)]
    for q in questions:
        hand = ', by hand' if q['label'].get('hand') else ''
        out.append(f"| `{q['id']}` | `{q['source']['commit'][:10]}` | "
                   f"{len(q['label']['answers'])}{hand} | "
                   + ' | '.join(cell(by.get((q['id'], tool))) for tool in results.TOOLS) + ' |')
    return out


def overview(rows):
    """Tools down, jobs across: each job's own metric, with the questions it rests on."""
    out = ['| tool | ' + ' | '.join(f'{job}: {SHORT[job]}' for job in JOBS) + ' |',
           '| --- |' + ' ---: |' * len(JOBS)]
    for tool in results.TOOLS:
        cells = []
        for job in JOBS:
            got = line([r for r in rows if r['job'] == job], tool)
            answered = got and got['questions'] - got['failed']
            cells.append(f"{fmt(got['score'])} (n={answered})" if got else '—')
        out.append(f'| {results.LABELS[tool]} | ' + ' | '.join(cells) + ' |')
    return out


def summarize(rows, meta, data):
    """Markdown: the overview, then per job each tool's numbers, codecite search's paired
    differences and every question's result, then every failed call by name."""
    if not rows:
        return ''
    questions = data['questions']
    pin = ((meta or {}).get('pins') or [{}])[0]
    sizes = [sum(1 for q in questions if q['job'] == job) for job in JOBS]
    out = ['# search-speed: questions shaped like real work', '',
           'Generated by `uv run search-speed score --set work`; see `../../README.md`. '
           f"{len(questions)} questions on {pin.get('repo')} at `{pin.get('commit')}`, each "
           'from one commit made after that pin. One call per tool and question, with the '
           'frozen query in `../../work/queries.json`. Nothing here is timed, and a second run '
           'writes the same files.', '',
           f"Versions: {', '.join(sorted(set((meta or {}).get('versions', {}).values())))}.", '',
           f'**{len(questions)} questions cannot rank the tools.** Each job has '
           f'{min(sizes)} to {max(sizes)}. A '
           'difference is given with a bootstrap 95% interval over the questions, and an '
           'interval that spans zero is `no difference`.', '',
           '- An answer file is a file the commit changed that exists at the pin. Tests, docs '
           'and CI files are set aside, except for a refactor, where only docs are.',
           '- `rg -l` and `git grep -l` print files in path order. Where a metric needs a '
           'rank, their score is the expected value over every ordering of the files they '
           'returned, cut at ten like the ranked lists.',
           '- `codecite def` is asked only where the query writer gave it a symbol.',
           f'- A feature, a gap and a question are scored on the first {TOP} distinct files '
           'each tool returned, and a refactor on every file. An answer file past the tenth '
           'scores nothing, for any tool.',
           f'- `codecite search` is asked for {SEARCH_LIMIT} results on every question, the '
           'most the corpus allows: a result is a piece of a file, so several can be one file. '
           'For a refactor, `cut` marks a list that reached that cap.',
           '- A failed call is counted under `failed` and left out of the means. It is not a '
           'wrong answer.', '',
           "## Overview: each job's own metric", '', *overview(rows), '']
    for job in JOBS:
        mine = [r for r in rows if r['job'] == job]
        asked = [q for q in questions if q['job'] == job]
        if not mine:
            continue
        out += [f'## {TITLES[job]}: {METRICS[job]}', '', f'{len(asked)} questions.', '',
                *tool_table(job, mine), '', *short_lists(mine), *difference_table(mine), '',
                'Each question: the score, then the files returned in brackets.', '',
                *question_table(mine, asked), '']
    failures = [f"- {results.LABELS[r['tool']]}, `{r['id']}`: {r['error']}" for r in rows
                if r['error']]
    out += ['## Failed calls', '', *(failures or ['None.']), '']
    return '\n'.join(out)
