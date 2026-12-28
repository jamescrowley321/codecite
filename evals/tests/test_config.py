"""Every file the eval reads resolves from config, which names a missing task."""

import re

import pytest

from codecite_evals import config


def test_task_dir_is_under_the_evals_dir():
    assert config.task_dir("fastapi-middleware") == config.EVALS_DIR / "tasks" / "fastapi-middleware"
    assert config.COMPOSE.is_file()


def test_a_missing_task_says_where_it_looked():
    with pytest.raises(FileNotFoundError, match="CODECITE_EVALS_DIR"):
        config.task_dir("no-such-task")


def test_the_docs_list_every_arm_set():
    """evals/agent-eval.md's `-T arms=` table names each set the code takes, in its order."""
    text = (config.EVALS_DIR / "agent-eval.md").read_text()
    table = text.split("| `-T arms=` |", 1)[1].split("\n\n", 1)[0]
    assert re.findall(r"^\| `([a-z]+)` \|", table, re.M) == list(config.ARMS)
