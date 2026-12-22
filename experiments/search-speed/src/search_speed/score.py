"""The correctness pass (#496): is the answer there, and how far down?

Its own pass, never inside the timing loop: one call per tool and question, warm, with each
tool made to print the same list every time (`adapters.score_argv`), so two runs in a row
write the same files. Nothing here is timed.

A question is scored by the reciprocal rank of the first labelled answer file in the list the
tool returned (1 for first, 0.5 for second, 0 when it is not there), beside how many files
came back. A call that failed is a failure, reported as one and left out of every mean: it is
never a wrong answer. A miss has no answer file, so it has no rank: it is answered when
nothing comes back.

The headline covers the classes whose labels no timed tool wrote (`HEADLINE`). Rare and broad
terms are labelled with `git grep -l -w -F`'s own output, so `git grep -l` is right on them by
construction: they are shown apart, and so are misses.
"""

import statistics
import subprocess
from pathlib import Path

from side_by_side import questions as side_questions

from search_speed import adapters, bench, labels, results

# Classes labelled apart from every timed tool: by definition patterns and frozen
# source-verified answers, or by the hand-labelled sets the natural-language questions keep.
HEADLINE = ('exact-symbol', 'ambiguous-symbol', 'natural-language')
# Classes whose label is `git grep`'s output as it stands.
OWN_OUTPUT = ('rare-term', 'broad-term')
TIMEOUT = 300


def distinct(hits):
    """The distinct paths of `hits`, in the order they first appear."""
    return list(dict.fromkeys(hit.path for hit in hits))


def score_call(tool, q, ctx, answers, timeout=TIMEOUT):
    """One call's score: `files` returned, `rank` of the first answer file (None when it is
    not there, or for a miss), `bytes` of output, and `error` when the call failed."""
    adapter = adapters.ADAPTERS[tool]
    cmd = adapters.score_argv(tool, adapters.query_for(q), ctx)
    row = dict(files=None, rank=None, bytes=None, error=None)
    try:
        got = subprocess.run(cmd, cwd=ctx.tree, env=adapter.env(ctx), capture_output=True,
                             stdin=subprocess.DEVNULL, timeout=timeout)
    except subprocess.TimeoutExpired:
        return dict(row, error=f'timed out after {timeout} s')
    except OSError as failure:
        return dict(row, error=f'could not run: {failure}'[:300])
    stderr = got.stderr.decode(errors='replace').strip()
    if tool == 'codecite-def' and got.returncode == 1 and bench.NO_SYMBOL in stderr:
        # It answered, with nothing: on a symbol question that is a wrong answer to score,
        # not a failed call to leave out of the mean.
        return dict(row, files=0, bytes=len(got.stdout))
    error = bench.call_error(tool, q['class'], got.returncode, stderr)
    if error:
        return dict(row, error=error[:300])
    try:
        found = distinct(adapter.parse(got.stdout.decode(errors='replace'), ctx.tree))
    except (ValueError, KeyError) as failure:
        return dict(row, error=f'unparsable output: {failure}'[:300])
    rank = None if q['rule'] == 'none' else labels.answer_at(found, answers)
    return dict(row, files=len(found), rank=rank, bytes=len(got.stdout))


def score_repo(run, data, repo, programs, table=None, load=side_questions.load):
    """Every (question, tool) of one repository, scored once, in a fixed order."""
    ctx = bench.context(run, repo, programs)
    questions = bench.repo_questions(data, repo, table, load)
    answers = bench.resolve_answers(questions, ctx.tree)
    rows = []
    for q in questions:
        for tool in results.TOOLS:
            if bench.argv(tool, q, ctx) is None:
                continue
            bench.log(f"{repo}: {q['id']} {tool}")
            rows.append(dict(repo=repo, id=q['id'], tool=tool, **{'class': q['class']},
                             **score_call(tool, q, ctx, answers[q['id']])))
    return rows


def score(run, data, repos, programs, out=bench.RESULTS):
    """Score every repository and write `out`/score/ whole: score.jsonl, metadata.json and
    summary.md. No file holds a time or a date, so the same trees, indexes and tools give the
    same bytes. Returns the summary's path."""
    for repo in repos:
        bench.check_ready(run, data, repo, programs)
    rows = [row for repo in repos for row in score_repo(run, data, repo, programs)]
    meta = dict(pins=bench.pins(data, repos), versions=bench.versions(programs))
    out = Path(out) / 'score'
    results.write_dir(out, {'score.jsonl': results.jsonl(rows), 'metadata.json':
                            results.json_text(meta), 'summary.md': summarize(rows, meta)})
    return out / 'summary.md'


def read(out):
    """(rows, metadata) of the committed score pass; ([], None) when there is none."""
    out = Path(out) / 'score'
    return results.read_jsonl(out / 'score.jsonl'), results.read_json(out / 'metadata.json')


def write_summary(out):
    out = Path(out)
    path = out / 'summary.md'
    results.write_text(path, summarize(results.read_jsonl(out / 'score.jsonl'),
                                       results.read_json(out / 'metadata.json')))
    return path


# Tables.
def line(rows, tool):
    """One tool's score over `rows`: the questions it was asked, the calls that failed, and
    over the ones that answered the mean reciprocal rank, the share with an answer in the
    first ten files, and the median files and bytes returned. None when it was asked none."""
    mine = [r for r in rows if r['tool'] == tool]
    if not mine:
        return None
    answered = [r for r in mine if not r['error']]
    out = dict(tool=tool, questions=len(mine), failed=len(mine) - len(answered), mrr=None,
               top10=None, files=None, bytes=None, empty=None)
    if answered:
        ranks = [r['rank'] for r in answered]
        out.update(mrr=statistics.mean(1 / rank if rank else 0.0 for rank in ranks),
                   top10=sum(1 for rank in ranks if rank and rank <= labels.TOP) / len(ranks),
                   files=statistics.median(r['files'] for r in answered),
                   bytes=statistics.median(r['bytes'] for r in answered),
                   empty=sum(1 for r in answered if r['files'] == 0))
    return out


def lines(rows, classes):
    mine = [r for r in rows if r['class'] in classes]
    return [found for found in (line(mine, tool) for tool in results.TOOLS) if found]


def fmt(value, spec):
    return '—' if value is None else format(value, spec)


def rank_table(rows, classes):
    """Per tool over `classes`: questions, failures, mean reciprocal rank, share with an
    answer in the first ten, and median files and bytes returned."""
    out = ['| tool | questions | failed | mean reciprocal rank | answer in first 10 | '
           'median files returned | median bytes |',
           '| --- | ---: | ---: | ---: | ---: | ---: | ---: |']
    for found in lines(rows, classes):
        out.append(f"| {results.LABELS[found['tool']]} | {found['questions']} | "
                   f"{found['failed']} | {fmt(found['mrr'], '.2f')} | "
                   f"{fmt(found['top10'], '.0%')} | {fmt(found['files'], ',g')} | "
                   f"{fmt(found['bytes'], ',g')} |")
    return out


def miss_table(rows):
    """Per tool over the misses: questions, failures, and how many came back with no file."""
    out = ['| tool | questions | failed | returned no file |', '| --- | ---: | ---: | ---: |']
    for found in lines(rows, ('miss',)):
        out.append(f"| {results.LABELS[found['tool']]} | {found['questions']} | "
                   f"{found['failed']} | {fmt(found['empty'], 'd')} |")
    return out


def failure_lines(rows):
    return [f"- {results.LABELS[r['tool']]}, {r['id']}: {r['error']}" for r in rows
            if r['error']]


def summarize(rows, meta):
    """Markdown: the headline over the classes no timed tool labelled, each of those classes
    on its own, then the classes shown apart, and every failed call by name."""
    if not rows:
        return ''
    repos = list(dict.fromkeys(r['repo'] for r in rows))
    out = ['# search-speed: the score pass', '',
           'Generated by `uv run search-speed score`; see `../../README.md`. One call per tool '
           f"and question on {len(repos)} repositories ({', '.join(repos)}), each tool printing "
           'in a fixed order (`rg --sort path`). Nothing here is timed, and a second run '
           'writes the same files.', '',
           f"Versions: {', '.join(sorted(set((meta or {}).get('versions', {}).values())))}.", '',
           'The reciprocal rank of a question is 1 over the place of the first labelled answer '
           'file in the list returned, and 0 when it is not there. `rg -l` and `git grep -l` '
           'list files in path order, not by relevance. A failed call is counted under '
           '`failed` and left out of the means: it is not a wrong answer. `codecite def` takes '
           'symbols only, so it has no natural-language question.', '',
           '## Headline: symbols and natural-language questions', '',
           *rank_table(rows, HEADLINE), '']
    for cls in HEADLINE:
        out += [f'### {cls}', '', *rank_table(rows, (cls,)), '']
    out += ['## Shown apart: rare and broad terms', '',
            'Their labels are `git grep -l -w -F`\'s own output (every file holding the token '
            'as a word), so `git grep -l` is right on them by construction and they can\'t '
            'tell the tools apart.', '']
    for cls in OWN_OUTPUT:
        out += [f'### {cls}', '', *rank_table(rows, (cls,)), '']
    out += ['## Shown apart: misses', '',
            'A token the repository does not hold. There is no answer file to rank: a miss is '
            'answered when no file comes back.', '', *miss_table(rows), '']
    failures = failure_lines(rows)
    out += ['## Failed calls', '', *(failures or ['None.']), '']
    return '\n'.join(out)
