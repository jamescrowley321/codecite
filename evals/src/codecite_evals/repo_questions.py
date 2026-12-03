"""The linux-questions task (#378), and the check of its question set.

Usage: uv run --locked python -m codecite_evals.repo_questions [--repo PATH]

Each question asks where a definition is, in an agent's words, and accepts
one or more whole definitions as `{path, start, end}` line ranges at the
task's pinned commit, each starting at the comment attached above the
definition (where codecite's chunk starts) with `def` the line that names it
(default `start`). `name` is the definition's identifier: the check uses it,
and it never reaches the sandbox. Prints one line per failure and exits
non-zero if there is any.

It checks that:
- the set is well-formed: enough questions, unique ids, every field, sane
  ranges, and no top-level directory holding more than half the questions;
- no question gives the answer away: by every word of the definition's name
  (a word of the text starting with each), or by its file's name when that
  name is distinctive (it has a digit, `_` or `-`, or six letters or more);
- with --repo (default $LINUX_REPO), every range is in a file at the pinned
  commit, its `def` line names the definition, no comment line sits right
  above its start, and it ends inside the file.
"""

import argparse
import importlib.util
import json
import os
import re
import subprocess
import sys
import tomllib
from collections import Counter
from pathlib import Path

from inspect_ai import Task, task
from inspect_ai.dataset import Sample
from inspect_ai.scorer import Score, Target, accuracy, scorer, stderr
from inspect_ai.solver import TaskState
from inspect_ai.util import sandbox, store

from codecite_evals import config
from codecite_evals.task import coding_agent, condition_to_store, why_stopped

TASK_ID = "linux-questions"
MIN_QUESTIONS = 24
FIELDS = {"id", "text", "name", "source", "accepted"}
STRING_FIELDS = {"id", "text", "name", "source"}
WORD = re.compile(r"[a-z0-9]+")


def words(text: str) -> list[str]:
    return WORD.findall(text.lower())


def giveaway(q: dict) -> str | None:
    """How the text gives the answer away, or None."""
    said = words(q["text"])
    name = [w for w in re.split(r"[^a-z0-9]+", q["name"].lower()) if len(w) >= 2]
    if name and all(any(s == w or (len(w) >= 3 and s.startswith(w)) for s in said) for w in name):
        return f"the text has every word of the definition's name `{q['name']}`"
    joined = "".join(said)
    for a in q["accepted"]:
        stem = a["path"].rsplit("/", 1)[-1].rsplit(".", 1)[0].lower()
        bare = "".join(words(stem))
        distinctive = re.search(r"[0-9_\-]", stem) or len(bare) >= 6
        if distinctive and bare and bare in joined:
            return f"the text names the file `{a['path']}`"
    return None


def spec(task_dir: Path) -> dict:
    return json.loads((task_dir / "task.json").read_text())


def load(task_dir: Path) -> list[dict]:
    return tomllib.loads((task_dir / spec(task_dir)["questions"]).read_text())["question"]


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
                and isinstance(a.get("start"), int) and isinstance(a.get("end"), int)
                and isinstance(a.get("def", a.get("start")), int)):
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
            if not 1 <= a["start"] <= a.get("def", a["start"]) <= a["end"]:
                failures.append(f"{qid}: {a['path']}: want 1 <= start <= def <= end, got "
                                f"{a['start']}..{a.get('def', a['start'])}..{a['end']}")
        problem = giveaway(q)
        if problem:
            failures.append(f"{qid}: {problem}")
        per_top.update({a["path"].split("/")[0] for a in q["accepted"]})
    for top, n in per_top.items():
        if 2 * n > len(questions):
            failures.append(f"{top}/: {n} of {len(questions)} questions; want at most half")
    return failures


def check_against_tree(questions: list[dict], repo: Path, commit: str) -> list[str]:
    """Every range is in a file at the commit, names the definition on its
    `def` line, takes in the comment attached above it, and ends inside the
    file."""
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
            line = a.get("def", a["start"])
            if not 1 <= a["start"] <= line <= a["end"]:
                failures.append(f"{q['id']}: {a['path']}: want 1 <= start <= def <= end, got "
                                f"{a['start']}..{line}..{a['end']}")
                continue
            if a["end"] > len(lines):
                failures.append(f"{q['id']}: {a['path']}: end {a['end']} is past the file's {len(lines)} lines")
                continue
            if q["name"] not in lines[line - 1]:
                failures.append(f"{q['id']}: {a['path']} line {line} doesn't name `{q['name']}`")
            above = lines[a["start"] - 2].strip() if a["start"] > 1 else ""
            if above.endswith("*/") or above.startswith("//"):
                failures.append(f"{q['id']}: {a['path']}: a comment ends at line {a['start'] - 1}, right above start "
                                f"{a['start']}; start the range at the comment")
    return failures


def codecite_note(task_dir: Path) -> str:
    """The codecite arm's note: what the corpus holds and how a citation
    maps onto the answer's `location:` line."""
    tree = spec(task_dir)["tree"]
    return (
        f"The `codecite` command is on your PATH. Its corpus `eval` indexes the kernel source in `{tree}`. "
        '`codecite search eval "<query>"` prints ranked results with citations, and '
        '`codecite read eval "<citation>"` prints the text a citation points at. '
        "A citation such as `linux@7d0a66e4bb90:fs/open.c#L1400-L1440` may go on the `location:` line as it is, "
        "or as its path and first line (`fs/open.c:1400`)."
    )


def prompt(task_dir: Path, question: dict, arm: str) -> str:
    s = spec(task_dir)
    text = (
        (task_dir / s["prompt"]).read_text()
        .replace("{tree}", s["tree"])
        .replace("{answer_file}", s["answer"])
        .replace("{question}", question["text"])
    )
    return f"{text}\n\n{codecite_note(task_dir)}\n" if arm == "codecite" else text


@task
def linux_questions(arms: str = "ab") -> Task:
    """Where a definition is in the Linux kernel, one question per sample.
    arms="baseline" keeps only the baseline arm's samples, a calibration;
    arms="aa" runs two baseline arms. CodeGraph arms are refused: its index
    of Linux takes about 10 minutes and 10 GB at image build."""
    if arms not in config.ARMS:
        raise ValueError(f"arms must be one of {', '.join(config.ARMS)}, not {arms!r}")
    if any(condition == "codegraph" for _, condition in config.ARMS[arms]):
        raise ValueError(f"codegraph is not supported for {TASK_ID}: the image builds no CodeGraph index of Linux")
    task_dir = config.task_dir(TASK_ID)
    return Task(
        dataset=[
            Sample(
                id=f"{label}:{q['id']}",
                input=prompt(task_dir, q, condition),
                metadata={"arm": label, "condition": condition, "question": q["id"]},
            )
            for q in load(task_dir)
            for label, condition in config.ARMS[arms]
        ],
        solver=[condition_to_store(), coding_agent()],
        scorer=location(TASK_ID),
        sandbox=("docker", str(config.COMPOSE_OFFLINE)),
    )


def score_module(task_dir: Path):
    """The task's score.py, loaded on the host."""
    path = task_dir / spec(task_dir)["score"]
    module_spec = importlib.util.spec_from_file_location(f"{TASK_ID.replace('-', '_')}_score", path)
    module = importlib.util.module_from_spec(module_spec)
    module_spec.loader.exec_module(module)
    return module


@scorer(metrics=[accuracy(), stderr()])
def location(task_id: str):
    """Correct when the answer file's location is inside an accepted
    definition. The answer file is read back from the sandbox and judged on
    the host by score.py's `judge`, so nothing the agent leaves in the
    sandbox (a python3 on PATH, a process rewriting files) decides it."""
    task_dir = config.task_dir(task_id)
    s = spec(task_dir)
    by_id = {q["id"]: q for q in load(task_dir)}
    judge = score_module(task_dir).judge

    async def score(state: TaskState, target: Target) -> Score:
        q = by_id[state.metadata["question"]]
        try:
            text, problem = await sandbox().read_file(s["answer"]), None
        except FileNotFoundError:
            text, problem = None, "no answer file"
        except Exception:  # unreadable, not UTF-8, too large, a directory
            text, problem = None, "answer file is unreadable"
        verdict = judge({"accepted": q["accepted"]}, text, problem)
        stopped, sandbox_error = store().get("stopped"), store().get("sandbox_error")
        passed = verdict.get("passed") is True and not stopped
        return Score(
            value=1 if passed else 0,
            answer=verdict.get("location"),
            explanation=f"{why_stopped(stopped, sandbox_error)}{verdict.get('reason')}",
            metadata={
                "stopped": stopped,
                "sandbox_error": sandbox_error,
                "question": q["id"],
                "reason": verdict.get("reason"),
            },
        )

    return score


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
