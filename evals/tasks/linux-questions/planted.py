"""Prove score.py sound on every question in questions.toml, the way the
sandbox runs it (`python3 -I score.py <expected.json> <answer file>`): each
reference answer passes, and a wrong file, a line past the definition, a
missing file and malformed output each fail. Stdlib only; no Linux checkout,
model key or Docker.

    python3 evals/tasks/linux-questions/planted.py
"""

import json
import subprocess
import sys
import tempfile
import tomllib
from pathlib import Path

HERE = Path(__file__).resolve().parent


def run(expected, text, tmp):
    """score.py's verdict on an answer file holding text (None: no file)."""
    spec, answer = tmp / "expected.json", tmp / "answer.txt"
    spec.write_text(json.dumps(expected))
    answer.unlink(missing_ok=True)
    if text is not None:
        answer.write_text(text)
    out = subprocess.run([sys.executable, "-I", str(HERE / "score.py"), str(spec), str(answer)], capture_output=True, text=True, check=True)
    return json.loads(out.stdout)


def cases(q, others):
    """(name, answer file text or None, should pass) for one question."""
    first = q["accepted"][0]
    path, start, end = first["path"], first["start"], first["end"]
    paths = {a["path"] for a in q["accepted"]}
    elsewhere = next((a for o in others for a in o["accepted"] if a["path"] not in paths), None)
    yield "reference", f"location: {path}:{start}\n", True
    yield "last line", f"location: {path}:{end}\n", True
    yield "absolute, quoted", f"\n  Location:  `/work/project/{path}:{start}`.\n", True
    yield "codecite citation", f"location: linux@7d0a66e4bb90:{path}#L{start}-L{end}\n", True
    for a in q["accepted"][1:]:
        yield f"accepted {a['path']}", f"location: {a['path']}:{a['start']}\n", True
    if not any(a["path"] == path and a["start"] <= end + 1 <= a["end"] for a in q["accepted"]):
        yield "line past the definition", f"location: {path}:{end + 1}\n", False
    if elsewhere:
        yield "another question's file", f"location: {elsewhere['path']}:{elsewhere['start']}\n", False
    yield "missing file", None, False
    yield "empty file", "", False
    yield "path only", f"location: {path}\n", False
    yield "with a column", f"location: {path}:{start}:1\n", False
    yield "an extra line", f"location: {path}:{start}\nwhy: it is there\n", False
    yield "prose", f"It is in {path} at line {start}.\n", False


def main():
    questions = tomllib.loads((HERE / "questions.toml").read_text())["question"]
    failures, total = [], 0
    with tempfile.TemporaryDirectory() as d:
        tmp = Path(d)
        for q in questions:
            expected = {"accepted": q["accepted"]}
            for name, text, should_pass in cases(q, [o for o in questions if o is not q]):
                total += 1
                verdict = run(expected, text, tmp)
                if verdict["passed"] != should_pass:
                    failures.append(f"{q['id']}: {name}: want {'pass' if should_pass else 'fail'}, got {verdict}")
    for failure in failures:
        print(failure)
    if failures:
        sys.exit(f"{len(failures)} of {total} cases scored wrong")
    print(f"{len(questions)} questions, {total} cases: every reference passes and every planted answer fails")


if __name__ == "__main__":
    main()
