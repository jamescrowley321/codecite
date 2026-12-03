"""Score one linux-questions answer. The task's scorer loads this file on the
host and calls `judge` on the answer text it reads back from the sandbox
after the agent exits; `python3 -I score.py <expected.json> <answer file>`
(planted.py, check.sh) prints the same verdict: {"passed", "reason",
"location"}.

expected is the question's `accepted` from questions.toml, which never enters
the sandbox: {"accepted": [{"path", "start", "end"}, ...]}, each a whole
definition's lines. The answer file holds exactly one line:

    location: <path>:<line>

The path is relative to the tree's root; a leading `/work/project/` or `./`
is dropped. A codecite citation (`linux@<commit>:<path>#L<start>-L<end>`, or
`<path>#L<line>`) counts as its path and first line. A sample passes when
the path is an accepted one and the line falls inside that entry's start..end, ends included. Comparison ignores
surrounding whitespace, quotes and backticks, and a trailing full stop.
Stdlib only.
"""

import json
import re
import sys
from pathlib import Path

TREE = "/work/project/"
LOCATION = re.compile(
    r"^(?:[A-Za-z0-9_.\-]+@[0-9a-f]+:)?(?P<path>[^:\s#]+)"
    r"(?::(?P<line>[0-9]+)|#L(?P<first>[0-9]+)(?:-L[0-9]+)?)$"
)
MALFORMED = "malformed: want exactly one line `location: <path>:<line>`"


def clean(value):
    """Without surrounding whitespace, quotes, backticks or a final full stop,
    in any nesting."""
    while True:
        stripped = value.strip().strip("`\"'").removesuffix(".")
        if stripped == value:
            return value
        value = stripped


def read(path):
    """The answer file's text, None when there is none, or why it can't be read."""
    if not path.is_file():
        return None, "no answer file"
    try:
        return path.read_text(), None
    except (OSError, UnicodeDecodeError):
        return None, "answer file is unreadable"


def parse(text):
    """The answer's (path, line), or None and why it can't be read."""
    lines = [line for line in text.splitlines() if line.strip()]
    if len(lines) != 1:
        return None, MALFORMED
    key, sep, value = lines[0].partition(":")
    if not sep or key.strip().lower() != "location":
        return None, MALFORMED
    m = LOCATION.match(clean(value))
    if not m:
        return None, MALFORMED
    where = m["path"]
    for prefix in (TREE, "./"):
        where = where.removeprefix(prefix)
    return (where, int(m["line"] or m["first"])), None


def judge(expected, text, problem="no answer file"):
    """The verdict on an answer's text (None: no answer, for `problem`). The
    task's scorer calls this on the host, with the text it read back from
    the sandbox, so nothing the agent leaves there decides the score."""
    if text is None:
        return {"passed": False, "reason": problem, "location": None}
    answer, problem = parse(text)
    if answer is None:
        return {"passed": False, "reason": problem, "location": None}
    where, line = answer
    location = f"{where}:{line}"
    same_file = [a for a in expected["accepted"] if a["path"] == where]
    if not same_file:
        return {"passed": False, "reason": "wrong file", "location": location}
    if not any(a["start"] <= line <= a["end"] for a in same_file):
        return {"passed": False, "reason": "line outside the definition", "location": location}
    return {"passed": True, "reason": "in the definition", "location": location}


def verdict(expected, answer_path):
    text, problem = read(answer_path)
    return judge(expected, text, problem)


def main():
    expected = json.loads(Path(sys.argv[1]).read_text())
    print(json.dumps(verdict(expected, Path(sys.argv[2]))))


if __name__ == "__main__":
    main()
