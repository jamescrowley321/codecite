"""The scorecard, on logs built here: timeouts and sandbox errors counted
apart, codecite's use, A/A rounds, calibrations, and the measures read from
each sample's transcript."""

import json
from datetime import datetime, timezone

import pytest
from inspect_ai.event import ModelEvent
from inspect_ai.log import EvalConfig, EvalDataset, EvalError, EvalLog, EvalSample, EvalSpec, write_eval_log
from inspect_ai.model import ChatMessageAssistant, ChatMessageUser, GenerateConfig, ModelCall, ModelOutput, ModelUsage
from inspect_ai.scorer import Score
from inspect_ai.tool import ToolCall

from codecite_evals import config, report
from codecite_evals.report import codecite_calls, logs, scorecard

EPOCHS = 4
NATIVE = ToolCall(id="n", function="mcp__codecite__search", arguments={"query": "TokenValidationMiddleware"})


def bash(command):
    return ToolCall(id="b", function="bash", arguments={"command": command})


def model_call(tool_calls=None, text=""):
    """One model call as the agent bridge logs it: its output's tool calls."""
    message = ChatMessageAssistant(content=text, tool_calls=tool_calls or None)
    return ModelEvent(model="m", input=[], tools=[], tool_choice="auto", config=GenerateConfig(), output=ModelOutput.from_message(message))


def sample(arm, epoch, passed=False, stopped=None, error=None, calls=None, question=None, turns=0):
    """A scored sample. Its codecite arm calls codecite natively unless calls
    (the tool calls of its one model call) says otherwise."""
    if calls is None:
        calls = [NATIVE] if arm == "codecite" else []
    metadata = {"stopped": stopped} if stopped else {}
    if error:
        metadata["sandbox_error"] = error
    return EvalSample(
        id=f"{arm}:{question}" if question else arm,
        epoch=epoch,
        input="",
        target="",
        messages=[ChatMessageUser(content="do the task")] + [ChatMessageAssistant(content="ok") for _ in range(turns)],
        metadata={"arm": arm, "question": question} if question else {"arm": arm},
        scores={"hidden_tests_and_checks": Score(value=1 if passed else 0, metadata=metadata)},
        model_usage={"m": ModelUsage(total_tokens=1000)},
        total_time=60.0,
        # A sample with no tool calls logs no model events, as an old log does.
        events=[model_call(calls)] if calls else [],
    )


def log(model, samples, status="success", created=None, task="fastapi_middleware", sample_ids=None, epochs=EPOCHS, arms=None):
    return EvalLog(
        status=status,
        eval=EvalSpec(
            created=created or datetime.now(timezone.utc).isoformat(),
            task=task,
            dataset=EvalDataset(samples=len(sample_ids) if sample_ids else None, sample_ids=sample_ids),
            model=model,
            task_args={"arms": arms} if arms else {},
            config=EvalConfig(epochs=epochs),
        ),
        samples=samples,
    )


# m1 is clean. m2's codecite arm loses two runs to sandbox errors.
PANEL = [
    log("openrouter/m1", [
        sample("baseline", 1, passed=True),
        sample("baseline", 2, passed=True),
        sample("baseline", 3, stopped="agent_timeout"),
        sample("baseline", 4),
        sample("codecite", 1, passed=True),
        sample("codecite", 2, passed=True),
        sample("codecite", 3, passed=True),
        sample("codecite", 4, stopped="agent_timeout"),
    ]),
    log("openrouter/m2", [sample("baseline", e, passed=True) for e in range(1, EPOCHS + 1)] + [
        sample("codecite", 1, passed=True),
        sample("codecite", 2, stopped="agent_timeout"),
        sample("codecite", 3, stopped="sandbox_error", error="ConnectionResetError: connection lost"),
        sample("codecite", 4, stopped="sandbox_error", error="RuntimeError: container killed"),
    ]),
]


def tables(out):
    """Each markdown table in the scorecard, as (header, rows)."""
    found, lines = [], []
    for line in out.splitlines() + [""]:
        if line.startswith("|"):
            lines.append(line)
        elif lines:
            header = [c.strip() for c in lines[0].strip("|").split("|")]
            found.append((header, [dict(zip(header, (c.strip() for c in row.strip("|").split("|")))) for row in lines[2:]]))
            lines = []
    return found


def table(out, n=0, key=("model", "arm")):
    """The scorecard's nth table, its rows keyed by model and arm."""
    header, rows = tables(out)[n]
    return header, {tuple(r[k] for k in key): r for r in rows}


def test_separate_columns():
    header, rows = table(scorecard(PANEL))
    assert {"fails", "timeouts", "sandbox errors"} <= set(header)
    assert (rows[("m1", "baseline")]["timeouts"], rows[("m1", "baseline")]["sandbox errors"]) == ("1", "0")
    assert (rows[("m2", "codecite")]["timeouts"], rows[("m2", "codecite")]["sandbox errors"]) == ("1", "2")


def test_sandbox_errors_are_listed():
    out = scorecard(PANEL)
    assert "- m2, codecite, epoch 3: `ConnectionResetError: connection lost`" in out
    assert "- m2, codecite, epoch 4: `RuntimeError: container killed`" in out


def test_listed_errors_are_short_and_fenced():
    long = "RuntimeError: `docker` said\n" + "x" * 1000
    out = scorecard([log("openrouter/m", [sample("baseline", 1, stopped="sandbox_error", error=long)])])
    (line,) = [line for line in out.splitlines() if line.startswith("- m, ")]
    assert line.startswith("- m, baseline, epoch 1: `RuntimeError: 'docker' said xxx")
    assert line.endswith("…`") and len(line) < 300


def test_columns_and_list_add_up_to_the_failures():
    out = scorecard(PANEL)
    _, rows = table(out)
    listed = [line for line in out.splitlines() if line.startswith("- m")]
    assert len(listed) == sum(int(r["sandbox errors"]) for r in rows.values())
    for (model, arm), r in rows.items():
        passes = round(float(r["pass"].rstrip("%")) / 100 * int(r["runs"]))
        assert int(r["fails"]) == int(r["runs"]) - passes
        assert int(r["timeouts"]) + int(r["sandbox errors"]) <= int(r["fails"])
        assert len([line for line in listed if line.startswith(f"- {model}, {arm},")]) == int(r["sandbox errors"])


def test_verdict_flags_sandbox_errors():
    _, rows = table(scorecard(PANEL))
    assert "sandbox errors" not in rows[("m1", "codecite")]["verdict"]
    assert "sandbox errors (baseline 0, codecite 2)" in rows[("m2", "codecite")]["verdict"]


def test_old_logs_read_timed_out_as_timeouts():
    old = sample("baseline", 1)
    old.scores["hidden_tests_and_checks"].metadata = {"timed_out": True}
    _, rows = table(scorecard([log("openrouter/old", [old])]))
    assert (rows[("old", "baseline")]["timeouts"], rows[("old", "baseline")]["sandbox errors"]) == ("1", "0")


def test_the_verdict_then_the_tier_head_the_scorecard():
    out = scorecard(PANEL, "quick")
    assert out.startswith("**Verdict on `fastapi_middleware`**, per gating model:\n\n")
    assert "\n\n**Quick tier** (the gate run)" in out
    assert out.index("**Verdict on") < out.index("**Quick tier**") < out.index("**Task: ")
    assert "\n\n**Task: `fastapi_middleware`**\n\nGate: " in scorecard(PANEL)


def test_openrouter_model_with_a_vendor_is_labelled_by_its_openrouter_id():
    runs = [sample(arm, e, passed=True) for arm in ("baseline", "codecite") for e in range(1, EPOCHS + 1)]
    _, rows = table(scorecard([log("openrouter/amazon/ergo-1.0", runs)]))
    assert set(rows) == {("amazon/ergo-1.0", "baseline"), ("amazon/ergo-1.0", "codecite")}
    assert rows[("amazon/ergo-1.0", "codecite")]["verdict"].endswith("reported, not gated")


def test_a_directory_gives_each_model_its_newest_finished_log(tmp_path):
    for name, status, created in (("old", "success", "2026-10-01T00:00:00+00:00"),
                                  ("new", "success", "2026-10-02T00:00:00+00:00"),
                                  ("newer-unfinished", "started", "2026-10-03T00:00:00+00:00")):
        write_eval_log(log("openrouter/m", [sample("baseline", 1)], status, created), str(tmp_path / f"{name}.eval"))
    (found,) = logs([tmp_path])
    assert found.eval.created == "2026-10-02T00:00:00+00:00"


@pytest.mark.parametrize(
    "calls, text, expected",
    [
        ([NATIVE], "", 1),
        ([ToolCall(id="r", function="mcp__codecite__read", arguments={"citation": "c"})], "", 1),
        ([bash('codecite search eval "token validation"')], "", 1),
        ([bash("cd /work/project && /opt/codecite/bin/codecite read eval 'a.py:1-2'")], "", 1),
        ([bash("RUST_LOG=warn codecite search eval x | head -40")], "", 1),
        ([bash("echo $(codecite search eval x)")], "", 1),
        # Naming codecite without running it is not a call.
        ([], "I could run `codecite search eval middleware` here.", 0),
        ([bash("grep -rn codecite /work/project"), bash("ls /opt/codecite/bin"), bash("echo codecite")], "", 0),
        ([ToolCall(id="g", function="grep", arguments={"pattern": "codecite"})], "", 0),
        ([NATIVE, bash("codecite search eval x")], "", 2),
    ],
)
def test_codecite_calls(calls, text, expected):
    s = sample("codecite", 1, calls=[])
    s.events = [model_call(calls, text)]
    assert codecite_calls(s) == expected


def test_tool_calls_count_only_the_selected_tool_in_mixed_transcripts():
    graph = ToolCall(id="g", function="mcp__codegraph__codegraph_explore", arguments={"query": "token"})
    s = sample("codegraph", 1, calls=[
        NATIVE, graph, bash("codecite search eval x"),
        bash("cd /work && VAR=1 /opt/codegraph/bin/codegraph explore token"),
        bash("grep codegraph ."),
    ])
    assert report.tool_calls(s, "codecite") == 2
    assert report.tool_calls(s, "codegraph") == 2
    assert codecite_calls(s) == 2


def test_codegraph_attachment_counts_only_when_it_runs_the_binary():
    s = sample("codegraph", 1, calls=[bash("attachment://a"), bash("attachment://b")])
    s.attachments = {"a": "echo $(codegraph explore token)", "b": "ls /opt/codegraph/bin"}
    assert report.tool_calls(s, "codegraph") == 1
    assert report.tool_calls(s, "codecite") == 0


def test_codegraph_adoption_uses_condition_and_its_own_calls(monkeypatch):
    # A two-arm stand-in tests counting without introducing Task 4's three-arm tables.
    monkeypatch.setitem(config.ARMS, "graph-test", (("baseline", "baseline"), ("graph-label", "codegraph")))
    graph = ToolCall(id="g", function="mcp__codegraph__codegraph_explore", arguments={})
    base = sample("baseline", 1, passed=True)
    wrong = sample("graph-label", 1, passed=True, calls=[NATIVE, bash("codecite search eval x")])
    l = log("claude-code/m", [base, wrong], arms="graph-test", epochs=1)
    _, rows = table(scorecard([l]))
    assert rows[("claude-code/m", "graph-label")]["used codecite"] == "0/1"
    assert rows[("claude-code/m", "graph-label")]["verdict"] == "not measured (codegraph used in 0 of 1 runs), reported, not gated"

    wrong.events = [model_call([graph, bash("codegraph explore token")])]
    _, rows = table(scorecard([l]))
    assert rows[("claude-code/m", "graph-label")]["used codecite"] == "1/1"
    assert rows[("claude-code/m", "graph-label")]["verdict"].startswith("reported, not gated")

    # A persisted zero takes precedence over transcript fallback and the other tool's count.
    wrong.store = {"codegraph_calls": 0, "codecite_calls": 9}
    _, rows = table(scorecard([l]))
    assert rows[("claude-code/m", "graph-label")]["verdict"] == "not measured (codegraph used in 0 of 1 runs), reported, not gated"
    wrong.events = []
    wrong.store = {"codegraph_calls": 2, "codecite_calls": 0}
    _, rows = table(scorecard([l]))
    assert rows[("claude-code/m", "graph-label")]["verdict"].startswith("reported, not gated")


def adoption(used):
    """A clean pair whose codecite arm calls codecite in `used` of its runs:
    one by the CLI, the rest natively; the others only mention it."""
    calls = [[bash("codecite search eval x")]] + [[NATIVE]] * (used - 1) + [[]] * (EPOCHS - used)
    code = [sample("codecite", e + 1, passed=True, calls=c) for e, c in enumerate(calls)]
    for s, c in zip(code, calls):
        if not c:
            s.events = [model_call(text="`codecite search` might help, but grep will do.")]
    return log(f"openrouter/used-{used}", [sample("baseline", e, passed=True) for e in range(1, EPOCHS + 1)] + code)


def test_used_codecite_is_shown_per_arm():
    _, rows = table(scorecard([adoption(3)]))
    assert rows[("used-3", "codecite")]["used codecite"] == "3/4"
    assert rows[("used-3", "baseline")]["used codecite"] == "0/4"


def test_half_adoption_is_measured():
    _, rows = table(scorecard([adoption(EPOCHS // 2)]))
    assert rows[("used-2", "codecite")]["verdict"].startswith("no loss")


def test_below_half_adoption_is_not_measured():
    _, rows = table(scorecard([adoption(EPOCHS // 2 - 1)]))
    assert rows[("used-1", "codecite")]["verdict"] == "not measured (codecite used in 1 of 4 runs), reported, not gated"


def test_adoption_counts_usable_runs():
    # An errored sample isn't usable: one use in two usable runs is half.
    l = adoption(1)
    for s in l.samples:
        if s.metadata["arm"] == "codecite" and s.epoch > 2:
            s.error = EvalError(message="provider error", traceback="", traceback_ansi="")
    l.eval.config.epochs = 2
    _, rows = table(scorecard([l]))
    assert rows[("used-1", "codecite")]["used codecite"] == "1/2"
    assert rows[("used-1", "codecite")]["verdict"].startswith("no loss")


def test_calls_are_read_back_from_a_log_file(tmp_path):
    write_eval_log(adoption(3), str(tmp_path / "used.eval"))
    (found,) = logs([tmp_path])
    _, rows = table(scorecard([found]))
    assert rows[("used-3", "codecite")]["used codecite"] == "3/4"


def test_a_command_stored_as_an_attachment_is_read(tmp_path):
    # Inspect moves long strings out of the events into sample.attachments.
    s = sample("codecite", 1, calls=[bash("attachment://abc"), bash("attachment://def")])
    s.attachments = {"abc": "cd /work/project && codecite search eval x", "def": "grep -rn codecite ."}
    assert codecite_calls(s) == 1


def calibration(model, passes, turns=3, runs=EPOCHS):
    return log(model, [sample("baseline", e, passed=e <= passes, turns=turns) for e in range(1, runs + 1)], arms="baseline")


def calibration_table(out):
    lines = [line for line in out.splitlines() if line.startswith("|")]
    header = [c.strip() for c in lines[0].strip("|").split("|")]
    return header, {r["model"]: r for r in (dict(zip(header, (c.strip() for c in line.strip("|").split("|")))) for line in lines[2:])}


def test_a_baseline_only_run_is_a_calibration_with_no_verdict():
    out = scorecard([calibration("openrouter/m1", 2, turns=5), calibration("openrouter/m2", 3)], "quick")
    assert out.startswith("**Calibration** (baseline arm only, quick panel): no verdict, and never a pass.")
    header, rows = calibration_table(out)
    assert header == ["model", "runs", "pass", "fails", "timeouts", "sandbox errors", "median turns", "median tokens", "median time"]
    assert (rows["m1"]["pass"], rows["m1"]["median turns"], rows["m2"]["pass"]) == ("50%", "5", "75%")
    assert "no loss" not in out and "loses on" not in out


def test_calibration_in_band():
    out = scorecard([calibration("openrouter/m1", 2), calibration("openrouter/m2", 3)], "quick")
    assert "Pooled baseline pass rate: 62% of 8 runs. Band: in band." in out


@pytest.mark.parametrize(
    "passes, why",
    [
        ((1, 1), "too hard: pooled pass rate under 40%"),
        ((4, 3), "too easy: pooled pass rate over 80%; passes every run: m1"),
        ((4, 0), "passes every run: m1"),
    ],
)
def test_calibration_out_of_band(passes, why):
    out = scorecard([calibration("openrouter/m1", passes[0]), calibration("openrouter/m2", passes[1])], "quick")
    assert f"Band: out of band ({why})." in out


def test_a_short_calibration_is_incomplete():
    out = scorecard([calibration("openrouter/m1", 2), calibration("openrouter/m2", 2, runs=3)], "quick")
    assert "Band: incomplete (m2 3/4 runs)." in out


def test_a_calibration_never_reads_as_a_pass():
    for passes in range(EPOCHS + 1):
        out = scorecard([calibration("openrouter/m1", passes), calibration("openrouter/m2", 2)], "quick")
        assert "no loss" not in out
        assert not out.startswith(("**Quick tier**", "**Full tier**", "| model | arm |"))


def test_an_ab_run_that_lost_its_codecite_samples_is_incomplete_not_a_calibration():
    (only_baseline,) = [log("openrouter/m", [sample("baseline", e, passed=True) for e in range(1, EPOCHS + 1)])]
    _, rows = table(scorecard([only_baseline]))
    assert rows[("m", "codecite")]["verdict"] == f"incomplete (4/0 of {EPOCHS} runs), reported, not gated"


def test_calibration_and_ab_logs_are_not_mixed():
    with pytest.raises(ValueError, match="mix calibration"):
        scorecard([calibration("openrouter/m1", 2), PANEL[0]])


QUESTIONS = ["q1", "q2", "q3"]
SPEC_IDS = [f"{arm}:{q}" for q in QUESTIONS for arm in ("baseline", "codecite")]


def spec_log(model, samples, epochs=2):
    return log(model, samples, task="codecite_evals/spec_questions", sample_ids=SPEC_IDS, epochs=epochs)


def spec_runs(arm, epochs=2, passed=True, skip=0):
    runs = [sample(arm, e, passed=passed, question=q) for q in QUESTIONS for e in range(1, epochs + 1)]
    return runs[skip:]


def task_tables(out):
    """Each task's first table's rows, by the task its tables are headed with."""
    found, current = {}, None
    for line in out.splitlines():
        if line.startswith("**Task: `"):
            current = line.removeprefix("**Task: `").removesuffix("`**")
            found[current] = []
        elif current:
            found[current].append(line)
    return {name: table("\n".join(lines))[1] for name, lines in found.items()}


def test_each_task_gets_its_own_table():
    out = scorecard(PANEL[:1] + [spec_log("openrouter/m1", spec_runs("baseline") + spec_runs("codecite", passed=False))])
    by_task = task_tables(out)
    assert set(by_task) == {"fastapi_middleware", "spec_questions"}
    # Neither task's runs pool into the other's.
    assert by_task["fastapi_middleware"][("m1", "baseline")]["runs"] == "4"
    assert by_task["spec_questions"][("m1", "baseline")]["runs"] == "6"
    assert by_task["spec_questions"][("m1", "codecite")]["pass"] == "0%"
    assert "loses on pass" in by_task["spec_questions"][("m1", "codecite")]["verdict"]


def test_planned_runs_are_questions_times_epochs():
    # 3 questions x 2 epochs = 6 runs per arm, not 2.
    short = task_tables(scorecard([spec_log("openrouter/m", spec_runs("baseline", skip=1) + spec_runs("codecite"))]))
    assert short["spec_questions"][("m", "codecite")]["verdict"] == "incomplete (5/6 of 6 runs), reported, not gated"
    full = task_tables(scorecard([spec_log("openrouter/m", spec_runs("baseline") + spec_runs("codecite"))]))
    assert full["spec_questions"][("m", "codecite")]["verdict"].startswith("no loss")


def test_a_question_sandbox_error_names_the_question():
    runs = spec_runs("baseline", epochs=1) + spec_runs("codecite", epochs=1)[1:]
    runs.append(sample("codecite", 1, stopped="sandbox_error", error="RuntimeError: container killed", question="q1"))
    out = scorecard([spec_log("openrouter/m", runs, epochs=1)])
    assert "- m, codecite, q1, epoch 1: `RuntimeError: container killed`" in out


def test_a_directory_gives_each_task_and_model_its_own_log(tmp_path):
    write_eval_log(log("openrouter/m", [sample("baseline", 1)]), str(tmp_path / "code.eval"))
    write_eval_log(spec_log("openrouter/m", spec_runs("baseline")), str(tmp_path / "spec.eval"))
    assert sorted(found.eval.task for found in logs([tmp_path])) == ["codecite_evals/spec_questions", "fastapi_middleware"]


# Transcript measures: logs whose samples carry model events, as Inspect
# writes them for calls through the agent bridge.

def call(seconds, output_tokens, provider="Google"):
    return ModelEvent(
        model="openrouter/m",
        input=[],
        tools=[],
        tool_choice="auto",
        config=GenerateConfig(),
        output=ModelOutput(
            model="m",
            usage=ModelUsage(output_tokens=output_tokens, total_tokens=output_tokens),
            time=seconds,
        ),
        call=None if provider == "-" else ModelCall(request={}, response={"provider": provider} if provider else {}),
    )


def traced(arm, epoch, calls, wall=60.0, passed=True, failed_calls=0):
    """A sample whose model calls took these (seconds, output tokens, provider);
    provider None leaves it out of the response, "-" logs no response."""
    s = sample(arm, epoch, passed=passed)
    s.total_time = wall
    s.model_usage = {"m": ModelUsage(total_tokens=1000, output_tokens=sum(c[1] for c in calls))}
    s.events = [call(*c) for c in calls]
    for _ in range(failed_calls):
        failed = call(5.0, 0)
        failed.error = "rate limited"
        s.events.append(failed)
    return s


def aa_log(model, samples):
    found = log(model, samples)
    found.eval.task_args = {"arms": "aa"}
    return found


def test_aa_round_is_headed_and_labelled():
    samples = [traced(arm, e, [(10.0, 500)]) for arm in ("baseline-a", "baseline-b") for e in range(1, EPOCHS + 1)]
    out = scorecard([aa_log("openrouter/m", samples)], "quick")
    assert out.splitlines()[1].startswith("**A/A round**")
    _, rows = table(out)
    assert set(rows) == {("m", "baseline-a"), ("m", "baseline-b")}
    assert rows[("m", "baseline-b")]["verdict"].startswith("noise inside the margin")
    assert "loses" not in out


def test_aa_names_the_measures_noise_pushes_past_the_margin():
    a = [traced("baseline-a", e, [(10.0, 500)], wall=60.0 + 10 * e) for e in range(1, EPOCHS + 1)]
    # Every resample of b's median time is more than a quarter above a's.
    b = [traced("baseline-b", e, [(10.0, 500)], wall=160.0 + 10 * e) for e in range(1, EPOCHS + 1)]
    out = scorecard([aa_log("openrouter/m", a + b)])
    _, rows = table(out)
    verdict = rows[("m", "baseline-b")]["verdict"]
    assert verdict.startswith("noise past the margin on time, other time")
    _, spans = table(out, 2, ("model", "arms"))
    row = spans[("m", "baseline-b vs baseline-a")]
    assert row["time"].endswith(" *") and row["other time"].endswith(" *")
    assert not row["model time"].endswith(" *") and not row["turns"].endswith(" *")


def test_ab_logs_stay_baseline_against_codecite():
    out = scorecard(PANEL)
    assert "A/A" not in out
    _, spans = table(out, 2, ("model", "arms"))
    assert set(spans) == {("m1", "codecite vs baseline"), ("m2", "codecite vs baseline")}


def test_transcript_medians_per_arm():
    # baseline: 3 calls of 4 s and 200 tokens in 60 s of wall time; codecite:
    # 2 calls of 10 s and 300 tokens in 50 s, plus a failed call that
    # Inspect retried, which counts neither as a turn nor as model time.
    base = [traced("baseline", e, [(4.0, 200)] * 3, wall=60.0) for e in range(1, EPOCHS + 1)]
    code = [traced("codecite", e, [(10.0, 300)] * 2, wall=50.0, failed_calls=1) for e in range(1, EPOCHS + 1)]
    header, rows = table(scorecard([log("openrouter/m", base + code)]), 1)
    assert header == ["model", "arm", "turns", "output tokens", "model time", "other time", "decode rate", "normalised time", "providers"]
    b, c = rows[("m", "baseline")], rows[("m", "codecite")]
    assert (b["turns"], b["output tokens"], b["model time"], b["other time"], b["decode rate"]) == ("3", "600", "12s", "48s", "50 tok/s")
    assert (c["turns"], c["output tokens"], c["model time"], c["other time"], c["decode rate"]) == ("2", "600", "20s", "30s", "30 tok/s")
    # Both arms decode at 4,800 tokens / 128 s = 37.5 tok/s pooled, so 600
    # output tokens count as 16 s in each.
    assert (b["normalised time"], c["normalised time"]) == ("64s", "46s")


def test_providers_are_counted_per_arm():
    base = [traced("baseline", e, [(4.0, 200, "Google"), (4.0, 200, "Google-Vertex")]) for e in range(1, EPOCHS + 1)]
    code = [traced("codecite", e, [(4.0, 200, "Google"), (4.0, 200, None)]) for e in range(1, EPOCHS + 1)]
    _, rows = table(scorecard([log("openrouter/m", base + code)]), 1)
    assert rows[("m", "baseline")]["providers"] == "Google 4, Google-Vertex 4"
    assert rows[("m", "codecite")]["providers"] == "Google 4, unknown 4"


def test_calls_without_a_logged_response_are_not_logged():
    s = traced("baseline", 1, [(4.0, 200, "Google"), (4.0, 200, "-"), (4.0, 200, "-")])
    _, rows = table(scorecard([log("openrouter/m", [s])]), 1)
    assert rows[("m", "baseline")]["providers"] == "not logged 2, Google 1"


def test_provider_names_cannot_break_the_table():
    s = traced("baseline", 1, [(4.0, 200, "evil | `name`\nnext")])
    _, rows = table(scorecard([log("openrouter/m", [s])]), 1)
    assert rows[("m", "baseline")]["providers"] == "evil / 'name' next 1"


def test_every_measure_gets_an_interval():
    base = [traced("baseline", e, [(4.0, 200)] * 3, wall=60.0 + e) for e in range(1, EPOCHS + 1)]
    code = [traced("codecite", e, [(10.0, 300)] * 2, wall=50.0 + e) for e in range(1, EPOCHS + 1)]
    header, spans = table(scorecard([log("openrouter/m", base + code)]), 2, ("model", "arms"))
    measures = ["pass", "tokens", "time", "turns", "output tokens", "model time", "other time", "decode rate", "normalised time"]
    assert header == ["model", "arms", *measures]
    row = spans[("m", "codecite vs baseline")]
    assert row["pass"] == "+0..+0 pts"
    assert row["turns"] == "-33%..-33% *"
    assert row["model time"] == "+67%..+67% *"
    assert row["decode rate"] == "-40%..-40% *"


def test_logs_without_model_events_leave_the_transcript_measures_blank():
    out = scorecard(PANEL)
    _, rows = table(out, 1)
    r = rows[("m1", "baseline")]
    assert (r["turns"], r["model time"], r["other time"], r["decode rate"], r["providers"]) == ("-", "-", "-", "-", "-")
    _, spans = table(out, 2, ("model", "arms"))
    assert spans[("m1", "codecite vs baseline")]["model time"] == "-"


def test_transcript_measures_survive_a_log_file(tmp_path):
    base = [traced("baseline", e, [(4.0, 200, "Google")] * 3) for e in range(1, EPOCHS + 1)]
    code = [traced("codecite", e, [(4.0, 200, "Anthropic")] * 3) for e in range(1, EPOCHS + 1)]
    write_eval_log(log("openrouter/m", base + code), str(tmp_path / "ab.eval"))
    (found,) = logs([tmp_path / "ab.eval"])
    _, rows = table(scorecard([found]), 1)
    assert rows[("m", "codecite")]["providers"] == "Anthropic 12"
    assert rows[("m", "baseline")]["decode rate"] == "50 tok/s"


def test_normalised_time_drops_a_decode_speed_gap():
    # The same work in both arms, but codecite's host decodes at half the
    # speed: wall time and model time lose, normalised time doesn't move.
    base = [traced("baseline", e, [(5.0, 500)] * 4, wall=40.0 + e) for e in range(1, EPOCHS + 1)]
    code = [traced("codecite", e, [(10.0, 500)] * 4, wall=60.0 + e) for e in range(1, EPOCHS + 1)]
    out = scorecard([log("openrouter/m", base + code)])
    _, spans = table(out, 2, ("model", "arms"))
    row = spans[("m", "codecite vs baseline")]
    assert row["time"].endswith(" *") and row["model time"].endswith(" *")
    assert not row["normalised time"].endswith(" *")


def claude_run(arm, epoch, calls):
    """A Claude Code sample: no model events, its measures in the store."""
    s = sample(arm, epoch, passed=True, calls=[])
    s.model_usage, s.events = {}, []
    s.store = {"agent_turns": 6, "agent_tokens": 9000, "agent_output_tokens": 800, "agent_model_seconds": 20.0, "codecite_calls": calls}
    return s


def test_a_claude_code_log_reads_its_measures_from_the_store(tmp_path):
    runs = [claude_run("baseline", e, 0) for e in range(1, EPOCHS + 1)] + [claude_run("codecite", e, 2) for e in range(1, EPOCHS + 1)]
    write_eval_log(log("claude-code/claude-sonnet-5-5", runs), str(tmp_path / "ab.eval"))
    (found,) = logs([tmp_path / "ab.eval"])
    out = scorecard([found])
    key = ("claude-code/claude-sonnet-5-5", "codecite")
    (_, runs), (_, transcript) = table(out, 0), table(out, 1)
    assert (runs[key]["median tokens"], runs[key]["used codecite"]) == ("9,000", f"{EPOCHS}/{EPOCHS}")
    r = transcript[key]
    assert (r["turns"], r["output tokens"], r["model time"], r["decode rate"], r["providers"]) == ("6", "800", "20s", "40 tok/s", "-")


GATED = "claude-code/m"


def gated(task_id, monkeypatch, tmp_path, gate=None, code_passes=100, tokens=1000, seconds=60.0, runs=100, model=GATED, code_runs=None):
    """An A/B log of task_id over runs epochs on model, by default one of the
    gating panel's: baseline passes every run in 60 s on 1,000 tokens;
    codecite passes code_passes of its code_runs (default runs) on its own
    tokens and seconds. The task's task.json, under a stand-in evals/, may
    carry an old "gate" key."""
    task = tmp_path / "tasks" / task_id
    task.mkdir(parents=True)
    (task / "task.json").write_text(json.dumps({"id": task_id} | ({"gate": gate} if gate else {})))
    monkeypatch.setattr(config, "EVALS_DIR", tmp_path)
    samples = [sample("baseline", e, passed=True) for e in range(1, runs + 1)]
    for e in range(1, (runs if code_runs is None else code_runs) + 1):
        s = sample("codecite", e, passed=e <= code_passes)
        s.model_usage = {"m": ModelUsage(total_tokens=tokens)}
        s.total_time = seconds
        samples.append(s)
    l = log(model, samples, task="codecite_evals/ab", epochs=runs)
    l.eval.task_args = {"task_id": task_id}
    return l


def verdict(l):
    _, rows = table(scorecard([l]))
    return rows[(l.eval.model.removeprefix("openrouter/"), "codecite")]["verdict"]


def spans_row(l):
    _, spans = table(scorecard([l]), 2, ("model", "arms"))
    return spans[(l.eval.model.removeprefix("openrouter/"), "codecite vs baseline")]


@pytest.mark.parametrize("task_id, gate", [("plain", None), ("replay-x", "replay")])
def test_any_sure_drop_in_pass_rate_loses(monkeypatch, tmp_path, task_id, gate):
    # -4 points, with the interval's top below 0: no margin, on any task.
    l = gated(task_id, monkeypatch, tmp_path, gate, code_passes=96)
    assert verdict(l).startswith("loses on pass")
    assert spans_row(l)["pass"].endswith(" *")


def test_a_drop_the_interval_does_not_rule_out_is_no_loss(monkeypatch, tmp_path):
    # One miss in 100: the interval reaches 0, so no sure drop.
    l = gated("plain", monkeypatch, tmp_path, code_passes=99)
    assert verdict(l).startswith("no loss")
    assert not spans_row(l)["pass"].endswith(" *")


@pytest.mark.parametrize("seconds", [72.0, 75.0])
def test_time_up_to_a_quarter_more_is_no_loss(monkeypatch, tmp_path, seconds):
    l = gated("plain", monkeypatch, tmp_path, seconds=seconds)
    assert verdict(l).startswith("no loss")
    assert not spans_row(l)["time"].endswith(" *")


def test_time_past_a_quarter_more_loses(monkeypatch, tmp_path):
    l = gated("plain", monkeypatch, tmp_path, seconds=78.0)
    assert verdict(l).startswith("loses on time")
    assert spans_row(l)["time"].endswith(" *")


def test_less_time_never_loses(monkeypatch, tmp_path):
    assert verdict(gated("plain", monkeypatch, tmp_path, seconds=30.0)).startswith("no loss")


@pytest.mark.parametrize("tokens", [100, 1400, 10_000])
def test_tokens_are_reported_but_never_decide_a_verdict(monkeypatch, tmp_path, tokens):
    l = gated("plain", monkeypatch, tmp_path, tokens=tokens)
    assert verdict(l).startswith("no loss")
    assert f"tokens {tokens / 1000 - 1:+.0%}..{tokens / 1000 - 1:+.0%}" in verdict(l)
    # Tokens have no margin, so their interval is never starred.
    assert not spans_row(l)["tokens"].endswith(" *")


def test_tokens_never_add_to_a_loss(monkeypatch, tmp_path):
    l = gated("plain", monkeypatch, tmp_path, tokens=10_000, seconds=78.0)
    assert verdict(l).startswith("loses on time (")


def test_every_task_names_the_one_gate(monkeypatch, tmp_path):
    out = scorecard([gated("plain", monkeypatch, tmp_path)])
    assert "Gate: any sure drop in pass rate, or time more than 25% up, is a loss; tokens are reported, never a loss" in out


def test_the_gate_line_follows_the_gate(monkeypatch, tmp_path):
    monkeypatch.setitem(report.GATE, "pass", 0.05)
    monkeypatch.setitem(report.GATE, "time", 0.5)
    out = scorecard([gated("plain", monkeypatch, tmp_path)])
    assert "Gate: a sure drop in pass rate of more than 5 points, or time more than 50% up, is a loss" in out


PI = "openrouter/m"


@pytest.mark.parametrize(
    "kwargs, starts",
    [
        ({"seconds": 78.0}, "loses on time ("),
        ({}, "no loss ("),
        ({"code_runs": 90}, "incomplete ("),
    ],
)
def test_every_pi_verdict_is_reported_not_gated(monkeypatch, tmp_path, kwargs, starts):
    v = verdict(gated("plain", monkeypatch, tmp_path, model=PI, **kwargs))
    assert v.startswith(starts) and v.endswith(", reported, not gated")


def test_a_pi_pair_that_is_not_measured_is_reported_not_gated(monkeypatch, tmp_path):
    l = gated("plain", monkeypatch, tmp_path, model=PI)
    for s in l.samples:
        if s.metadata["arm"] == "codecite":
            s.events = []
    v = verdict(l)
    assert v.startswith("not measured (") and v.endswith(", reported, not gated")


@pytest.mark.parametrize("kwargs", [{"seconds": 78.0}, {"code_runs": 90}])
def test_a_claude_code_pair_is_gated(monkeypatch, tmp_path, kwargs):
    assert "not gated" not in verdict(gated("plain", monkeypatch, tmp_path, **kwargs))


def test_a_task_without_a_task_json_takes_the_gate():
    # PANEL's task, fastapi_middleware, has no task.json under a stand-in evals/.
    _, rows = table(scorecard(PANEL))
    assert rows[("m1", "codecite")]["verdict"].startswith("no loss")


def test_a_task_run_by_id_is_named_by_its_id(monkeypatch, tmp_path):
    out = scorecard([gated("replay-x", monkeypatch, tmp_path, "replay")])
    assert out.startswith("**Verdict on `replay-x`**")
    assert "\n\n**Task: `replay-x`**" in out


def assist_run(arm, epoch, blocks, calls=4, nbytes=800):
    """A Claude Code sample of the assist arm: its hook's measures in the store."""
    s = claude_run(arm, epoch, 0)
    if arm == "assist":
        s.store |= {"assist_calls": calls, "assist_blocks": blocks, "assist_bytes": nbytes}
    return s


def test_an_assist_run_used_codecite_when_the_hook_added_a_block():
    runs = [assist_run("baseline", e, 0) for e in range(1, EPOCHS + 1)]
    runs += [assist_run("assist", e, 2 if e <= 2 else 0) for e in range(1, EPOCHS + 1)]
    out = scorecard([log("claude-code/claude-sonnet-5-5", runs, arms="assist")])
    _, rows = table(out, 0)
    assert rows[("claude-code/claude-sonnet-5-5", "assist")]["used codecite"] == f"2/{EPOCHS}"
    assert rows[("claude-code/claude-sonnet-5-5", "assist")]["verdict"].startswith("no loss")


def test_the_assist_arm_shows_its_blocks_and_estimated_tokens():
    runs = [assist_run("baseline", e, 0) for e in range(1, EPOCHS + 1)]
    runs += [assist_run("assist", e, 3, calls=5, nbytes=1200) for e in range(1, EPOCHS + 1)]
    out = scorecard([log("claude-code/claude-sonnet-5-5", runs, arms="assist")])
    header, rows = table(out, 3)
    assert header == ["model", "arm", "searches", "blocks", "bytes", "tokens added (est.)"]
    row = rows[("claude-code/claude-sonnet-5-5", "assist")]
    assert (row["searches"], row["blocks"], row["bytes"], row["tokens added (est.)"]) == ("5", "3", "1,200", "300")
    assert "bytes / 4" in out


def test_an_ab_scorecard_has_no_assist_table():
    out = scorecard(PANEL)
    assert "tokens added" not in out and len(tables(out)) == 3


def tools_log(graph_runs=EPOCHS, graph_used=EPOCHS, codecite_used=EPOCHS):
    graph = ToolCall(id="g", function="mcp__codegraph__codegraph_explore", arguments={})
    samples = [sample("baseline", e, passed=True) for e in range(1, EPOCHS + 1)]
    samples += [sample("codecite", e, passed=True, calls=[NATIVE] if e <= codecite_used else []) for e in range(1, EPOCHS + 1)]
    samples += [sample("codegraph", e, passed=False, calls=[graph] if e <= graph_used else []) for e in range(1, graph_runs + 1)]
    return log("claude-code/m", samples, arms="tools")


def test_three_arm_comparisons_and_gate():
    pair = config.ARMS["tools"]
    assert report.pairs(pair) == [(pair[1], pair[0]), (pair[2], pair[0]), (pair[2], pair[1])]
    assert report.gated((pair[1], pair[0]), pair)
    assert not report.gated((pair[2], pair[0]), pair)
    assert not report.gated((pair[2], pair[1]), pair)


def test_tools_scorecard_renders_each_direct_interval_and_never_gates_codegraph():
    out = scorecard([tools_log()])
    header, rows = table(out)
    assert "used tool" in header
    assert rows[("claude-code/m", "codecite")]["verdict"].startswith("vs baseline: no loss")
    graph = rows[("claude-code/m", "codegraph")]["verdict"]
    assert "reported, not gated" in graph and "loses on" not in graph
    _, spans = table(out, 2, ("model", "arms"))
    assert list(spans) == [("claude-code/m", x) for x in ("codecite vs baseline", "codegraph vs baseline", "codegraph vs codecite")]
    assert [r["pass"] for r in spans.values()] == ["+0..+0 pts", "-100..-100 pts *", "-100..-100 pts *"]


def test_tools_missing_arm_and_low_adoption():
    out = scorecard([tools_log(graph_runs=0)])
    _, rows = table(out)
    assert [key[1] for key in rows] == ["baseline", "codecite", "codegraph"]
    assert "incomplete" in rows[("claude-code/m", "codegraph")]["verdict"]
    _, spans = table(out, 2, ("model", "arms"))
    assert spans[("claude-code/m", "codegraph vs codecite")]["pass"] == "-"
    _, rows = table(scorecard([tools_log(graph_used=0)]))
    assert "not measured (codegraph used in 0 of 4 runs)" in rows[("claude-code/m", "codegraph")]["verdict"]
    assert "reported, not gated" in rows[("claude-code/m", "codegraph")]["verdict"]


@pytest.mark.parametrize("codecite_used, graph_used", [(1, 2), (2, 1), (1, 1), (2, 2)])
def test_tools_head_to_head_requires_adoption_in_both_arms(codecite_used, graph_used):
    _, rows = table(scorecard([tools_log(codecite_used=codecite_used, graph_used=graph_used)]))
    codecite = rows[("claude-code/m", "codecite")]["verdict"]
    baseline, head_to_head = rows[("claude-code/m", "codegraph")]["verdict"].split("; ")
    assert codecite.startswith("vs baseline: not measured" if codecite_used == 1 else "vs baseline: no loss")
    assert baseline.startswith("vs baseline: not measured" if graph_used == 1 else "vs baseline: reported, not gated")
    assert "reported, not gated" in head_to_head
    if min(codecite_used, graph_used) == 1:
        assert head_to_head.startswith("vs codecite: not measured")
        for arm, used in (("codecite", codecite_used), ("codegraph", graph_used)):
            assert (f"{arm} used in 1 of 4 runs" in head_to_head) == (used == 1)
    else:
        assert head_to_head.startswith("vs codecite: reported, not gated (pass")


def test_incompatible_arm_sets_are_not_pooled():
    with pytest.raises(ValueError, match="arm sets"):
        scorecard([tools_log(), log("claude-code/m", [], arms="ab")])


def test_directory_does_not_silently_select_between_arm_sets(tmp_path):
    write_eval_log(tools_log(), str(tmp_path / "tools.eval"))
    write_eval_log(log("claude-code/m", [], arms="ab"), str(tmp_path / "ab.eval"))
    with pytest.raises(ValueError, match="arm sets"):
        list(logs([tmp_path]))


def kinded(model, outcomes):
    """A calibration whose samples carry a question kind and a failure
    reason, as linux-questions scores them: outcomes are (kind, reason)."""
    samples = []
    for e, (kind, reason) in enumerate(outcomes, 1):
        s = sample("baseline", e, passed=reason == "correct")
        s.scores["hidden_tests_and_checks"].metadata = {"kind": kind, "reason": reason}
        samples.append(s)
    return log(model, samples, arms="baseline", epochs=len(outcomes))


def test_calibration_from_memory_column():
    out = scorecard([
        kinded("openrouter/m1", [("value", "correct"), ("value", "from memory"), ("rename", "from memory"), ("errno", "wrong answer"), ("value", "from memory")]),
        kinded("openrouter/m2", [("value", "correct"), ("value", "correct"), ("rename", "correct"), ("errno", "correct"), ("value", "correct")]),
    ], "quick")
    header, rows = calibration_table(out)
    assert header[-1] == "from memory"
    assert (rows["m1"]["from memory"], rows["m2"]["from memory"]) == ("3 of 4", "0 of 0")
    assert "From memory by kind: errno 0 of 1, rename 1 of 1, value 2 of 2." in out


def test_calibration_without_kinds_is_unchanged():
    out = scorecard([calibration("openrouter/m1", 2), calibration("openrouter/m2", 3)], "quick")
    header, _ = calibration_table(out)
    assert "from memory" not in header and "From memory" not in out


def test_a_five_arm_scorecard_compares_each_arm_with_baseline():
    base = [sample("baseline", e, passed=True) for e in (1, 2)]
    runs = {
        "codecite": [sample("codecite", e, passed=True, calls=[NATIVE]) for e in (1, 2)],
        "agents-md": [sample("agents-md", e, passed=True, calls=[bash("codecite search eval x")]) for e in (1, 2)],
        "assist": [sample("assist", e, passed=True, calls=[]) for e in (1, 2)],
        "plugin": [sample("plugin", e, passed=True, calls=[NATIVE]) for e in (1, 2)],
    }
    for s in runs["assist"]:
        # The hook added a block; the agent itself called nothing.
        s.store = {"assist_calls": 3, "assist_blocks": 2, "assist_bytes": 400}
    l = log("claude-code/m", base + [s for r in runs.values() for s in r], arms="channels", epochs=2)
    out = scorecard([l])
    _, rows = table(out)
    assert rows[("claude-code/m", "baseline")]["used tool"] == "0/2"
    for arm in runs:
        assert rows[("claude-code/m", arm)]["used tool"] == "2/2", arm
        assert "vs baseline: " in rows[("claude-code/m", arm)]["verdict"], arm


GRAPH = ToolCall(id="g", function="mcp__codegraph__codegraph_explore", arguments={})


def stored(*names):
    return [{"name": n, "input": "{}"} for n in names]


def adoption_log(model="claude-code/m", epochs=2):
    """An adoption-set log: each arm's runs call that arm's tool, with the
    hook's and the displacement's measures in the store."""
    calls = {
        "baseline": [],
        "codecite": [NATIVE],
        "codegraph": [GRAPH],
        "codegraph-nohook": [GRAPH],
        "codecite-directive": [NATIVE],
    }
    reads = {"baseline": 6, "codecite": 4, "codegraph": 2, "codegraph-nohook": 3, "codecite-directive": 5}
    samples = []
    for arm, c in calls.items():
        for e in range(1, epochs + 1):
            s = sample(arm, e, passed=True, calls=c)
            s.store = {"tool_calls": stored(*(["Read"] * reads[arm] + ["Grep"] * e + ["Glob", "Bash", "mcp__x__y"]))}
            if arm.startswith("codegraph"):
                s.store.update(codegraph_hook_runs=3, codegraph_hook_tier="high" if e == 1 else "none", codegraph_hook_bytes=400 * e)
            samples.append(s)
    return log(model, samples, arms="adoption", epochs=epochs)


def test_the_adoption_scorecard_reports_each_arm_against_baseline_without_a_verdict():
    _, rows = table(scorecard([adoption_log()]))
    for arm in ("codegraph", "codegraph-nohook", "codecite-directive"):
        verdict = rows[("claude-code/m", arm)]["verdict"]
        assert verdict.startswith("vs baseline: reported, not gated (pass"), (arm, verdict)
        assert rows[("claude-code/m", arm)]["used tool"] == "2/2"
    # The codecite arm keeps the gate against baseline; the new arms add none.
    assert rows[("claude-code/m", "codecite")]["verdict"].startswith("vs baseline: no loss")
    assert "loses on" not in scorecard([adoption_log()])


def test_codegraph_install_counts_codegraph_calls_not_hook_runs():
    l = adoption_log()
    for s in l.samples:
        if s.metadata["arm"] in ("codegraph", "codegraph-nohook"):
            s.events = []  # The agent called nothing; its hook ran three times.
    _, rows = table(scorecard([l]))
    for arm in ("codegraph", "codegraph-nohook"):
        assert rows[("claude-code/m", arm)]["used tool"] == "0/2"
        assert "codegraph used in 0 of 2 runs" in rows[("claude-code/m", arm)]["verdict"]
    # CodeGraph's calls, not codecite's, are what count.
    for s in l.samples:
        if s.metadata["arm"] == "codegraph":
            s.events = [model_call([NATIVE, bash("codecite search eval x")])]
    _, rows = table(scorecard([l]))
    assert rows[("claude-code/m", "codegraph")]["used tool"] == "0/2"
    for s in l.samples:
        if s.metadata["arm"] == "codegraph":
            s.events = [model_call([bash("codegraph explore token")])]
    _, rows = table(scorecard([l]))
    assert rows[("claude-code/m", "codegraph")]["used tool"] == "2/2"


def test_codecite_directive_counts_codecite_calls():
    l = adoption_log()
    for s in l.samples:
        if s.metadata["arm"] == "codecite-directive":
            s.events = [model_call([GRAPH, bash("codegraph explore x")])]
    _, rows = table(scorecard([l]))
    assert rows[("claude-code/m", "codecite-directive")]["used tool"] == "0/2"
    assert "codecite used in 0 of 2 runs" in rows[("claude-code/m", "codecite-directive")]["verdict"]
    for s in l.samples:
        if s.metadata["arm"] == "codecite-directive":
            s.events = [model_call([bash("codecite search eval x")])]
    _, rows = table(scorecard([l]))
    assert rows[("claude-code/m", "codecite-directive")]["used tool"] == "2/2"


def test_the_hook_column_shows_runs_tier_and_bytes():
    out = scorecard([adoption_log()])
    header, rows = next((h, {(r["model"], r["arm"]): r for r in rs}) for h, rs in tables(out) if "hook runs" in h)
    assert header == ["model", "arm", "hook runs", "tier", "bytes", "tokens added (est.)"]
    assert set(rows) == {("claude-code/m", "codegraph"), ("claude-code/m", "codegraph-nohook")}
    row = rows[("claude-code/m", "codegraph")]
    assert (row["hook runs"], row["tier"], row["bytes"], row["tokens added (est.)"]) == ("3", "high 1, none 1", "600", "150")


def test_the_displacement_table_shows_median_read_and_grep_calls():
    out = scorecard([adoption_log()])
    header, rows = next((h, {(r["model"], r["arm"]): r for r in rs}) for h, rs in tables(out) if "Read" in h)
    assert header == ["model", "arm", "Read", "Grep", "Glob", "Bash"]
    assert [r["arm"] for r in rows.values()] == ["baseline", "codecite", "codegraph", "codegraph-nohook", "codecite-directive"]
    assert (rows[("claude-code/m", "baseline")]["Read"], rows[("claude-code/m", "codegraph")]["Read"]) == ("6", "2")
    assert rows[("claude-code/m", "baseline")]["Grep"] == "1.5"  # Medians of 1 and 2.
    assert (rows[("claude-code/m", "baseline")]["Glob"], rows[("claude-code/m", "baseline")]["Bash"]) == ("1", "1")


def test_logs_without_stored_calls_get_no_hook_or_displacement_tables():
    out = scorecard([tools_log()])
    assert not any("hook runs" in h or "Read" in h for h, _ in tables(out))


@pytest.mark.parametrize("unused", ["codegraph", "codegraph-nohook"])
def test_the_directive_head_to_head_requires_codegraph_adoption_too(unused):
    # codecite-directive comes after the CodeGraph arms, so it is the second
    # arm of these pairs; the CodeGraph arm's floor must hold as well.
    l = adoption_log()
    for s in l.samples:
        if s.metadata["arm"] == unused:
            s.events = []
    _, rows = table(scorecard([l]))
    verdicts = dict(v.split(": ", 1) for v in rows[("claude-code/m", "codecite-directive")]["verdict"].split("; "))
    assert verdicts[f"vs {unused}"].startswith("not measured (codegraph used in 0 of 2 runs)"), verdicts
    other = ({"codegraph", "codegraph-nohook"} - {unused}).pop()
    assert verdicts[f"vs {other}"].startswith("reported, not gated (pass"), verdicts
    assert verdicts["vs baseline"].startswith("reported, not gated (pass"), verdicts


def verdict_lines(out):
    """The scorecard's verdict bullets, before the tier line and the tables."""
    head = out.split("\n\n**Task: ")[0]
    return [line for line in head.splitlines() if line.startswith("- ")]


def test_a_gating_model_with_no_loss_passes(monkeypatch, tmp_path):
    (line,) = verdict_lines(scorecard([gated("plain", monkeypatch, tmp_path)]))
    assert line.startswith("- **claude-code/m**: passes, no loss (pass ")


def test_a_gating_model_that_loses_fails(monkeypatch, tmp_path):
    (line,) = verdict_lines(scorecard([gated("plain", monkeypatch, tmp_path, seconds=78.0)]))
    assert line.startswith("- **claude-code/m**: fails, loses on time (")


def test_a_level_pair_passes_as_no_loss_not_a_win(monkeypatch, tmp_path):
    # Both arms alike: the intervals sit on 0, which the gate reads as no loss.
    (line,) = verdict_lines(scorecard([gated("plain", monkeypatch, tmp_path)]))
    assert "no loss (pass +0%..+0%" in line and "win" not in line


def test_an_incomplete_or_unmeasured_pair_is_never_a_pass(monkeypatch, tmp_path):
    (line,) = verdict_lines(scorecard([gated("plain", monkeypatch, tmp_path, code_runs=90)]))
    assert line.startswith("- **claude-code/m**: no verdict, so not a pass: incomplete (")
    unmeasured = gated("other", monkeypatch, tmp_path)
    for s in unmeasured.samples:
        if s.metadata["arm"] == "codecite":
            s.events = []
    (line,) = verdict_lines(scorecard([unmeasured]))
    assert line.startswith("- **claude-code/m**: no verdict, so not a pass: not measured (")
    assert "passes" not in line


def test_an_expected_gating_model_with_no_log_is_never_a_pass(monkeypatch, tmp_path):
    out = scorecard([gated("plain", monkeypatch, tmp_path)], expect=["claude-code/m", "claude-code/gone"])
    lines = verdict_lines(out)
    assert lines == [
        "- **claude-code/gone**: no verdict, so not a pass: no log for this task.",
        lines[1],
    ]
    assert lines[1].startswith("- **claude-code/m**: passes, ")


def test_pi_models_get_no_verdict_line(monkeypatch, tmp_path):
    lines = verdict_lines(scorecard(PANEL))
    assert lines == ["- No gating model ran, so no verdict: not a pass."]


def test_a_calibration_and_an_aa_round_have_no_verdict_lines(monkeypatch, tmp_path):
    calibration = log(GATED, [sample("baseline", e, passed=True) for e in range(1, EPOCHS + 1)], arms="baseline")
    assert not scorecard([calibration], "quick").startswith("**Verdict")
    aa = log(GATED, [sample(arm, e, passed=True) for arm in ("baseline-a", "baseline-b") for e in range(1, EPOCHS + 1)], arms="aa")
    out = scorecard([aa], "quick")
    assert "**Verdict" not in out and out.startswith("**Quick tier**")


def channels_log(slow=(), short=()):
    """A channels-set log on a gating model: every arm passes both runs in
    60 s, except the arms in slow (78 s, a loss on time) and in short (one
    run, so incomplete)."""
    samples = []
    for arm in ("baseline", "codecite", "agents-md", "assist", "plugin"):
        for e in (1, 2) if arm not in short else (1,):
            s = sample(arm, e, passed=True, calls=[bash("codecite search eval x")] if arm == "agents-md" else None)
            if arm == "assist":
                s.events = []
                s.store = {"assist_calls": 3, "assist_blocks": 2, "assist_bytes": 400}
            if arm in slow:
                s.total_time = 78.0
            samples.append(s)
    return log("claude-code/m", samples, arms="channels", epochs=2)


def test_a_model_with_two_gated_pairs_fails_when_either_fails_and_names_each():
    (line,) = verdict_lines(scorecard([channels_log(slow=("assist",))]))
    assert line.startswith("- **claude-code/m**: fails: codecite vs baseline passes, no loss (")
    assert "; assist vs baseline fails, loses on time (" in line


def test_a_model_with_two_gated_pairs_passes_only_when_both_do():
    (line,) = verdict_lines(scorecard([channels_log()]))
    assert line.startswith("- **claude-code/m**: passes: codecite vs baseline passes, no loss (")
    assert "; assist vs baseline passes, no loss (" in line
    (line,) = verdict_lines(scorecard([channels_log(short=("assist",))]))
    assert line.startswith("- **claude-code/m**: no verdict, so not a pass: codecite vs baseline passes")
    assert "; assist vs baseline no verdict, so not a pass: incomplete (" in line


def test_no_logs_at_all_still_give_each_expected_model_no_verdict():
    out = scorecard([], "quick", expect=["claude-code/a", "claude-code/b"])
    assert out.startswith("**Verdict**, per gating model:\n\n")
    assert verdict_lines(out) == [
        "- **claude-code/a**: no verdict, so not a pass: no log.",
        "- **claude-code/b**: no verdict, so not a pass: no log.",
    ]
    assert verdict_lines(scorecard([])) == ["- No logs, so no verdict: not a pass."]
