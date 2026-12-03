"""The linux-questions task: its scorer, run as the sandbox runs it."""

import json
import subprocess
import sys
from pathlib import Path

import pytest

TASK = Path(__file__).resolve().parents[1] / "tasks" / "linux-questions"
READ = [{"path": "fs/read_write.c", "start": 552, "end": 570}]


def score(accepted, text, tmp_path):
    expected, answer = tmp_path / "expected.json", tmp_path / "answer.txt"
    expected.write_text(json.dumps({"accepted": accepted}))
    answer.unlink(missing_ok=True)
    if text is not None:
        answer.write_text(text)
    out = subprocess.run(
        [sys.executable, "-I", str(TASK / "score.py"), str(expected), str(answer)],
        capture_output=True, text=True, check=True,
    )
    return json.loads(out.stdout)


def test_exact_line_passes(tmp_path):
    verdict = score(READ, "location: fs/read_write.c:552\n", tmp_path)
    assert verdict["passed"] is True
    assert verdict["location"] == "fs/read_write.c:552"


@pytest.mark.parametrize("line,passed", [(552, True), (570, True), (551, False), (571, False)])
def test_range_edges(tmp_path, line, passed):
    verdict = score(READ, f"location: fs/read_write.c:{line}\n", tmp_path)
    assert verdict["passed"] is passed
    if not passed:
        assert verdict["reason"] == "line outside the definition"


@pytest.mark.parametrize("path", ["/work/project/fs/read_write.c", "./fs/read_write.c", "`fs/read_write.c"])
def test_path_prefixes_stripped(tmp_path, path):
    text = f"location: {path}:560\n" if not path.startswith("`") else f"location: `fs/read_write.c:560`\n"
    assert score(READ, text, tmp_path)["passed"] is True


def test_wrong_path_fails(tmp_path):
    verdict = score(READ, "location: fs/open.c:560\n", tmp_path)
    assert verdict["passed"] is False
    assert verdict["reason"] == "wrong file"


def test_no_file(tmp_path):
    verdict = score(READ, None, tmp_path)
    assert verdict["passed"] is False
    assert verdict["reason"] == "no answer file"


@pytest.mark.parametrize(
    "text",
    [
        "location: fs/read_write.c:552\nlocation: fs/read_write.c:553\n",
        "location: fs/read_write.c\n",
        "location: fs/read_write.c:552:5\n",
        "answer: fs/read_write.c:552\n",
        "It is vfs_read in fs/read_write.c, line 552.\n",
        "",
    ],
)
def test_malformed(tmp_path, text):
    verdict = score(READ, text, tmp_path)
    assert verdict["passed"] is False
    assert verdict["reason"].startswith("malformed")


def test_any_accepted_range(tmp_path):
    accepted = READ + [{"path": "fs/open.c", "start": 1420, "end": 1440}]
    assert score(accepted, "location: fs/open.c:1430\n", tmp_path)["passed"] is True
    assert score(accepted, "location: fs/read_write.c:560\n", tmp_path)["passed"] is True
