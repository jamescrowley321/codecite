"""The committed results: one directory per plan, and each one's summary tables.

`run` writes `results/quick/` or `results/full/` whole, from one run: its calls, its metadata
and a summary generated from the two. Nothing is merged between runs.
"""

import json
import os
import shutil
from pathlib import Path

from search_speed import paired

REPOS = ('blind-peer-review', 'codecite', 'identity-model', 'identity-stack',
         'terraform-provider-descope', 'keycloak', 'kubernetes', 'linux')
LARGE_REPOS = ('keycloak', 'kubernetes', 'linux')
SINGLE_CLASSES = ('exact-symbol', 'ambiguous-symbol', 'rare-term', 'broad-term', 'miss')
CLASSES = SINGLE_CLASSES + ('natural-language',)
# The tools, in table order: codecite's two commands, then what they are set against.
CODECITE_TOOLS = ('codecite-search', 'codecite-def')
OTHER_TOOLS = ('rg-l', 'git-grep-l', 'zoekt')
TOOLS = CODECITE_TOOLS + OTHER_TOOLS
# What a reader calls each tool.
LABELS = {'codecite-search': 'codecite search', 'codecite-def': 'codecite def', 'rg-l': 'rg -l',
          'git-grep-l': 'git grep -l', 'zoekt': 'zoekt'}
# Warm and cold start a new process per call. `server` is a call to a running server, its own
# state: it is compared only between servers.
STATES = ('warm', 'cold', 'server')
PLANS = ('quick', 'full')
# Every step's timed rounds are a multiple of this: the rounds a question needs to see each
# order of its tools equally often (`bench.round_calls`).
ROUNDS = 8


def read_jsonl(path):
    path = Path(path)
    if not path.exists():
        return []
    return [json.loads(line) for line in path.read_text().splitlines() if line.strip()]


def jsonl(rows):
    return ''.join(json.dumps(r, sort_keys=True) + '\n' for r in rows)


def json_text(value):
    return json.dumps(value, indent=1, sort_keys=True) + '\n'


def write_text(path, text):
    """Write one file whole: to a temporary file beside it, then renamed over it."""
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    tmp = path.with_name(f'.{path.name}.tmp')
    tmp.write_text(text)
    os.replace(tmp, path)


def write_dir(out, files):
    """Write a directory whole: `files` (name to text) go to a temporary directory beside
    it, which then takes its place. A crash leaves the old directory or the new one, never a
    mix of the two."""
    out = Path(out)
    out.parent.mkdir(parents=True, exist_ok=True)
    tmp, old = out.with_name(f'.{out.name}.tmp'), out.with_name(f'.{out.name}.old')
    if old.exists() and not out.exists():
        os.rename(old, out)  # a crash between the two renames below: put the old one back
    for stale in (tmp, old):
        shutil.rmtree(stale, ignore_errors=True)
    tmp.mkdir()
    for name, text in files.items():
        (tmp / name).write_text(text)
    if out.exists():
        os.rename(out, old)
    os.rename(tmp, out)
    shutil.rmtree(old, ignore_errors=True)


def write_jsonl(path, rows):
    write_text(path, jsonl(rows))


def write_json(path, value):
    write_text(path, json_text(value))


def read_json(path, default=None):
    path = Path(path)
    return json.loads(path.read_text()) if path.exists() else default


def read_index(out):
    return read_json(Path(out) / 'index.json', {})


def write_run(out, rows, meta):
    """One run's directory, whole: calls.jsonl, metadata.json and summary.md."""
    out = Path(out)
    meta = json.loads(json_text(meta))  # as it will be read back
    write_dir(out, {'calls.jsonl': jsonl(rows), 'metadata.json': json_text(meta),
                    'summary.md': summarize(rows, meta)})
    return out / 'summary.md'


def read_run(out):
    """(calls, metadata) of one run's directory; ([], None) when there is none."""
    out = Path(out)
    return read_jsonl(out / 'calls.jsonl'), read_json(out / 'metadata.json')


def write_summary(out):
    rows, meta = read_run(out)
    path = Path(out) / 'summary.md'
    write_text(path, summarize(rows, meta))
    return path


# Tables.
def timed(rows, repo, state):
    """One step's timed calls: round 0 loads the cache or the server and is left out."""
    return [r for r in rows if r['repo'] == repo and r['state'] == state and r['round'] > 0]


def step_tools(state):
    """(codecite's commands, what each is set against) in one state. A server is compared
    only with a server, so the server state sets codecite against zoekt alone."""
    return CODECITE_TOOLS, (('zoekt',) if state == 'server' else OTHER_TOOLS)


def tool_lines(mine):
    return [line for line in (paired.tool_line(mine, t) for t in TOOLS) if line]


def difference_lines(mine, state):
    ours, theirs = step_tools(state)
    lines = [paired.difference(mine, a, b) for a in ours for b in theirs]
    return [line for line in lines if line]


def fmt_ms(value):
    return '—' if value is None else f'{value:,.1f}'


def fmt_signed(value):
    """A difference in ms with its sign, and a true minus."""
    if value is None:
        return '—'
    if not value:
        return '0.0'
    text = f'{value:+,.1f}'
    if text in ('+0.0', '-0.0'):
        text = f'{value:+,.2f}'  # a small difference keeps its sign
    if text in ('+0.00', '-0.00'):
        text = f'{text[0]}<0.01'  # and so does a tiny one
    return text.replace('-', '−')


def fmt_interval(line):
    if line['low'] is None:
        return '—'
    return f"{fmt_signed(line['low'])} to {fmt_signed(line['high'])}"


def tool_table(every):
    """Each tool's own median over a step's rows, with the questions and calls it rests on
    and its failures, the untimed round's beside the timed ones."""
    lines = ['| tool | questions | calls | failed | median ms |',
             '| --- | ---: | ---: | ---: | ---: |']
    for line in tool_lines([r for r in every if r['round'] >= 1]):
        failed = fmt_failed(line['failed'], untimed_failed(every, (line['tool'],)))
        lines.append(f"| {LABELS[line['tool']]} | {line['questions']} | {line['calls']} | "
                     f"{failed} | {fmt_ms(line['median_ms'])} |")
    return lines


def difference_table(every, state):
    """codecite against each other tool over a step's rows, paired per question."""
    lines = ['| codecite | against | questions | failed | median difference ms | '
             '95% interval | verdict |',
             '| --- | --- | ---: | ---: | ---: | --- | --- |']
    for line in difference_lines([r for r in every if r['round'] >= 1], state):
        failed = fmt_failed(line['failed'],
                            untimed_failed(every, (line['ours'], line['theirs'])))
        lines.append(f"| {LABELS[line['ours']]} | {LABELS[line['theirs']]} | "
                     f"{line['questions']} | {failed} | "
                     f"{fmt_signed(line['median_ms'])} | {fmt_interval(line)} | "
                     f"{line['verdict']} |")
    return lines


def step_rows(rows, repo, state):
    """Every call of one step, the untimed round 0 included."""
    return [r for r in rows if r['repo'] == repo and r['state'] == state]


def untimed_failed(rows, tools=TOOLS):
    """How many of `tools`' untimed round-0 calls failed. They are in no time and no timed
    count, so they are shown beside both."""
    return sum(1 for r in rows if r['round'] == 0 and r.get('error') and r['tool'] in tools)


def fmt_failed(timed_count, untimed_count):
    """A failed-calls cell: the timed failures, and the untimed ones when there are any."""
    return f'{timed_count} (+{untimed_count} untimed)' if untimed_count else str(timed_count)


def failure_lines(mine):
    """Every failed call, named: a failure is never folded into a time. A failure in the
    untimed round 0 is listed too, marked as untimed."""
    return [f"- {LABELS[r['tool']]}, {r['id']}, "
            f"{'round 0 (untimed)' if r['round'] == 0 else 'round ' + str(r['round'])}: "
            f"{r['error']}" for r in mine if r.get('error')]


def fmt_load(values):
    return ', '.join(f'{v:.2f}' for v in values)


def header(meta):
    """What the run was: its plan, when, how long, the order and its seed, and the load."""
    limit = meta['limit_seconds']
    lines = [f"# search-speed: the {limit // 60}-minute plan (`{meta['plan']}`)", '',
             'Generated by `uv run search-speed summarize` from `calls.jsonl` and '
             '`metadata.json` beside it; see `../../README.md`.', '',
             f"- **Measured:** {meta['measured_at']}, in {meta['seconds']:g} s of its "
             f'{limit} s limit.',
             f"- **Tool order:** a Williams design over the programs, drawn as "
             f"{', '.join(LABELS[t] for t in meta['order'])}, the next sequence for every "
             f"question and every round; codecite's two commands run back to back and take "
             f"turns to go first; seed {meta['seed']}.",
             f"- **Load (1, 5, 15 min):** {fmt_load(meta['load_start'])} at the start, "
             f"{fmt_load(meta['load_end'])} at the end. The run does not wait for a quiet "
             'machine.',
             f"- **Versions:** {', '.join(sorted(set(meta['versions'].values())))}.", '',
             'A question\'s time with a tool is the median of its timed rounds. A tool\'s '
             'median is over its questions. A difference is codecite minus the other tool, '
             'question by question, so negative is codecite faster; the interval is a '
             f'bootstrap 95% interval over the questions ({paired.RESAMPLES:,} resamples), and '
             'one that spans zero is no difference. A failed call has no time: it is counted '
             'under `failed` and listed.', '']
    return lines


def summarize(rows, meta):
    """Markdown: per repository and state, each tool's median and codecite's paired
    difference against each other tool."""
    if not meta:
        return ''
    lines = header(meta)
    for step in meta['steps']:
        repo, state = step['repo'], step['state']
        every = step_rows(rows, repo, state)
        lines += [f"## {repo}, {state}", '',
                  f"{step['rounds']} timed rounds in {step['seconds']:g} s; load "
                  f"{fmt_load(step['load_before'])} before, {fmt_load(step['load_after'])} "
                  'after.', '',
                  *tool_table(every), '', *difference_table(every, state), '']
        failures = failure_lines(every)
        if failures:
            lines += ['Failed calls:', '', *failures, '']
    return '\n'.join(lines)
