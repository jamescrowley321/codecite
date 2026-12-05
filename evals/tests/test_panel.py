"""The panel keeps each arm set's logs and retries apart."""

import os
import re
import shutil
import subprocess

import pytest

from codecite_evals import config


@pytest.mark.parametrize("arms, run_name", [("ab", "quick"), ("aa", "quick-aa"), ("assist", "quick-assist"), ("tools", "quick-tools"), ("baseline", "calibration")])
def test_panel_logs_and_retries_only_its_arm_set(tmp_path, arms, run_name):
    inspect = tmp_path / "inspect"
    inspect.mkdir()
    shutil.copy(config.EVALS_DIR / "inspect/panel.sh", inspect / "panel.sh")
    task = tmp_path / "tasks/fastapi-middleware"
    task.mkdir(parents=True)
    (task / "task.json").write_text('{}')
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    uv = bin_dir / "uv"
    uv.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> "$CALLS"\n')
    uv.chmod(0o755)
    calls = tmp_path / "calls"
    env = {"PATH": f"{bin_dir}:{os.defpath}", "HOME": str(tmp_path), "CLAUDE_CODE_OAUTH_TOKEN": "test-only", "ARMS": arms, "CALLS": str(calls)}
    script = str(inspect / "panel.sh")
    subprocess.run([script, "quick"], env=env, check=True, capture_output=True, text=True)
    directory = f"inspect/logs/{run_name}/fastapi-middleware"
    text = calls.read_text()
    assert f"-T arms={arms}" in text
    assert f"--log-dir {directory}/claude-code" in text
    assert f"codecite-eval-report --tier quick {directory}" in text
    assert (tmp_path / directory / "scorecard.md").exists()
    calls.write_text("")
    subprocess.run([script, "quick"], env=env | {"RETRY": "1"}, check=True, capture_output=True, text=True)
    assert f"--log-dir {directory}/claude-code" in calls.read_text()



@pytest.mark.parametrize("tier", ["quick", "full"])
def test_openrouter_panel_runs_amazon_ergo_on_every_tier(tmp_path, tier):
    inspect = tmp_path / "inspect"
    inspect.mkdir()
    shutil.copy(config.EVALS_DIR / "inspect/panel.sh", inspect / "panel.sh")
    task = tmp_path / "tasks/fastapi-middleware"
    task.mkdir(parents=True)
    (task / "task.json").write_text("{}")
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    uv = bin_dir / "uv"
    uv.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> "$CALLS"\n')
    uv.chmod(0o755)
    calls = tmp_path / "calls"
    env = {"PATH": f"{bin_dir}:{os.defpath}", "HOME": str(tmp_path), "CLAUDE_CODE_OAUTH_TOKEN": "test-only",
           "OPENROUTER": "1", "OPENROUTER_API_KEY": "test-only", "CALLS": str(calls)}
    subprocess.run([str(inspect / "panel.sh"), tier], env=env, check=True, capture_output=True, text=True)
    (line,) = [line for line in calls.read_text().splitlines() if "/openrouter --display" in line]
    models = line.split("--model ", 1)[1].split(" ", 1)[0].split(",")
    assert "openrouter/amazon/ergo-1.0" in models

def test_dispatch_tools_choice_uses_panel_log_and_artifact_name():
    workflow = (config.ROOT / ".github/workflows/evals.yml").read_text()
    assert "options: [ab, aa, baseline, assist, plugin, tools]" in workflow
    assert "inputs.arms == 'tools' && '-tools'" in workflow
    assert "eval-logs-${{ env.RUN_NAME }}-${{ env.LOG_TASK }}" in workflow


def test_evals_run_only_on_dispatch_while_paused():
    # #388: the agent evals are paused; a PR's label starts nothing.
    workflow = (config.ROOT / ".github/workflows/evals.yml").read_text()
    # The `on:` block runs to the next top-level key (a column-0 comment
    # doesn't end it); its triggers are the keys indented two spaces.
    block = re.split(r"\n(?=[^\s#])", workflow.split("\non:\n", 1)[1], maxsplit=1)[0]
    triggers = {m.group(1) for m in re.finditer(r"^  ([A-Za-z_]+):", block, re.M)}
    assert triggers == {"workflow_dispatch"}
