"""The linux-questions task: its judge, samples, scorer and label check."""

import asyncio
import subprocess
from types import SimpleNamespace

import pytest

from codecite_evals import _registry, config, repo_questions as rq

TASK_DIR = config.task_dir(rq.TASK_ID)
QUESTIONS = rq.load(TASK_DIR)
READ = [{"path": "fs/read_write.c", "start": 550, "def": 552, "end": 581}]


@pytest.mark.parametrize(
    "text,passed,reason",
    [
        ("location: fs/read_write.c:552\n", True, "in the definition"),
        ("location: fs/read_write.c:550", True, "in the definition"),
        ("\n Location: `/work/project/fs/read_write.c:581`.\n", True, "in the definition"),
        ("location: linux@7d0a66e4bb90:fs/read_write.c#L550-L581", True, "in the definition"),
        ("location: fs/read_write.c:582", False, "line outside the definition"),
        ("location: fs/open.c:560", False, "wrong file"),
        (None, False, "no answer file"),
        ("", False, "malformed"),
        ("location: fs/read_write.c", False, "malformed"),
        ("location: fs/read_write.c:552:5", False, "malformed"),
        ("location: fs/read_write.c:552\nlocation: fs/read_write.c:553", False, "malformed"),
        ("It is in fs/read_write.c at line 552.", False, "malformed"),
    ],
)
def test_judge(text, passed, reason):
    got = rq.judge(READ, text, "/work/project")
    assert got[0] is passed and got[1].startswith(reason)


def test_samples_carry_the_question_but_not_the_answer():
    assert callable(_registry.linux_questions)
    dataset = rq.linux_questions().dataset
    assert len(dataset) == 2 * len(QUESTIONS)
    by_id = {q["id"]: q for q in QUESTIONS}
    for s in dataset:
        q = by_id[s.metadata["question"]]
        assert q["text"] in s.input and q["name"] not in s.input
        assert not any(f"{a['path']}:" in s.input for a in q["accepted"])
        assert ("codecite search eval" in s.input) == (s.metadata["condition"] == "codecite")


def test_codegraph_arms_refused():
    with pytest.raises(ValueError, match="codegraph"):
        rq.linux_questions(arms="tools")


@pytest.mark.parametrize("answer,value", [("location: fs/read_write.c:560", 1), ("location: fs/open.c:1", 0), (None, 0)])
def test_scorer_judges_the_answer_read_back(monkeypatch, answer, value):
    class Sandbox:
        async def read_file(self, path):
            if answer is None:
                raise FileNotFoundError(path)
            return answer

    monkeypatch.setattr(rq, "sandbox", Sandbox)
    monkeypatch.setattr(rq, "store", dict)
    q = next(q for q in QUESTIONS if q["accepted"][0]["path"] == "fs/read_write.c")
    result = asyncio.run(rq.location()(SimpleNamespace(metadata={"question": q["id"]}), None))
    assert result.value == value


def tree(tmp_path):
    repo = tmp_path / "repo"
    (repo / "fs").mkdir(parents=True)
    (repo / "fs" / "r.c").write_text("int x;\n\n/*\n * Read.\n */\nssize_t vfs_read(void)\n{\n\treturn 0;\n}\n")

    def git(*a):
        return subprocess.run(["git", "-C", str(repo), *a], check=True, capture_output=True, text=True).stdout

    git("init", "-q")
    git("add", "-A")
    git("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "c")
    return repo, git("rev-parse", "HEAD").strip()


@pytest.mark.parametrize(
    "label,problem",
    [
        ({"start": 3, "def": 6, "end": 9}, None),
        ({"start": 6, "end": 9}, "a comment ends right above"),
        ({"start": 3, "def": 4, "end": 9}, "doesn't name"),
        ({"start": 3, "def": 6, "end": 12}, "want 1 <= start"),
        ({"start": 3, "def": 60, "end": 9}, "want 1 <= start"),
    ],
)
def test_check_labels(tmp_path, label, problem):
    repo, commit = tree(tmp_path)
    q = {"id": "q", "name": "vfs_read", "accepted": [{"path": "fs/r.c", **label}]}
    failures = rq.check_labels([q], repo, commit)
    assert failures == [] if problem is None else (len(failures) == 1 and problem in failures[0])
