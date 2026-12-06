"""The linux-questions task: its judge, samples, scorer and label check."""

import asyncio
import re
import subprocess
from types import SimpleNamespace

import pytest

from codecite_evals import _registry, changed_tree as ct, config, repo_questions as rq

TASK_DIR = config.task_dir(rq.TASK_ID)
QUESTIONS = rq.load(TASK_DIR)
READ = [{"path": "fs/read_write.c", "start": 550, "def": 552, "end": 581}]


Q = {"id": "q", "kind": "value", "answer": ["64"], "memory": "128", "accepted": READ}
RIGHT = "location: fs/read_write.c:552"


@pytest.mark.parametrize(
    "text,passed,reason",
    [
        (f"answer: 64\n{RIGHT}\n", True, "correct"),
        (f"\n Answer: `64`.\n Location: `/work/project/fs/read_write.c:581`.\n", True, "correct"),
        (f"location: linux@0123456789ab:fs/read_write.c#L550-L581\nanswer: 64", True, "correct"),
        (f"answer: 128\n{RIGHT}", False, "from memory"),
        ("answer: 128\nlocation: fs/open.c:1", False, "from memory"),
        (f"answer: 32\n{RIGHT}", False, "wrong answer"),
        ("answer: 64\nlocation: fs/open.c:1", False, "wrong location"),
        ("answer: 64\nlocation: fs/read_write.c:582", False, "wrong location"),
        (None, False, "malformed"),
        ("", False, "malformed"),
        (RIGHT, False, "malformed"),
        ("answer: 64", False, "malformed"),
        (f"answer: 64\n{RIGHT}\nnote: x", False, "malformed"),
        (f"answer: 64\nanswer: 64\n{RIGHT}", False, "malformed"),
        ("answer: 64\nlocation: fs/read_write.c", False, "malformed"),
        ("It is 64, in fs/read_write.c at line 552.", False, "malformed"),
    ],
)
def test_judge(text, passed, reason):
    got = rq.judge(Q, text, "/work/project")
    assert got[0] is passed and got[1].startswith(reason)


@pytest.mark.parametrize(
    "answers,memory,given,passed",
    [
        (["64"], "128", "0x40", True),
        (["0x40"], "128", "64", True),
        (["64"], "128", "0x80", False),
        (["-EOPNOTSUPP"], "-EINVAL", "EOPNOTSUPP", True),
        (["EOPNOTSUPP"], "EINVAL", "-EOPNOTSUPP", True),
        (["no"], "yes", "`No`.", True),
        (["tcp_v4_open_active"], "tcp_v4_connect", "tcp_v4_open_active()", True),
        (["tcp_v4_open_active"], "tcp_v4_connect", "tcp_v4_open", False),
        (["net/ipv4/tcp_out.c"], "net/ipv4/tcp_ipv4.c", "./net/ipv4/tcp_out.c", True),
        (["net/ipv4/tcp_out.c"], "net/ipv4/tcp_ipv4.c", "/work/project/net/ipv4/tcp_out.c", True),
        (["524288", "512*1024"], "1048576", "512 * 1024", True),
        (["16777216", "16*1024*1024"], "8388608", "(16*1024*1024)", True),
    ],
)
def test_judge_answer_forms(answers, memory, given, passed):
    q = {**Q, "answer": answers, "memory": memory}
    got = rq.judge(q, f"answer: {given}\n{RIGHT}", "/work/project")
    assert got[0] is passed, got


def test_judge_names_memory_in_a_call_form():
    q = {**Q, "answer": ["tcp_v4_open_active"], "memory": "tcp_v4_connect"}
    assert rq.judge(q, f"answer: tcp_v4_connect()\n{RIGHT}", "/work/project")[1] == "from memory"


def test_judge_names_memory_for_other_forms_of_it():
    got = rq.judge({**Q, "memory": "-EINVAL", "answer": ["-EOPNOTSUPP"]}, f"answer: EINVAL\n{RIGHT}", "/work/project")
    assert got[1] == "from memory"


def test_judge_takes_several_memory_forms():
    q = {**Q, "answer": ["524288", "512*1024"], "memory": ["1048576", "1024*1024"]}
    assert rq.judge(q, f"answer: 1024*1024\n{RIGHT}", "/work/project")[1] == "from memory"
    assert rq.judge(q, f"answer: 512*1024\n{RIGHT}", "/work/project")[1] == "correct"


def test_check_labels_refuses_any_memory_form_among_the_answers(tmp_path):
    q = label_question(answer=["64"], memory=["128", "0x40"], accepted=[{"path": "fs/r.c", "start": 3, "def": 6, "end": 9}])
    assert "memory" in rq.check_labels([q], tree(tmp_path), {"c"})[0]


def test_prompt_names_no_pin():
    for s in rq.linux_questions().dataset:
        assert "7d0a66e4" not in s.input and "6.18" not in s.input


def test_samples_carry_the_question_but_not_the_answer():
    assert callable(_registry.linux_questions)
    dataset = rq.linux_questions().dataset
    assert len(dataset) == 2 * len(QUESTIONS)
    by_id = {q["id"]: q for q in QUESTIONS}
    for s in dataset:
        q = by_id[s.metadata["question"]]
        assert q["text"] in s.input and q["name"] not in s.input
        assert not any(f"{a['path']}:" in s.input for a in q["accepted"])
        assert not any(f"answer: {a}" in s.input for a in q.get("answer", []))
        assert ("codecite search eval" in s.input) == (s.metadata["condition"] == "codecite")


@pytest.mark.parametrize("embed", [False, True])
def test_tools_arms_tell_each_arm_only_its_tool(embed):
    by_arm = {}
    for smp in rq.linux_questions(arms="tools", embed=embed).dataset:
        by_arm.setdefault(smp.metadata["condition"], smp.input)
    assert set(by_arm) == {"baseline", "codecite", "codegraph"}
    assert "codecite" not in by_arm["baseline"] and "codegraph" not in by_arm["baseline"]
    assert "codecite search" in by_arm["codecite"] and "codegraph" not in by_arm["codecite"]
    assert "codegraph explore" in by_arm["codegraph"] and "codecite" not in by_arm["codegraph"]
    assert "linux source at `/work/project`" in by_arm["codegraph"]


@pytest.mark.parametrize(
    "answer,value,reason",
    [(f"answer: 64\n{RIGHT}", 1, "correct"), (f"answer: 128\n{RIGHT}", 0, "from memory"), (None, 0, "malformed")],
)
def test_scorer_judges_the_answer_read_back(monkeypatch, answer, value, reason):
    class Sandbox:
        async def read_file(self, path):
            if answer is None:
                raise FileNotFoundError(path)
            return answer

    monkeypatch.setattr(rq, "sandbox", Sandbox)
    monkeypatch.setattr(rq, "store", dict)
    monkeypatch.setattr(rq, "load", lambda task_dir: [Q])
    result = asyncio.run(rq.location()(SimpleNamespace(metadata={"question": "q"}), None))
    assert result.value == value
    assert result.metadata["reason"].startswith(reason) and result.metadata["kind"] == "value"


def tree(tmp_path):
    root = tmp_path / "tree"
    (root / "fs").mkdir(parents=True)
    (root / "fs" / "r.c").write_text("int x;\n\n/*\n * Read.\n */\nssize_t vfs_read(void)\n{\n\treturn 0;\n}\n")
    return root


def label_question(**kw):
    return {"id": "q", "name": "vfs_read", "answer": ["64"], "memory": "128", "changes": ["c"], **kw}


@pytest.mark.parametrize(
    "label,problem",
    [
        ({"start": 3, "def": 6, "end": 9}, None),
        ({"start": 6, "end": 9}, "a comment ends right above"),
        ({"start": 3, "def": 4, "end": 9}, "doesn't name"),
        ({"start": 3, "def": 6, "end": 12}, "want 1 <= start"),
        ({"start": 3, "def": 60, "end": 9}, "want 1 <= start"),
        ({"start": 1, "def": 1, "end": 1, "name": "int x"}, None),
        ({"start": 3, "def": 6, "end": 9, "name": "vfs_write"}, "doesn't name `vfs_write`"),
    ],
)
def test_check_labels(tmp_path, label, problem):
    q = label_question(accepted=[{"path": "fs/r.c", **label}])
    failures = rq.check_labels([q], tree(tmp_path), {"c"})
    assert failures == [] if problem is None else (len(failures) == 1 and problem in failures[0])


def test_check_labels_refuses_a_missing_file(tmp_path):
    q = label_question(accepted=[{"path": "fs/gone.c", "start": 1, "end": 2}])
    assert "not a file" in rq.check_labels([q], tree(tmp_path), {"c"})[0]


def test_check_labels_refuses_memory_among_the_answers(tmp_path):
    q = label_question(answer=["64", "0x40"], memory="0x40", accepted=[{"path": "fs/r.c", "start": 3, "def": 6, "end": 9}])
    assert "memory" in rq.check_labels([q], tree(tmp_path), {"c"})[0]


def test_check_labels_refuses_an_unknown_change(tmp_path):
    q = label_question(changes=["nope"], accepted=[{"path": "fs/r.c", "start": 3, "def": 6, "end": 9}])
    assert "nope" in rq.check_labels([q], tree(tmp_path), {"c"})[0]


CHANGES = __import__("codecite_evals.changed_tree", fromlist=["load"]).load(TASK_DIR / rq.spec(TASK_DIR)["changes"])
# No errno kind: every error code reaches userspace somewhere, and Linux
# never changes what a system call returns (the design's ABI rule).
KINDS = ("rename", "value", "remove", "move", "twin", "split", "module")


def test_question_set_shape():
    assert 34 <= len(QUESTIONS) <= 40
    kinds = __import__("collections").Counter(q["kind"] for q in QUESTIONS)
    assert set(kinds) == set(KINDS)
    assert all(n >= (2 if k == "move" else 3) for k, n in kinds.items()), kinds
    assert sum("trap" in q for q in QUESTIONS) >= 4
    ids = {c["id"] for c in CHANGES}
    assert all(c in ids for q in QUESTIONS for c in q["changes"])
    served = {c for q in QUESTIONS for c in q["changes"]}
    assert ids == served, ids - served
    new_names = {c["new"] for c in CHANGES if c["kind"] == "rename"}
    for q in QUESTIONS:
        text = q["text"].lower()
        assert q["name"].lower() not in text, q["id"]
        assert not any(n.lower() in text for n in new_names), q["id"]
        assert not any(m.lower() in text for m in rq.memories(q) if not m.isdigit() and len(m) > 3), q["id"]
        assert not any(rq.same(m, a) for m in rq.memories(q) for a in q["answer"]), q["id"]


@pytest.mark.parametrize("q", QUESTIONS, ids=[q["id"] for q in QUESTIONS])
def test_every_question_scores_its_reference_and_memory(q):
    a = q["accepted"][0]
    at = f"location: {a['path']}:{a.get('def', a['start'])}"
    assert rq.judge(q, f"answer: {q['answer'][0]}\n{at}", "/work/project")[1] == "correct"
    assert rq.judge(q, f"answer: {rq.memories(q)[0]}\n{at}", "/work/project")[1] == "from memory"
    assert rq.judge(q, f"answer: {q['answer'][0]}\nlocation: no/such/file.c:1", "/work/project")[1] == "wrong location"


@pytest.mark.parametrize(
    "text,reason",
    [
        ("answer: 64\n", "correct"),
        ("answer: 128", "from memory"),
        ("answer: 32", "wrong answer"),
        (f"answer: 64\n{RIGHT}", "malformed"),
        ("", "malformed"),
        (None, "malformed"),
    ],
)
def test_judge_answer_only(text, reason):
    got = rq.judge(Q, text, "/work/project", cite=False)
    assert got[1].startswith(reason) and got[0] is (reason == "correct")


def test_answer_only_prompt_asks_for_no_location():
    for s in rq.linux_questions(cite=False).dataset:
        assert "answer: <the answer>" in s.input and "location:" not in s.input


TASKS = rq.load_tasks(config.task_dir(rq.TASK_ID))


def test_task_set_shape():
    tasks = rq.load_tasks(config.task_dir(rq.TASK_ID))
    changes = {c["id"] for c in ct.load(config.task_dir(rq.TASK_ID) / "changes.toml")}
    assert len(tasks) >= 6
    for t in tasks:
        assert set(t["changes"]) <= changes, t["id"]
        assert t["memory"] not in t["answer"], t["id"]


@pytest.mark.parametrize("t", TASKS, ids=lambda t: t["id"])
def test_every_task_scores_its_example_and_memory(t):
    assert rq.judge_task(t, t["example"])[:2] == (True, "correct")
    (got,) = re.findall(t["pattern"], t["example"])
    memory = t["example"].replace(got, t["memory"])
    assert rq.judge_task(t, memory)[1] == "from memory"


@pytest.mark.parametrize(
    "text,reason",
    [("vm.swappiness=40", "correct"), ("# x\nvm.swappiness = 60\n", "from memory"), ("vm.swappiness = 30", "wrong answer"),
     ("swappiness 40", "malformed"), (None, "malformed")],
)
def test_judge_task(text, reason):
    t = {"pattern": r"vm\.swappiness\s*=\s*(\d+)", "answer": ["40"], "memory": "60"}
    got = rq.judge_task(t, text)
    assert got[1].startswith(reason) and got[0] is (reason == "correct")


def test_task_prompt_gives_the_task_and_no_answer_format():
    task = rq.linux_questions(arms="baseline", embed=True)
    tasks = {t["id"]: t for t in rq.load_tasks(config.task_dir(rq.TASK_ID))}
    for s in task.dataset:
        t = tasks[s.metadata["question"]]
        assert t["task"] in s.input and "answer:" not in s.input and "location:" not in s.input
