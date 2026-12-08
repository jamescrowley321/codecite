"""Claude Code as the agent, without a token, a sandbox or a model call."""

import asyncio
import json

import pytest
from inspect_ai.agent import AgentState
from inspect_ai.model import ChatMessageAssistant, ChatMessageUser
from inspect_ai.util import ExecResult

from codecite_evals import assist, claude_code, task


def assistant(id, usage, *blocks):
    return {"type": "assistant", "message": {"id": id, "usage": usage, "content": list(blocks)}}


def tool(name, **args):
    return {"type": "tool_use", "name": name, "input": args}


def stream(*events):
    return "\n".join(json.dumps(e) for e in events) + "\n"


USAGE = {"input_tokens": 10, "output_tokens": 5, "cache_creation_input_tokens": 100, "cache_read_input_tokens": 1000}
DONE = {"type": "result", "subtype": "success", "is_error": False, "duration_api_ms": 4500, "result": "Fixed it."}


def test_only_the_codecite_arm_gets_an_mcp_config():
    code = claude_code.command("codecite", "do it", "claude-sonnet-5-5", 600)
    base = claude_code.command("baseline", "do it", "claude-sonnet-5-5", 600)
    assert code[code.index("--mcp-config") + 1] == claude_code.MCP
    assert "--mcp-config" not in base
    assert "--strict-mcp-config" in code and "--strict-mcp-config" in base
    assert [a for a in code if a not in ("--mcp-config", claude_code.MCP)] == base


def test_both_arms_get_pis_tools_and_no_web():
    cmd = claude_code.command("baseline", "do it", "claude-sonnet-5-5", 600)
    tools = cmd[cmd.index("--tools") + 1].split(",")
    assert tools == claude_code.TOOLS
    assert not {"WebFetch", "WebSearch", "Task", "Agent"} & set(tools)


def test_the_prompt_comes_last_and_timeout_stops_it_first():
    cmd = claude_code.command("baseline", "--not-a-flag", "claude-haiku-5-5", 600)
    assert cmd[-2:] == ["--", "--not-a-flag"]
    assert cmd[:4] == ["sh", "-c", f'"$@" >{claude_code.OUTPUT}', "sh"]
    assert cmd[4:8] == ["timeout", "--kill-after=10", "600", "claude"]
    assert cmd[cmd.index("--model") + 1] == "claude-haiku-5-5"


def test_measures_count_each_message_once():
    out = stream(
        assistant("m1", USAGE, tool("mcp__codecite__search", query="client auth")),
        # The same message again, streaming its next block.
        assistant("m1", USAGE, tool("Bash", command="codecite read eval 'rfc6749#section-2.3'")),
        assistant("m2", USAGE, tool("Bash", command="grep -r codecite ."), tool("Read", file_path="/x")),
        {**DONE, "usage": {**USAGE, "output_tokens": 600}},
    )
    assert claude_code.measures(out) == {
        "agent_turns": 2,
        # The result's totals, not the messages' partial counts.
        "agent_tokens": 1710,
        "agent_output_tokens": 600,
        "agent_model_seconds": 4.5,
        "codecite_calls": 2,
    }


def test_measures_count_the_selected_tool_in_mixed_native_and_shell_calls():
    out = stream(assistant(
        "m1", USAGE,
        tool("mcp__codecite__search"), tool("mcp__codegraph__codegraph_explore"),
        tool("Bash", command="codecite search eval x"),
        tool("Bash", command="cd /work && /opt/codegraph/bin/codegraph explore token"),
        tool("Bash", command="grep codegraph ."),
    ))
    assert claude_code.measures(out, "codegraph")["codegraph_calls"] == 2
    assert claude_code.measures(out, "codecite")["codecite_calls"] == 2
    assert "codecite_calls" not in claude_code.measures(out, "codegraph")


def test_a_cut_off_stream_still_has_measures_but_no_model_time():
    out = stream(assistant("m1", USAGE)) + '{"type": "assist'
    m = claude_code.measures(out)
    assert (m["agent_turns"], m["agent_tokens"], m["agent_model_seconds"]) == (1, 1115, None)
    assert claude_code.failure(out) is None


@pytest.mark.parametrize(
    "result, expected",
    [
        (DONE, None),
        ({**DONE, "is_error": True, "result": "Claude AI usage limit reached"}, "Claude AI usage limit reached"),
        ({"type": "result", "subtype": "error_during_execution", "is_error": True}, "error_during_execution"),
    ],
)
def test_failure(result, expected):
    assert claude_code.failure(stream(result)) == expected


def test_the_provider_needs_the_token(monkeypatch):
    monkeypatch.delenv(claude_code.TOKEN, raising=False)
    with pytest.raises(RuntimeError, match=claude_code.TOKEN):
        claude_code.ClaudeCode("claude-sonnet-5-5")
    monkeypatch.setenv(claude_code.TOKEN, "t")
    assert claude_code.ClaudeCode("claude-sonnet-5-5", strict_tools=False).model_name == "claude-sonnet-5-5"


class Store(dict):
    def set(self, key, value):
        self[key] = value


class Sandbox:
    """Claude Code's exec returns `result` (or raises it) after writing
    `output` to its output file; None leaves no file."""

    def __init__(self, result, output=None):
        self.result, self.output = result, output
        self.files, self.commands, self.envs = {}, [], []

    async def write_file(self, path, contents):
        self.files[path] = contents

    async def read_file(self, path, text=True):
        if path not in self.files:
            raise FileNotFoundError(path)
        return self.files[path]

    async def exec(self, cmd, **kwargs):
        self.commands.append(cmd)
        if cmd[0] == "sh" and "env" in kwargs:
            self.envs.append(kwargs["env"])
            if self.output is not None:
                self.files[claude_code.OUTPUT] = self.output
            if isinstance(self.result, Exception):
                raise self.result
            return self.result
        return ExecResult(success=True, returncode=0, stdout="", stderr="")


def run_claude(monkeypatch, result, arm="codecite", output=None):
    if isinstance(result, tuple):
        result, output = result
    state = AgentState(messages=[ChatMessageUser(content="do the task")])
    store, sb = Store(condition=arm), Sandbox(result, output)
    monkeypatch.setattr(task, "sandbox", lambda: sb)
    monkeypatch.setattr(task, "store", lambda: store)
    return asyncio.run(task.claude("claude-sonnet-5-5")(state)), store, sb


def finished(output, returncode=0):
    """Claude Code's exec, its output in the file and none on stdout."""
    return ExecResult(success=returncode == 0, returncode=returncode, stdout="", stderr=""), output


def test_a_finished_run_keeps_its_answer_and_measures(monkeypatch):
    state, store, sb = run_claude(monkeypatch, finished(stream(assistant("m1", USAGE), DONE)))
    assert isinstance(state.messages[-1], ChatMessageAssistant) and state.messages[-1].text == "Fixed it."
    assert store["agent_turns"] == 1 and "stopped" not in store
    assert json.loads(sb.files[claude_code.MCP]) == claude_code.MCP_CONFIG


@pytest.mark.parametrize("interrupted", [False, True])
def test_codegraph_measures_are_persisted_by_the_agent(monkeypatch, interrupted):
    out = stream(assistant(
        "m1", USAGE, tool("mcp__codecite__search"),
        tool("mcp__codegraph__codegraph_explore"), tool("Bash", command="codegraph explore token"),
    ))
    result = TimeoutError() if interrupted else finished(out + stream(DONE))
    _, store, _ = run_claude(monkeypatch, result, arm="codegraph", output=out if interrupted else None)
    assert store["codegraph_calls"] == 2
    assert "codecite_calls" not in store


def test_the_token_never_goes_in_an_execs_env(monkeypatch):
    # Inspect logs an exec's env; the token reaches the sandbox through compose.
    monkeypatch.setenv(claude_code.TOKEN, "secret")
    _, _, sb = run_claude(monkeypatch, finished(stream(DONE)))
    assert all(claude_code.TOKEN not in env and "secret" not in env.values() for env in sb.envs)


def test_the_baseline_arm_loses_codecite(monkeypatch):
    _, _, sb = run_claude(monkeypatch, finished(stream(DONE)), arm="baseline")
    assert task.STRIP_CODECITE in sb.commands and claude_code.MCP not in sb.files
    assert not sb.envs[0]["PATH"].startswith("/opt/codecite")


@pytest.mark.parametrize("returncode, ran, stopped", [(124, 600, "agent_timeout"), (137, 610, "agent_timeout"), (137, 30, "sandbox_error")])
def test_timeout_stopping_it_is_an_agent_timeout_and_an_early_kill_is_not(monkeypatch, returncode, ran, stopped):
    clock = iter([0, ran])
    monkeypatch.setattr(task, "monotonic", lambda: next(clock))
    _, store, _ = run_claude(monkeypatch, finished(stream(assistant("m1", USAGE)), returncode))
    assert store["stopped"] == stopped and store["agent_turns"] == 1


def test_an_inspect_timeout_is_an_agent_timeout(monkeypatch):
    _, store, _ = run_claude(monkeypatch, TimeoutError())
    assert store["stopped"] == "agent_timeout"


@pytest.mark.parametrize("error", [TimeoutError(), ConnectionResetError("lost")])
def test_a_run_that_lost_its_exec_keeps_the_measures_in_its_file(monkeypatch, error):
    _, store, _ = run_claude(monkeypatch, error, output=stream(assistant("m1", USAGE, tool("mcp__codecite__search"))))
    assert (store["agent_turns"], store["codecite_calls"]) == (1, 1)


def test_an_api_error_errors_the_sample(monkeypatch):
    out = stream({**DONE, "is_error": True, "result": "API Error: 429"})
    with pytest.raises(RuntimeError, match="API Error: 429"):
        run_claude(monkeypatch, finished(out, 1))


def test_an_error_holding_the_token_is_withheld(monkeypatch):
    token = "sk-ant-oat01-" + "Zq8_Lm3-Xv7Np2Rt5Ws9Yb4Kd6Hf1Gj0" * 2
    monkeypatch.setenv(claude_code.TOKEN, token)
    out = stream({**DONE, "is_error": True, "result": f"bad header {token[20:60]}"})
    with pytest.raises(RuntimeError) as e:
        run_claude(monkeypatch, finished(out, 1))
    assert "withheld" in str(e.value) and token[20:60] not in str(e.value)


def test_a_sandbox_error_holding_the_token_is_withheld(monkeypatch):
    token = "sk-ant-oat01-" + "Zq8_Lm3-Xv7Np2Rt5Ws9Yb4Kd6Hf1Gj0" * 2
    monkeypatch.setenv(claude_code.TOKEN, token)
    _, store, _ = run_claude(monkeypatch, ConnectionResetError(f"lost {token[20:60]}"))
    assert store["stopped"] == "sandbox_error" and token[20:60] not in store["sandbox_error"]


def test_the_agent_picks_claude_code_for_a_claude_code_model(monkeypatch):
    monkeypatch.setenv(claude_code.TOKEN, "t")
    seen = []
    model = type("Model", (), {"api": claude_code.ClaudeCode(model_name="claude-haiku-5-5"), "name": "claude-haiku-5-5"})()
    monkeypatch.setattr(task, "get_model", lambda: model)
    monkeypatch.setattr(task, "claude", lambda m: lambda s: seen.append(("claude", m)) or asyncio.sleep(0, s))
    monkeypatch.setattr(task, "pi", lambda: lambda s: seen.append(("pi",)) or asyncio.sleep(0, s))
    state = AgentState(messages=[])
    asyncio.run(task.coding_agent()(state))
    model.api = object()
    asyncio.run(task.coding_agent()(state))
    assert seen == [("claude", "claude-haiku-5-5"), ("pi",)]


def test_the_assist_arm_keeps_its_hooks_measures(monkeypatch):
    log = '{"tool": "grep", "bytes": 300}\n{"tool": "glob", "bytes": 0}\n'

    class Hooked(Sandbox):
        async def exec(self, cmd, **kwargs):
            self.files[assist.LOG] = log
            return await super().exec(cmd, **kwargs)

    sb = Hooked(*finished(stream(DONE)))
    store = Store(condition="assist")
    monkeypatch.setattr(task, "sandbox", lambda: sb)
    monkeypatch.setattr(task, "store", lambda: store)
    asyncio.run(task.claude("claude-sonnet-5-5")(AgentState(messages=[ChatMessageUser(content="do the task")])))
    assert (store["assist_calls"], store["assist_blocks"], store["assist_bytes"]) == (2, 1, 300)
    assert not any(c == task.STRIP_CODECITE for c in sb.commands) and claude_code.MCP not in sb.files


def test_other_arms_keep_no_assist_measures(monkeypatch):
    _, store, _ = run_claude(monkeypatch, finished(stream(DONE)))
    assert "assist_calls" not in store


def test_tool_calls_lists_every_call_in_order_with_its_input_cut():
    long = "x" * 1000
    stdout = "\n".join(
        json.dumps(e)
        for e in [
            {"type": "system", "subtype": "init"},
            {"type": "assistant", "message": {"id": "m1", "content": [{"type": "text", "text": "hi"}, {"type": "tool_use", "name": "Bash", "input": {"command": "grep -rn sid app"}}]}},
            {"type": "user", "message": {"content": [{"type": "tool_result", "content": "app/a.py:1:sid"}]}},
            {"type": "assistant", "message": {"id": "m2", "content": [{"type": "tool_use", "name": "Read", "input": {"file_path": long}}]}},
        ]
    ) + "\nnot json"
    calls = claude_code.tool_calls(stdout)
    assert [c["name"] for c in calls] == ["Bash", "Read"]
    assert json.loads(calls[0]["input"]) == {"command": "grep -rn sid app"}
    assert len(calls[1]["input"]) == claude_code.MAX_CALL_CHARS
    assert claude_code.tool_calls("") == []


def test_the_codegraph_arm_gets_its_own_mcp_config():
    cmd = claude_code.command("codegraph", "do the task", "claude-sonnet-5-5", 600)
    assert cmd[cmd.index("--mcp-config") + 1] == claude_code.GRAPH_MCP


def test_only_one_mcp_config_per_arm():
    for condition in ("baseline", "codecite", "codegraph"):
        assert claude_code.command(condition, "p", "m", 600).count("--mcp-config") == (0 if condition == "baseline" else 1)


def test_the_codegraph_arm_writes_claude_graph_mcp_and_strips_codecite(monkeypatch):
    _, _, sb = run_claude(monkeypatch, finished(stream(DONE)), arm="codegraph")
    assert json.loads(sb.files[claude_code.GRAPH_MCP]) == claude_code.GRAPH_MCP_CONFIG
    assert task.STRIP_CODECITE in sb.commands
    assert sb.envs[0]["PATH"].startswith("/opt/codegraph/bin:")


def test_init_keeps_the_tool_and_server_lists():
    out = stream(
        {"type": "system", "subtype": "hook_started"},
        {"type": "system", "subtype": "init", "tools": ["Read", "mcp__codegraph__codegraph_explore"], "mcp_servers": [{"name": "codegraph", "status": "connected"}]},
        {"type": "system", "subtype": "init", "tools": ["Later"], "mcp_servers": []},
    )
    assert claude_code.init(out) == {
        "init_tools": ["Read", "mcp__codegraph__codegraph_explore"],
        "init_mcp_servers": [{"name": "codegraph", "status": "connected"}],
    }


def test_a_run_with_no_init_event_records_none():
    assert claude_code.init(stream({"type": "result"})) == {"init_tools": None, "init_mcp_servers": None}
    assert claude_code.init("") == {"init_tools": None, "init_mcp_servers": None}
