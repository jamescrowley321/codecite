"""Check a repository question set: tasks/linux-questions/questions.toml.

Usage: uv run --locked python -m codecite_evals.repo_questions [--repo PATH]

Each question asks where a definition is, in an agent's words, and accepts
one or more whole definitions as `{path, start, end}` line ranges at the
task's pinned commit. `name` is the definition's identifier: the check uses
it, and it never reaches the sandbox. Prints one line per failure and exits
non-zero if there is any.

It checks that:
- the set is well-formed: enough questions, unique ids, every field, sane
  ranges, and no top-level directory holding more than half the questions;
- no question gives the answer away by naming the definition, as it is or
  with its `_`s read as spaces;
- with --repo (default $LINUX_REPO), every range is in a file at the pinned
  commit, starts on a line that names the definition and ends inside the file.
"""

import argparse
import json
import os
import subprocess
import sys
import tomllib
from collections import Counter
from pathlib import Path

from codecite_evals import config

TASK_ID = "linux-questions"
MIN_QUESTIONS = 24
FIELDS = {"id", "text", "name", "source", "accepted"}
STRING_FIELDS = {"id", "text", "name", "source"}


def spec(task_dir: Path) -> dict:
    return json.loads((task_dir / "task.json").read_text())


def load(task_dir: Path) -> list[dict]:
    return tomllib.loads((task_dir / "questions.toml").read_text())["question"]


def malformed(q: dict) -> str | None:
    missing = FIELDS - q.keys()
    if missing:
        return f"missing {', '.join(sorted(missing))}"
    wrong = sorted(f for f in STRING_FIELDS if not isinstance(q[f], str))
    if wrong:
        return f"{', '.join(wrong)} must be a string"
    accepted = q["accepted"]
    if not (isinstance(accepted, list) and accepted):
        return "accepted must be a non-empty list of {path, start, end}"
    for a in accepted:
        if not (isinstance(a, dict) and isinstance(a.get("path"), str)
                and isinstance(a.get("start"), int) and isinstance(a.get("end"), int)):
            return "accepted must be a non-empty list of {path, start, end}"
    return None


def check_set(questions: list[dict]) -> list[str]:
    """The checks that need only the file."""
    failures = []
    if len(questions) < MIN_QUESTIONS:
        failures.append(f"{len(questions)} questions; want at least {MIN_QUESTIONS}")
    ids = Counter(q["id"] for q in questions if isinstance(q.get("id"), str))
    failures += [f"{i}: id used {n} times" for i, n in ids.items() if n > 1]
    per_top = Counter()
    for q in questions:
        qid = q["id"] if isinstance(q.get("id"), str) else "?"
        problem = malformed(q)
        if problem:
            failures.append(f"{qid}: {problem}")
            continue
        extra = q.keys() - FIELDS
        if extra:
            failures.append(f"{qid}: unknown field {', '.join(sorted(extra))}")
        for a in q["accepted"]:
            if not 1 <= a["start"] <= a["end"]:
                failures.append(f"{qid}: {a['path']}: want 1 <= start <= end, got {a['start']}..{a['end']}")
        text, name = q["text"].lower(), q["name"].lower()
        if name in text or name.replace("_", " ") in text:
            failures.append(f"{qid}: the text gives the definition's name `{q['name']}` away")
        per_top.update({a["path"].split("/")[0] for a in q["accepted"]})
    for top, n in per_top.items():
        if 2 * n > len(questions):
            failures.append(f"{top}/: {n} of {len(questions)} questions; want at most half")
    return failures


def check_against_tree(questions: list[dict], repo: Path, commit: str) -> list[str]:
    """Every range is in a file at the commit, starts on a line naming the
    definition, and ends inside the file."""
    failures = []
    for q in questions:
        if malformed(q):
            continue  # check_set reports it
        for a in q["accepted"]:
            shown = subprocess.run(["git", "-C", str(repo), "show", f"{commit}:{a['path']}"], capture_output=True)
            if shown.returncode:
                failures.append(f"{q['id']}: {a['path']} is not a file at {commit[:12]}")
                continue
            lines = shown.stdout.decode("utf-8", "replace").splitlines()
            if a["end"] > len(lines):
                failures.append(f"{q['id']}: {a['path']}: end {a['end']} is past the file's {len(lines)} lines")
                continue
            if q["name"] not in lines[a["start"] - 1]:
                failures.append(f"{q['id']}: {a['path']} line {a['start']} doesn't name `{q['name']}`")
    return failures


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--repo", type=Path, default=os.environ.get("LINUX_REPO"))
    args = parser.parse_args(argv)
    task_dir = config.task_dir(TASK_ID)
    questions = load(task_dir)
    failures = check_set(questions)
    if args.repo:
        failures += check_against_tree(questions, Path(args.repo).expanduser(), spec(task_dir)["repo"]["commit"])
    else:
        print("no --repo or LINUX_REPO: labels not checked against the tree", file=sys.stderr)
    for failure in failures:
        print(failure)
    if failures:
        sys.exit(f"{len(failures)} failures")
    print(f"{len(questions)} questions: well-formed{', labels match the tree' if args.repo else ''}")


if __name__ == "__main__":
    main()
