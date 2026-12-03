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


# The question set's checks (codecite_evals.repo_questions).

from codecite_evals import repo_questions  # noqa: E402


def question(i, **over):
    q = {
        "id": f"q{i}",
        "text": f"Where is the code that handles case number {i}?",
        "name": f"handler_{i}",
        "source": f"draw:378:{i}",
        "accepted": [{"path": f"dir{i % 4}/f{i}.c", "start": 10, "end": 20}],
    }
    q.update(over)
    return q


def full_set(n=24):
    return [question(i) for i in range(n)]


def test_check_set_accepts_a_good_set():
    assert repo_questions.check_set(full_set()) == []


@pytest.mark.parametrize("text", ["Where is vfs_read defined?", "Which function does the VFS READ of a file?"])
def test_check_set_refuses_name_in_text(text):
    qs = full_set()
    qs[0] = question(0, name="vfs_read", text=text)
    failures = repo_questions.check_set(qs)
    assert any(f.startswith("q0:") and "name" in f for f in failures)


def test_check_set_minimums():
    assert any("want at least 24" in f for f in repo_questions.check_set(full_set(23)))
    qs = full_set()
    qs[1]["id"] = "q0"
    assert any("q0: id used 2 times" in f for f in repo_questions.check_set(qs))
    qs = full_set()
    qs[2]["accepted"] = [{"path": "a.c", "start": 30, "end": 20}]
    assert any(f.startswith("q2:") and "start" in f for f in repo_questions.check_set(qs))


def test_check_set_missing_field():
    qs = full_set()
    del qs[3]["name"]
    assert any(f.startswith("q3: missing name") for f in repo_questions.check_set(qs))


def test_check_set_spread():
    qs = [question(i, accepted=[{"path": f"drivers/f{i}.c", "start": 1, "end": 2}]) for i in range(24)]
    assert any("drivers" in f and "at most half" in f for f in repo_questions.check_set(qs))


def git_tree(tmp_path):
    repo = tmp_path / "repo"
    (repo / "fs").mkdir(parents=True)
    (repo / "fs" / "r.c").write_text("/* x */\nssize_t vfs_read(struct file *f)\n{\n\treturn 0;\n}\n")
    run = lambda *a: subprocess.run(["git", "-C", str(repo), *a], check=True, capture_output=True, text=True)
    run("init", "-q")
    run("add", "-A")
    run("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "c")
    return repo, run("rev-parse", "HEAD").stdout.strip()


def test_check_against_tree(tmp_path):
    repo, commit = git_tree(tmp_path)
    good = question(0, name="vfs_read", accepted=[{"path": "fs/r.c", "start": 2, "end": 5}])
    assert repo_questions.check_against_tree([good], repo, commit) == []
    off = question(1, name="vfs_read", accepted=[{"path": "fs/r.c", "start": 1, "end": 5}])
    assert any(f.startswith("q1:") and "line 1" in f for f in repo_questions.check_against_tree([off], repo, commit))
    long = question(2, name="vfs_read", accepted=[{"path": "fs/r.c", "start": 2, "end": 9}])
    assert any(f.startswith("q2:") and "past" in f for f in repo_questions.check_against_tree([long], repo, commit))
    gone = question(3, name="vfs_read", accepted=[{"path": "fs/none.c", "start": 2, "end": 3}])
    assert any(f.startswith("q3:") and "fs/none.c" in f for f in repo_questions.check_against_tree([gone], repo, commit))
