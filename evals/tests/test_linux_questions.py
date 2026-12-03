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
    (repo / "fs" / "r.c").write_text("/* x */\n\nssize_t vfs_read(struct file *f)\n{\n\treturn 0;\n}\n")
    run = lambda *a: subprocess.run(["git", "-C", str(repo), *a], check=True, capture_output=True, text=True)
    run("init", "-q")
    run("add", "-A")
    run("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "c")
    return repo, run("rev-parse", "HEAD").stdout.strip()


def test_check_against_tree(tmp_path):
    repo, commit = git_tree(tmp_path)
    good = question(0, name="vfs_read", accepted=[{"path": "fs/r.c", "start": 3, "end": 6}])
    assert repo_questions.check_against_tree([good], repo, commit) == []
    off = question(1, name="vfs_read", accepted=[{"path": "fs/r.c", "start": 1, "end": 5}])
    assert any(f.startswith("q1:") and "line 1" in f for f in repo_questions.check_against_tree([off], repo, commit))
    long = question(2, name="vfs_read", accepted=[{"path": "fs/r.c", "start": 3, "end": 9}])
    assert any(f.startswith("q2:") and "past" in f for f in repo_questions.check_against_tree([long], repo, commit))
    gone = question(3, name="vfs_read", accepted=[{"path": "fs/none.c", "start": 2, "end": 3}])
    assert any(f.startswith("q3:") and "fs/none.c" in f for f in repo_questions.check_against_tree([gone], repo, commit))


# The Inspect task, and prepare.sh's staging of it.

import shutil  # noqa: E402

from codecite_evals import _registry, config  # noqa: E402

TASK_QUESTIONS = repo_questions.load(TASK)


def test_is_registered():
    assert callable(_registry.linux_questions)


def test_task_samples():
    dataset = repo_questions.linux_questions().dataset
    assert len(dataset) == 2 * len(TASK_QUESTIONS)
    assert {s.id for s in dataset} == {f"{a}:{q['id']}" for q in TASK_QUESTIONS for a in ("baseline", "codecite")}
    by_id = {q["id"]: q for q in TASK_QUESTIONS}
    for s in dataset:
        arm, _, qid = s.id.partition(":")
        assert s.metadata == {"arm": arm, "condition": arm, "question": qid}
        q = by_id[qid]
        assert q["text"] in s.input
        assert q["name"] not in s.input
        assert all(f"{a['path']}:" not in s.input for a in q["accepted"])
        assert "/work/project" in s.input and "/work/answer.txt" in s.input


def test_codecite_note_only_in_codecite_arm():
    for s in repo_questions.linux_questions().dataset:
        assert ("codecite search eval" in s.input) == (s.metadata["condition"] == "codecite")


def test_tools_arms_refused():
    with pytest.raises(ValueError, match="codegraph"):
        repo_questions.linux_questions(arms="tools")


def test_prepare_stages_repo_questions(tmp_path):
    repo, commit = git_tree(tmp_path)
    root = tmp_path / "root"
    inspect = root / "evals" / "inspect"
    inspect.mkdir(parents=True)
    src = Path(__file__).resolve().parents[1] / "inspect"
    for name in ("prepare.sh", "Dockerfile", "pi-models.json"):
        shutil.copy(src / name, inspect / name)
    task = root / "evals" / "tasks" / "linux-questions"
    shutil.copytree(TASK, task)
    spec = json.loads((task / "task.json").read_text())
    spec["repo"]["commit"] = commit
    (task / "task.json").write_text(json.dumps(spec))
    binary = tmp_path / "codecite"
    binary.write_text("#!/bin/sh\n")
    out = subprocess.run(
        ["bash", str(inspect / "prepare.sh"), "linux-questions"],
        env={"PATH": "/usr/bin:/bin", "HOME": str(tmp_path), "LINUX_REPO": str(repo), "CODECITE": str(binary)},
        capture_output=True, text=True,
    )
    assert out.returncode == 0, out.stderr
    build = inspect / "build"
    assert (build / "project" / "fs" / "r.c").is_file()
    corpus = (build / "corpus.toml").read_text()
    assert 'url = "/work/project"' in corpus and 'commit = "@COMMIT@"' in corpus and 'name = "linux"' in corpus
    dockerfile = (build / "Dockerfile").read_text()
    assert "ARG CODEGRAPH_INDEX=0" in dockerfile and "ARG ONE_COMMIT=1" in dockerfile
    assert (build / "COMMIT").read_text().strip() == commit
    assert (build / "warm.sh").read_text() == ""


# Final-review fixes: a label covers the comment attached above its
# definition (codecite's chunk starts there), and no question gives the
# answer away by its name's words or its file's name.


def commented_tree(tmp_path):
    repo = tmp_path / "repo2"
    (repo / "fs").mkdir(parents=True)
    (repo / "fs" / "r.c").write_text(
        "int x;\n\n/*\n * Read a file.\n */\nssize_t vfs_read(struct file *f)\n{\n\treturn 0;\n}\n"
    )
    run = lambda *a: subprocess.run(["git", "-C", str(repo), *a], check=True, capture_output=True, text=True)
    run("init", "-q")
    run("add", "-A")
    run("-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "c")
    return repo, run("rev-parse", "HEAD").stdout.strip()


def test_label_covers_the_attached_comment(tmp_path):
    repo, commit = commented_tree(tmp_path)
    whole = question(0, name="vfs_read", accepted=[{"path": "fs/r.c", "start": 3, "def": 6, "end": 9}])
    assert repo_questions.check_against_tree([whole], repo, commit) == []
    bare = question(1, name="vfs_read", accepted=[{"path": "fs/r.c", "start": 6, "end": 9}])
    assert any(f.startswith("q1:") and "comment" in f for f in repo_questions.check_against_tree([bare], repo, commit))
    wrong_def = question(2, name="vfs_read", accepted=[{"path": "fs/r.c", "start": 3, "def": 4, "end": 9}])
    assert any(f.startswith("q2:") and "line 4" in f for f in repo_questions.check_against_tree([wrong_def], repo, commit))


def test_check_set_def_inside_range():
    qs = full_set()
    qs[0]["accepted"] = [{"path": "a/b.c", "start": 10, "def": 30, "end": 20}]
    assert any(f.startswith("q0:") and "def" in f for f in repo_questions.check_set(qs))


@pytest.mark.parametrize(
    "name,path,text",
    [
        ("vfs_read", "fs/read_write.c", "Where is the VFS-level function that reads a file?"),
        ("mfp_timer_c_handler", "arch/m68k/atari/time.c", "Which interrupt handler runs the MFP's timer C tick?"),
        ("max5432_probe", "drivers/iio/potentiometer/max5432.c", "Which probe function sets up the MAX5432 potentiometer?"),
        ("adv7393_write", "drivers/media/i2c/adv7393.c", "In the ADV7393 encoder driver, which helper writes a register?"),
    ],
)
def test_check_set_refuses_giveaways(name, path, text):
    qs = full_set()
    qs[0] = question(0, name=name, text=text, accepted=[{"path": path, "start": 1, "end": 2}])
    assert any(f.startswith("q0:") for f in repo_questions.check_set(qs))


def test_check_set_allows_a_common_file_stem():
    qs = full_set()
    qs[0] = question(0, name="ahash_alg_instance", text="Which crypto helper goes from a hash transform to its template instance?",
                     accepted=[{"path": "include/crypto/internal/hash.h", "start": 1, "end": 2}])
    assert repo_questions.check_set(qs) == []


def test_one_commit_image_has_ripgrep_and_a_packed_repo():
    """Both arms search a 1.4 GB tree: rg is installed for a repo-questions
    image, and the one-commit repository is packed so a recursive grep
    doesn't walk ~90k loose objects."""
    dockerfile = (Path(__file__).resolve().parents[1] / "inspect" / "Dockerfile").read_text()
    block = dockerfile[dockerfile.index("ARG ONE_COMMIT=0"):]
    assert 'if [ "$ONE_COMMIT" = 1 ]; then' in block
    assert "ripgrep" in block and "git gc" in block


# Review round 1 (#384).


@pytest.mark.parametrize(
    "text",
    [
        "location: linux@7d0a66e4bb90:fs/read_write.c#L552-L581\n",
        "location: linux@7d0a66e4bb90:fs/read_write.c#L560\n",
        "location: fs/read_write.c#L556-L570\n",
    ],
)
def test_codecite_citation_form_scores(tmp_path, text):
    assert score(READ, text, tmp_path)["passed"] is True


def test_codecite_citation_outside_fails(tmp_path):
    verdict = score(READ, "location: linux@7d0a66e4bb90:fs/read_write.c#L540-L551\n", tmp_path)
    assert verdict["passed"] is False and verdict["reason"] == "line outside the definition"


@pytest.mark.parametrize(
    "entry",
    [
        {"path": "fs/r.c", "start": 3, "def": 50, "end": 6},
        {"path": "fs/r.c", "start": 0, "end": 6},
        {"path": "fs/r.c", "start": 30, "end": 40},
    ],
)
def test_check_against_tree_reports_bad_ranges_without_crashing(tmp_path, entry):
    repo, commit = git_tree(tmp_path)
    failures = repo_questions.check_against_tree([question(0, name="vfs_read", accepted=[entry])], repo, commit)
    assert any(f.startswith("q0:") for f in failures)


def test_one_commit_image_writes_no_start_tarball():
    dockerfile = (Path(__file__).resolve().parents[1] / "inspect" / "Dockerfile").read_text()
    assert '{ [ "$ONE_COMMIT" = 1 ] || git archive -o /opt/project-start.tar HEAD; }' in dockerfile


class FakeSandbox:
    def __init__(self, answer):
        self.answer = answer
        self.ran = []

    async def read_file(self, path, text=True):
        if self.answer is None:
            raise FileNotFoundError(path)
        return self.answer

    async def exec(self, *a, **k):  # the scorer must not trust the sandbox to score
        self.ran.append(a)
        raise AssertionError("scored inside the sandbox")


@pytest.mark.parametrize("answer,value", [("location: fs/read_write.c:560\n", 1), ("location: fs/open.c:1\n", 0), (None, 0)])
def test_scorer_scores_on_the_host(monkeypatch, answer, value):
    import asyncio
    from types import SimpleNamespace

    fake = FakeSandbox(answer)
    monkeypatch.setattr(repo_questions, "sandbox", lambda: fake)
    monkeypatch.setattr(repo_questions, "store", lambda: {})
    qid = TASK_QUESTIONS[0]["id"]
    if answer and "read_write" in answer:
        assert TASK_QUESTIONS[0]["accepted"][0]["path"] == "fs/read_write.c"
    state = SimpleNamespace(metadata={"question": qid})
    result = asyncio.run(repo_questions.location(repo_questions.TASK_ID)(state, None))
    assert result.value == value
    assert fake.ran == []
