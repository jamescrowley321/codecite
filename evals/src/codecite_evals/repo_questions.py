"""The linux-questions task (#378): facts about a deliberately changed Linux kernel.

    uv run --locked inspect eval codecite_evals/linux_questions --model <model>
    LINUX_REPO=~/repos/linux uv run --locked python -m codecite_evals.repo_questions

One sample per question per arm, from tasks/linux-questions/questions.toml,
over the kernel at the pin after tasks/linux-questions/changes.toml
(changed_tree.py; design: docs/superpowers/specs/2026-12-05-linux-changed-tree-design.md).
The agent writes `answer: <value>` and `location: <path>:<line>`; it passes
when the answer is an accepted form and the line is inside an accepted range.
A failure whose answer is the real kernel's is `from memory`. Each range
starts at the comment attached above the definition, where codecite's chunk
starts; `def` is the line naming it (default `start`). The answers never
enter the sandbox: the scorer reads the answer file back and judges it here.
Run as a module, it applies the changes to the pin and checks them and the
labels.
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

from inspect_ai import Task, task
from inspect_ai.dataset import Sample
from inspect_ai.scorer import Score, Target, accuracy, scorer, stderr
from inspect_ai.solver import TaskState
from inspect_ai.util import sandbox, store

from codecite_evals import changed_tree, config
from codecite_evals.task import codegraph_note, coding_agent, condition_to_store, why_stopped

TASK_ID = "linux-questions"
# `<path>:<line>`, or a codecite citation `<source>@<commit>:<path>#L<a>-L<b>`
# (its first line counts).
LOCATION = re.compile(
    r"^(?:[\w.\-]+@[0-9a-f]+:)?(?P<path>[^:\s#]+)(?::(?P<line>[0-9]+)|#L(?P<first>[0-9]+)(?:-L[0-9]+)?)$"
)


def spec(task_dir: Path) -> dict:
    return json.loads((task_dir / "task.json").read_text())


def load(task_dir: Path) -> list[dict]:
    return tomllib.loads((task_dir / spec(task_dir)["questions"]).read_text())["question"]


def load_tasks(task_dir: Path) -> list[dict]:
    """The questions that use a changed fact inside a piece of work (tasks.toml)."""
    return tomllib.loads((task_dir / spec(task_dir)["tasks"]).read_text())["question"]


def clean(value: str) -> str:
    """Without surrounding whitespace, quotes, backticks or a final full stop."""
    while True:
        stripped = value.strip().strip("`\"'").removesuffix(".")
        if stripped == value:
            return value
        value = stripped


def norm(value: str) -> str:
    """An answer form without case, spaces, a leading `./`, a call's `()` or
    surrounding parentheses: `(16 * 1024*1024)` is `16*1024*1024`."""
    value = re.sub(r"\s+", "", clean(value).casefold()).removeprefix("./").removesuffix("()")
    while value.startswith("(") and value.endswith(")"):
        value = value[1:-1]
    return value


def same(a: str, b: str) -> bool:
    """One answer form against another, as `norm` gives them: numbers by
    value (`0x40` is `64`), an errno with or without its minus."""
    a, b = norm(a), norm(b)
    if a == b or a.removeprefix("-") == b.removeprefix("-") and a.lstrip("-").startswith("e"):
        return True
    try:
        return int(a, 0) == int(b, 0)
    except ValueError:
        return False


def memories(question: dict) -> list[str]:
    """The real kernel's answer, in each form it may be given."""
    m = question["memory"]
    return [m] if isinstance(m, str) else list(m)


KEYS = ("answer", "location")
MALFORMED = "malformed: want exactly the lines `answer: ...` and `location: <path>:<line>`"


def judge(question: dict, text: str | None, tree: str, cite: bool = True) -> tuple[bool, str, str | None, str | None]:
    """(passed, reason, answer, location) for an answer file's text (None: no
    file). Reasons, first that applies: malformed, from memory (the real
    kernel's answer), wrong answer, wrong location; else correct. With
    cite=False the file holds the answer line alone and no location is judged."""
    keys = KEYS if cite else ("answer",)
    malformed = MALFORMED if cite else "malformed: want exactly the line `answer: ...`"
    if text is None:
        return False, "malformed: no answer file", None, None
    fields = {}
    for line in (l for l in text.splitlines() if l.strip()):
        key, sep, value = line.partition(":")
        key = key.strip().lower()
        if not sep or key not in keys or key in fields:
            return False, malformed, None, None
        fields[key] = value
    if set(fields) != set(keys):
        return False, malformed, None, None
    if not cite:
        answer = clean(fields["answer"]).removeprefix(tree.rstrip("/") + "/")
        if any(same(answer, a) for a in question["answer"]):
            return True, "correct", answer, None
        if any(same(answer, m) for m in memories(question)):
            return False, "from memory", answer, None
        return False, "wrong answer", answer, None
    m = LOCATION.match(clean(fields["location"]))
    if not m:
        return False, MALFORMED, None, None
    answer = clean(fields["answer"]).removeprefix(tree.rstrip("/") + "/")
    path = m["path"].removeprefix(tree.rstrip("/") + "/").removeprefix("./")
    line = int(m["line"] or m["first"])
    where = f"{path}:{line}"
    if not any(same(answer, a) for a in question["answer"]):
        if any(same(answer, m) for m in memories(question)):
            return False, "from memory", answer, where
        return False, "wrong answer", answer, where
    if not any(a["path"] == path and a["start"] <= line <= a["end"] for a in question["accepted"]):
        return False, "wrong location", answer, where
    return True, "correct", answer, where


def judge_task(question: dict, text: str | None) -> tuple[bool, str, str | None, None]:
    """(passed, reason, value, None) for what a task question's agent wrote:
    the first `pattern` match's group is judged like an answer line."""
    if text is None:
        return False, "malformed: no answer file", None, None
    m = re.search(question["pattern"], text)
    if not m:
        return False, f"malformed: nothing matches `{question['pattern']}`", None, None
    value = clean(m.group(1))
    if any(same(value, a) for a in question["answer"]):
        return True, "correct", value, None
    if any(same(value, x) for x in memories(question)):
        return False, "from memory", value, None
    return False, "wrong answer", value, None


def check_labels(questions: list[dict], tree: Path, change_ids: set[str]) -> list[str]:
    """Every range is ordered, inside its file in the changed tree, names the
    definition on its `def` line (the range's own `name`, if it has one), and takes in the comment right above it;
    no `memory` is among its question's answers; every change named exists."""
    failures = []
    for q in questions:
        if any(same(m, a) for m in memories(q) for a in q["answer"]):
            failures.append(f"{q['id']}: a memory answer {q['memory']!r} is among its answers")
        for c in q.get("changes", []):
            if c not in change_ids:
                failures.append(f"{q['id']}: no change {c!r}")
        for a in q["accepted"]:
            where, start, end, at = f"{q['id']}: {a['path']}", a["start"], a["end"], a.get("def", a["start"])
            p = Path(tree, a["path"])
            if not p.is_file():
                failures.append(f"{where} is not a file in the changed tree")
                continue
            lines = p.read_bytes().decode("utf-8", "replace").splitlines()
            if not 1 <= start <= at <= end <= len(lines):
                failures.append(f"{where}: want 1 <= start <= def <= end <= {len(lines)}, got {start}, {at}, {end}")
            elif a.get("name", q["name"]) not in lines[at - 1]:
                failures.append(f"{where}: line {at} doesn't name `{a.get('name', q['name'])}`")
            elif start > 1 and (lines[start - 2].strip().endswith("*/") or lines[start - 2].strip().startswith("//")):
                failures.append(f"{where}: a comment ends right above line {start}; start the range at it")
    return failures


def prompt(task_dir: Path, question: dict, condition: str, cite: bool = True, embed: bool = False) -> str:
    s = spec(task_dir)
    template = s["prompt_task"] if embed else s["prompt"] if cite else s["prompt_answer"]
    cite = cite and not embed
    text = (
        (task_dir / template).read_text()
        .replace("{tree}", s["tree"])
        .replace("{answer_file}", s["answer"])
        .replace("{question}", question["task" if embed else "text"])
    )
    if condition == "codegraph":
        return f"{text}\n\n{codegraph_note(task_dir)}\n"
    if condition != "codecite":
        return text
    return (
        f"{text}\n\nThe `codecite` command is on your PATH. Its corpus `eval` indexes the kernel source in "
        f'`{s["tree"]}`. `codecite search eval "<query>"` prints ranked results with citations, and '
        '`codecite read eval "<citation>"` prints the text a citation points at.'
        + (" A citation may go on the `location:` line as it is." if cite else "")
        + "\n"
    )


@task
def linux_questions(arms: str = "ab", cite: bool = True, embed: bool = False) -> Task:
    """arms="baseline" is a calibration. A CodeGraph arm (arms="tools") needs
    an image staged with CODEGRAPH_INDEX=1 (prepare.sh), which indexes Linux
    with CodeGraph at build time."""
    if arms not in config.ARMS:
        raise ValueError(f"arms must be one of {', '.join(config.ARMS)}, not {arms!r}")
    task_dir = config.task_dir(TASK_ID)
    return Task(
        dataset=[
            Sample(
                id=f"{label}:{q['id']}",
                input=prompt(task_dir, q, condition, cite, embed),
                metadata={"arm": label, "condition": condition, "question": q["id"]},
            )
            for q in (load_tasks(task_dir) if embed else load(task_dir))
            for label, condition in config.ARMS[arms]
        ],
        solver=[condition_to_store(), coding_agent()],
        scorer=location(cite, embed),
        sandbox=("docker", str(config.COMPOSE_OFFLINE)),
    )


@scorer(metrics=[accuracy(), stderr()])
def location(cite: bool = True, embed: bool = False):
    """Reads the answer file back from the sandbox and judges it here, so
    nothing the agent leaves in the sandbox decides the score."""
    task_dir = config.task_dir(TASK_ID)
    s = spec(task_dir)
    by_id = {q["id"]: q for q in (load_tasks(task_dir) if embed else load(task_dir))}

    async def score(state: TaskState, target: Target) -> Score:
        q = by_id[state.metadata["question"]]
        try:
            text = await sandbox().read_file(s["answer"])
        except Exception:  # missing, unreadable, not UTF-8 or a directory
            text = None
        if embed:
            passed, reason, answer, where = judge_task(q, text)
        else:
            passed, reason, answer, where = judge(q, text, s["tree"], cite)
        stopped, sandbox_error = store().get("stopped"), store().get("sandbox_error")
        return Score(
            value=1 if passed and not stopped else 0,
            answer=f"{answer} @ {where}" if where else answer,
            explanation=f"{why_stopped(stopped, sandbox_error)}{reason}",
            metadata={
                "stopped": stopped, "sandbox_error": sandbox_error, "question": q["id"], "kind": q.get("kind"), "reason": reason,
            },
        )

    return score


def main(argv=None):
    parser = argparse.ArgumentParser(description="Check linux-questions' changes and labels against the changed tree.")
    parser.add_argument("--repo", type=Path, default=os.environ.get("LINUX_REPO") or Path.home() / "repos/linux")
    repo = parser.parse_args(argv).repo.expanduser()
    task_dir = config.task_dir(TASK_ID)
    s, questions = spec(task_dir), load(task_dir)
    changes = changed_tree.load(task_dir / s["changes"])
    with tempfile.TemporaryDirectory() as tmp:
        archive = subprocess.run(["git", "-C", str(repo), "archive", s["repo"]["commit"]], capture_output=True, check=True)
        subprocess.run(["tar", "-x", "-C", tmp], input=archive.stdout, check=True)
        changed_tree.apply(changes, Path(tmp))
        failures = changed_tree.check(changes, Path(tmp)) + check_labels(questions, Path(tmp), {c["id"] for c in changes})
    print("\n".join(failures) or f"{len(questions)} questions: labels match the changed tree")
    sys.exit(1 if failures else 0)


if __name__ == "__main__":
    main()
