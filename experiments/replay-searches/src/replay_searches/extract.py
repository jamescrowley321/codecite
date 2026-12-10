"""Search intents and their labels from Inspect eval logs of Claude Code runs.

Claude Code's calls bypass Inspect, so the eval keeps them in each sample's
store as `tool_calls`: every call in order, `{"name", "input"}`, the input as
JSON cut at 300 characters (`evals/src/codecite_evals/claude_code.py`). Logs
written before that store key existed (#199) carry no calls and are counted,
not read.

An intent is one Grep, Glob or Read call, or one grep, rg, git grep or find in
a Bash call. Its labels are the files the agent edited (Edit, MultiEdit, Write,
NotebookEdit) after it in the same run. An intent after the run's last edit has
no label and is counted, not kept, as is a Grep or Glob whose input was cut
short.
"""

import json
import re
import zipfile
from collections import Counter

from replay_searches import shell

EDITS = {'Edit', 'MultiEdit', 'Write', 'NotebookEdit'}
_STRING = re.compile(r'"([^"\\]+)":\s*"((?:[^"\\]|\\.)*)"')
_SCALAR = re.compile(r'"([^"\\]+)":\s*(true|false|-?\d+)\s*[,}]')


def tool_input(text):
    """A call's input, from its JSON; one cut short keeps every field it still
    holds whole, and `_truncated`."""
    try:
        value = json.loads(text)
        return value if isinstance(value, dict) else {}
    except ValueError:
        pass
    got = {}
    for key, raw in _STRING.findall(text):
        got.setdefault(key, json.loads(f'"{raw}"'))
    for key, raw in _SCALAR.findall(text):
        got.setdefault(key, json.loads(raw))
    got['_truncated'] = True
    return got


def edited(name, inp):
    if name not in EDITS:
        return None
    path = inp.get('file_path') or inp.get('notebook_path')
    return shell.relative(path, '') if isinstance(path, str) else None


def tool_intent(name, inp):
    """The intent of a Grep, Glob or Read call, or None."""
    if name == 'Grep':
        pattern = inp.get('pattern')
        if not isinstance(pattern, str) or not pattern:
            return None
        path = shell.relative(inp['path'], '') if isinstance(inp.get('path'), str) else ''
        if path is None:
            return None
        return dict(kind='grep', pattern=pattern, paths=[path], ignore_case=inp.get('-i') is True,
                    word=False, fixed=False, flavour='rust',
                    globs=[inp['glob']] if isinstance(inp.get('glob'), str) else [],
                    types=[inp['type']] if isinstance(inp.get('type'), str) else [],
                    types_not=[], multiline=inp.get('multiline') is True,
                    # Assumed: Claude Code's Grep reads dotfiles, as grep -r does.
                    hidden=True)
    if name == 'Glob':
        pattern = inp.get('pattern')
        if not isinstance(pattern, str) or not pattern:
            return None
        if pattern.startswith('/'):
            # An absolute pattern: its root is the project, or it is elsewhere.
            rel = shell.relative(pattern, '')
            if rel is None:
                return None
            pattern, path = rel, ''
        else:
            path = shell.relative(inp['path'], '') if isinstance(inp.get('path'), str) else ''
            if path is None:
                return None
        return dict(kind='glob', pattern=pattern, paths=[path], ignore_case=False)
    if name == 'Read':
        path = inp.get('file_path')
        rel = shell.relative(path, '') if isinstance(path, str) else None
        if not rel:
            return None
        return dict(kind='read', pattern=rel, paths=[])
    return None


def intents(calls):
    """A run's labelled intents in call order, and counts of what was left out:
    `unlabelled` (no edit after it), `truncated` (a Grep or Glob input cut
    short, which may have lost the path, glob or type that scoped it),
    `truncated_bash` (a Bash call cut inside its command, all of whose searches
    are dropped), and the Bash searches that can't be replayed, by reason."""
    found, cwd, counts = [], '', Counter()
    for call in calls:
        name, inp = call.get('name'), tool_input(call.get('input') or '')
        if name == 'Bash':
            raw = call.get('input') or ''
            command = inp.get('command')
            if inp.get('_truncated') and not closed(raw, 'command'):
                # The cut fell inside the command: none of its searches can be
                # trusted, and a `cd` in it may have moved the cwd anywhere.
                counts['truncated_bash'] += 1
                if re.search(r'(?:^|[;&|(\s])cd(?:\s|$)', partial(raw, 'command')):
                    cwd = None
                continue
            if isinstance(command, str):
                searches, cwd = shell.searches(command, cwd, counts)
                found.extend(('intent', s) for s in searches)
            continue
        if (path := edited(name, inp)) is not None:
            found.append(('edit', path))
            continue
        intent = tool_intent(name, inp)
        if intent is None:
            continue
        if inp.get('_truncated') and (intent['kind'] != 'read' or truncated_field(call)):
            counts['truncated'] += 1
            continue
        found.append(('intent', intent))
    labelled = []
    for i, (what, value) in enumerate(found):
        if what != 'intent':
            continue
        labels = sorted({v for w, v in found[i + 1:] if w == 'edit'})
        if labels:
            labelled.append({**value, 'labels': labels})
        else:
            counts['unlabelled'] += 1
    return labelled, counts


def closed(raw, key):
    """Whether the string field `key` of a call's raw input survived whole."""
    return bool(re.search(rf'"{key}":\s*"(?:[^"\\]|\\.)*"', raw))


def partial(raw, key):
    """What is left of a cut string field, raw, or '' when even its key was cut."""
    m = re.search(rf'"{key}":\s*"', raw)
    return raw[m.end():] if m else ''


def truncated_field(call):
    """Whether a Read's cut fell inside its file_path."""
    return not closed(call.get('input') or '', 'file_path')


def runs(path):
    """Every sample of one log: task, model, arm, epoch and its calls (None
    when the log predates the store's `tool_calls`)."""
    with zipfile.ZipFile(path) as z:
        names = z.namelist()
        header = json.loads(z.read('header.json' if 'header.json' in names
                                   else '_journal/start.json'))
        args = header['eval'].get('task_args') or {}
        model = header['eval']['model'].split('/', 1)[-1]
        for name in sorted(n for n in names if n.startswith('samples/')):
            sample = json.loads(z.read(name))
            calls = (sample.get('store') or {}).get('tool_calls')
            yield dict(task=args.get('task_id'), model=model,
                       arm=(sample.get('metadata') or {}).get('arm'),
                       epoch=sample.get('epoch'), sample=sample.get('id'),
                       calls=calls if isinstance(calls, list) else None)
