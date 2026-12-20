"""The panel keeps each arm set's logs and retries apart."""

import os
import re
import shutil
import subprocess

import pytest

from codecite_evals import config


@pytest.mark.parametrize("arms, run_name", [("ab", "quick"), ("aa", "quick-aa"), ("assist", "quick-assist"), ("tools", "quick-tools"), ("adoption", "quick-adoption"), ("baseline", "calibration")])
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
    assert f"codecite-eval-report --tier quick {directory} --expect claude-code/claude-haiku-5-5 --expect claude-code/claude-sonnet-5-5 --expect claude-code/claude-opus-5-5" in text
    assert (tmp_path / directory / "scorecard.md").exists()
    calls.write_text("")
    subprocess.run([script, "quick"], env=env | {"RETRY": "1"}, check=True, capture_output=True, text=True)
    assert f"--log-dir {directory}/claude-code" in calls.read_text()



def stub_panel(tmp_path):
    inspect = tmp_path / "inspect"
    inspect.mkdir()
    shutil.copy(config.EVALS_DIR / "inspect/panel.sh", inspect / "panel.sh")
    (tmp_path / "tasks/fastapi-middleware").mkdir(parents=True)
    (tmp_path / "tasks/fastapi-middleware/task.json").write_text("{}")
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    uv = bin_dir / "uv"
    uv.write_text('#!/bin/sh\nprintf "%s token=%s\\n" "$*" "$CLAUDE_CODE_OAUTH_TOKEN" >> "$CALLS"\n')
    uv.chmod(0o755)
    env = {"PATH": f"{bin_dir}:{os.defpath}", "HOME": str(tmp_path), "CALLS": str(tmp_path / "calls")}
    return inspect / "panel.sh", env


TOKEN = "sk-ant-oat01-test_only-Token"


def store_token(tmp_path, text, *args):
    return subprocess.run([str(config.EVALS_DIR / "inspect/claude-token.sh"), *args], input=text,
                          env={"PATH": os.defpath, "HOME": str(tmp_path)}, capture_output=True, text=True)


def test_claude_token_is_stored_for_its_owner_alone(tmp_path):
    result = store_token(tmp_path, TOKEN + "\n")
    assert result.returncode == 0, result.stderr
    file = tmp_path / ".config/codecite/claude.env"
    assert file.read_text() == f"CLAUDE_CODE_OAUTH_TOKEN={TOKEN}\n"
    assert file.stat().st_mode & 0o777 == 0o600
    assert TOKEN not in result.stdout + result.stderr
    # A stored token stays unless --renew is given.
    store_token(tmp_path, "sk-ant-oat01-other\n")
    assert TOKEN in file.read_text()
    assert store_token(tmp_path, "sk-ant-oat01-other\n", "--renew").returncode == 0
    assert "sk-ant-oat01-other" in file.read_text()


@pytest.mark.parametrize("text", ["", "not-a-token\n", "sk-ant-oat01-a;rm -rf /\n", "ANTHROPIC_API_KEY=sk-ant-api03-x\n"])
def test_claude_token_refuses_what_isnt_one(tmp_path, text):
    result = store_token(tmp_path, text)
    assert result.returncode != 0
    assert not (tmp_path / ".config/codecite/claude.env").exists()


def test_panel_reads_the_stored_token_when_the_environment_has_none(tmp_path):
    script, env = stub_panel(tmp_path)
    assert store_token(tmp_path, TOKEN + "\n").returncode == 0
    subprocess.run([str(script), "quick"], env=env, check=True, capture_output=True, text=True)
    assert f"token={TOKEN}" in (tmp_path / "calls").read_text()


def test_panel_prefers_the_environment_and_refuses_without_any_token(tmp_path):
    script, env = stub_panel(tmp_path)
    assert store_token(tmp_path, TOKEN + "\n").returncode == 0
    subprocess.run([str(script), "quick"], env=env | {"CLAUDE_CODE_OAUTH_TOKEN": "from-env"}, check=True, capture_output=True, text=True)
    assert "token=from-env" in (tmp_path / "calls").read_text()
    (tmp_path / ".config/codecite/claude.env").unlink()
    result = subprocess.run([str(script), "quick"], env=env, capture_output=True, text=True)
    assert result.returncode == 2
    assert "claude-token.sh" in result.stderr


def openrouter_panel(tmp_path, tier, task_json="{}", **extra):
    """Run panel.sh with OpenRouter on and a stub uv; return the result and the OpenRouter models it ran."""
    inspect = tmp_path / "inspect"
    inspect.mkdir()
    shutil.copy(config.EVALS_DIR / "inspect/panel.sh", inspect / "panel.sh")
    task = tmp_path / "tasks/fastapi-middleware"
    task.mkdir(parents=True)
    (task / "task.json").write_text(task_json)
    bin_dir = tmp_path / "bin"
    bin_dir.mkdir()
    uv = bin_dir / "uv"
    uv.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> "$CALLS"\n')
    uv.chmod(0o755)
    calls = tmp_path / "calls"
    env = {"PATH": f"{bin_dir}:{os.defpath}", "HOME": str(tmp_path), "CLAUDE_CODE_OAUTH_TOKEN": "test-only",
           "OPENROUTER": "1", "OPENROUTER_API_KEY": "test-only", "CALLS": str(calls)} | extra
    result = subprocess.run([str(inspect / "panel.sh"), tier], env=env, capture_output=True, text=True)
    lines = calls.read_text().splitlines() if calls.exists() else []
    models = [m for line in lines if "/openrouter --display" in line
              for m in line.split("--model ", 1)[1].split(" ", 1)[0].split(",")]
    return result, models


TIERS = [("quick", {}), ("full", {"OPENROUTER_FULL": "1"})]


@pytest.mark.parametrize("tier, extra", TIERS)
def test_openrouter_panel_runs_amazon_ergo_on_every_tier(tmp_path, tier, extra):
    result, models = openrouter_panel(tmp_path, tier, **extra)
    assert result.returncode == 0, result.stderr
    assert "openrouter/amazon/ergo-1.0" in models


@pytest.mark.parametrize("tier, extra", TIERS)
def test_openrouter_panel_never_pays_per_token_for_claude(tmp_path, tier, extra):
    # Claude Code's panel already runs the Claude models on the subscription.
    _, models = openrouter_panel(tmp_path, tier, **extra)
    assert models
    assert not [m for m in models if m.startswith("openrouter/anthropic/")]


def test_full_openrouter_panel_drops_models_that_cannot_run_or_cost_most(tmp_path):
    # glm-5.2 has no host the account's allowed providers permit; gemini-3.8-flash
    # spent 2.6M tokens a run and timed out with codecite.
    _, models = openrouter_panel(tmp_path, "full", OPENROUTER_FULL="1")
    assert "openrouter/z-ai/glm-5.2" not in models
    assert "openrouter/google/gemini-3.8-flash" not in models


def test_full_tier_refuses_openrouter_without_opting_in(tmp_path):
    result, models = openrouter_panel(tmp_path, "full")
    assert result.returncode == 2
    assert "OPENROUTER_FULL=1" in result.stderr
    assert models == []


def test_dispatch_opts_into_the_full_openrouter_panel_by_its_own_input():
    workflow = (config.ROOT / ".github/workflows/evals.yml").read_text()
    assert "      openrouter_full_tier:\n" in workflow
    assert "OPENROUTER_FULL: ${{ inputs.openrouter_full_tier && '1' || '0' }}" in workflow


def test_dispatch_tools_choice_uses_panel_log_and_artifact_name():
    workflow = (config.ROOT / ".github/workflows/evals.yml").read_text()
    assert "options: [ab, aa, baseline, assist, plugin, tools]" in workflow
    assert "inputs.arms == 'tools' && '-tools'" in workflow
    assert "eval-logs-${{ env.RUN_NAME }}-${{ env.LOG_TASK }}" in workflow


def test_quick_tier_at_full_epochs_also_needs_the_opt_in(tmp_path):
    result, models = openrouter_panel(tmp_path, "quick", EPOCHS="10")
    assert result.returncode == 2
    assert "OPENROUTER_FULL=1" in result.stderr
    assert "10 epochs" in result.stderr
    assert models == []


def test_replay_task_on_the_full_tier_needs_no_opt_in(tmp_path):
    # A replay task never runs OpenRouter, so there is nothing to opt into.
    task = tmp_path / "tasks/replay-x"
    task.mkdir(parents=True)
    (task / "task.json").write_text('{"kind": "replay"}')
    result, models = openrouter_panel(tmp_path, "full", TASK_ID="replay-x")
    assert result.returncode == 0, result.stderr
    assert models == []


def test_dispatches_differing_only_in_the_opt_in_never_share_a_concurrency_group():
    workflow = (config.ROOT / ".github/workflows/evals.yml").read_text()
    assert "inputs.openrouter_full_tier && 'orfull'" in workflow


def test_quick_tier_epochs_are_defined_once():
    # The opt-in guard's fallback and the quick tier's own epochs must not
    # drift apart, or a quick OpenRouter run past them would skip the opt-in.
    script = (config.EVALS_DIR / "inspect/panel.sh").read_text()
    assert len(re.findall(r"^QUICK_TIER_EPOCHS=[1-9][0-9]*$", script, re.M)) == 1
    assert 'TIER_EPOCHS="$QUICK_TIER_EPOCHS"' in script
    assert '"$QUICK_TIER_EPOCHS"' in script.split("QUICK_EPOCHS=", 1)[1].split("\n", 1)[0]


def test_quick_tier_runs_openrouter_at_its_own_epochs(tmp_path):
    result, models = openrouter_panel(tmp_path, "quick")
    assert result.returncode == 0, result.stderr
    assert models


def test_quick_epochs_from_task_json_must_be_a_whole_number(tmp_path):
    # A non-numeric value would reach bash arithmetic, which expands $(...)
    # inside an array subscript.
    marker = tmp_path / "pwned"
    task_json = '{"epochs": {"quick": "a[$(touch %s)]"}}' % marker
    # EPOCHS set by hand skips the task's quick epochs as EPOCHS, so only the
    # opt-in guard reads them.
    result, models = openrouter_panel(tmp_path, "quick", task_json=task_json, EPOCHS="5")
    assert result.returncode == 2
    assert "epochs.quick" in result.stderr
    assert not marker.exists()
    assert models == []


def test_dispatch_refuses_quick_openrouter_past_the_quick_epochs_before_building():
    workflow = (config.ROOT / ".github/workflows/evals.yml").read_text()
    assert ".epochs.quick //" in workflow
    assert "OpenRouter past the quick tier's epochs" in workflow
