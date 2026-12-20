"""Per task and model, one arm against another: pass rate, median tokens,
median time, and the verdict from docs/design.md (Success criteria).

A log holds the arms its `arms` task argument names (config.ARMS): baseline
and codecite (`ab`, the default), two baseline arms labelled apart from an A/A
round (`aa`), or the baseline arm alone, a calibration (`baseline`). In a
pair, the first arm is the reference. Each measure is a difference between
the arms: pass rate in points (second minus first), median tokens and median
time relative to the first arm's median (second / first - 1). Each gets a 95%
percentile bootstrap interval, each arm resampled on its own. One gate (GATE)
judges every task: codecite loses on correctness when the pass rate's upper
bound is below 0, any sure drop, and on time when the median time's lower
bound is more than 25% above 0. Tokens get an interval and never lose. A
model short of the planned runs in either arm is incomplete, not a pass. A
model's planned runs per arm are the arm's samples times epochs: one sample
for a code task, one per question for spec-questions. An A/A round gets no
verdict: it reports which intervals noise alone pushes past
their margins, where the gate would have called a difference.

Each task gets its own tables, headed by its name, so one task's runs never
pool with another's.

From each sample's transcript (its model events) it also reads the turns
(model calls), the output tokens, the model time (the sum of the calls'
times), the rest of the wall time, the decode rate (output tokens per second
of model time) and the upstream providers OpenRouter says served the calls,
and a normalised time: wall time with the model time recomputed at the
model's decode rate over both arms, so a slower host for one arm drops out.
The scorecard shows their medians per arm, the providers with counts, and a
95% interval for every measure.

A Claude Code run (a claude-code/ model) makes its calls outside Inspect, so
its turns, tokens, model time and tool calls come from the sample's store
instead (claude_code.py), and it names no provider.

Timeouts and sandbox errors both count as failures. They get columns of
their own, each sandbox error is listed under the task's tables, and a model
with any has them named in its verdict, so a loss or pass they helped make
doesn't read as clean. An agent whose own output overflowed or didn't decode
is a plain failure, in neither column.

A pair whose tool arm used its own tool in fewer than half its usable runs
is not measured: the comparison says nothing about a tool the agent rarely
used. The CodeGraph-vs-codecite comparison requires both tools to meet that
floor. Use counts native calls or `bash` calls running the arm's binary in the
model events, or the sample store for Claude Code. An assist run (`arms=assist`,
assist.py) used codecite when its hook added a block, and gets a table of the
hook's calls, blocks, bytes and estimated tokens.

A run of the baseline arm alone (`-T arms=baseline`, recorded in the log's
task arguments) is a calibration, not an A/B run: per task, it gets a
calibration table, with pass rate, median turns, tokens and time per model and
the pooled pass rate against the band, and no verdict. A calibration is never
a pass.

    uv run codecite-eval-report [--tier quick|full] [LOG_DIR_OR_FILES...]

The default logs are the tier's, inspect/logs/<tier>/, else inspect/logs/
(both under evals/, see config.py).
Given a directory, it reads one log per task and model: the newest finished
one, else the newest. The tier heads the scorecard: quick is the gate run, and
a pair that loses there is rerun on the full tier, at its epochs (10 by
default, or what the task's task.json sets), before it blocks.
"""

import argparse
import json
import random
import sys
from collections import Counter, defaultdict
from dataclasses import dataclass, field
from pathlib import Path
from statistics import median

from inspect_ai.event import ModelEvent
from inspect_ai.log import list_eval_logs, read_eval_log
from inspect_ai.model import ChatMessageAssistant

from codecite_evals import config
from codecite_evals.tool_use import CLI, GRAPH_CLI, cli

# The margin that stars the measures outside the gate in the intervals table.
MARGIN = 0.05
# The gate's margin for each of the verdict's three measures, the same for
# every task: any sure drop in pass rate loses, and time past a quarter more.
# Tokens have none (None): reported, never a loss, whatever they cost. A
# task.json's old "gate" key is ignored.
GATE = {"pass": 0.0, "tokens": None, "time": 0.25}
# A pair is measured when its tool arm used its own tool in at least this
# share of its usable runs.
ADOPTION = 0.5
# The codecite MCP server's tools: `mcp__codecite__<tool>` when configured by
# hand, `mcp__plugin_codecite_codecite__<tool>` when the plugin supplies it.
NATIVE = {
    "codecite": ("mcp__codecite__", "mcp__plugin_codecite_codecite__"),
    "codegraph": ("mcp__codegraph__",),
}
# The tool each condition's use is counted for; any other condition counts
# codecite (the directive arm included).
CONDITION_TOOL = {
    "codegraph": "codegraph",
    "codegraph-install": "codegraph",
    "codegraph-nohook": "codegraph",
}
ATTACHMENT = "attachment://"


def is_codecite_tool(name: str) -> bool:
    """Whether a tool call is to one of codecite's MCP tools."""
    return name.startswith(NATIVE["codecite"])
RESAMPLES = 10_000
SEED = 0
# A task is in band when baseline passes this share of runs, pooled over the
# quick panel's models, and no model passes every run (docs/design.md).
BAND = (0.40, 0.80)
CALIBRATION = (
    "**Calibration** (baseline arm only, {tier} panel): no verdict, and never a pass. "
    "The task is in band when baseline passes 40–80% of runs pooled over models and no model passes every run."
)
AA = "**A/A round**: both arms are baseline, with the same prompt and sandbox, so every difference is noise."
TIERS = {
    "quick": (
        "**Quick tier** (the gate run): a losing pair is rerun on the full tier, at more epochs, before it blocks."
        " The gate is Claude Code's panel; pi's models are reported beside it."
    ),
    "full": (
        "**Full tier** (the rerun): a loss here blocks."
        " The gate is Claude Code's panel; pi's models are reported beside it."
    ),
}
# Models outside the gating panel: pi's, on OpenRouter. Their verdicts are
# reported and never gate.
UNGATED = "openrouter/"


def gate_line():
    """The gate as the scorecard states it, from GATE."""
    drop = GATE["pass"]
    pass_rule = "any sure drop in pass rate" if not drop else f"a sure drop in pass rate of more than {drop * 100:.0f} points"
    return (
        f"Gate: {pass_rule}, or time more than {GATE['time']:.0%} up, is a loss; tokens are reported, never a loss"
        " (docs/design.md, Success criteria)."
    )


def logs(paths: list[Path], tier=None):
    """The logs at these files and directories; from a directory, one per
    task and model. With no paths, the tier's log directory."""
    if not paths:
        paths = [config.LOGS / tier if tier else config.LOGS]
    for path in paths:
        if not path.exists():
            sys.exit(f"no logs at {path}")
        if not path.is_dir():
            yield read_eval_log(str(path))
            continue
        newest = {}  # (task, model) -> header
        arm_sets = {}
        for info in list_eval_logs(str(path)):
            head = read_eval_log(info.name, header_only=True)
            key = (head.status == "success", head.eval.created)
            run = (task_name(head), head.eval.model)
            pair = log_arms(head)
            if run in arm_sets and arm_sets[run] != pair:
                raise ValueError(f"incompatible arm sets for {run}; report logs apart")
            arm_sets[run] = pair
            if run not in newest or key > newest[run][0]:
                newest[run] = (key, info.name)
        for _, name in newest.values():
            yield read_eval_log(name)


def interval(rng, base, code, stat):
    """95% percentile bootstrap interval of stat(second arm, first arm)."""
    draws = sorted(
        stat(rng.choices(code, k=len(code)), rng.choices(base, k=len(base))) for _ in range(RESAMPLES)
    )
    return draws[int(0.025 * RESAMPLES)], draws[int(0.975 * RESAMPLES) - 1]


@dataclass
class Run:
    """One scored sample."""

    passed: bool
    tokens: int
    seconds: float
    stopped: str | None = None
    output_tokens: int = 0
    # From the transcript: None for a sample whose log kept no model events.
    turns: int | None = None
    model_seconds: float | None = None
    providers: Counter = field(default_factory=Counter)
    # The model's decode rate over both arms' runs, set once they are read.
    pooled_rate: float | None = None
    # Whether the sample used its arm's tool (or the assist hook added a block).
    used: bool = False
    # Assistant messages: the turns of a sample whose log kept no model events.
    replies: int = 0
    # The assist arm's hook (assist.py): the searches it saw, the
    # blocks it added and their bytes. None outside that arm.
    assist_calls: int | None = None
    assist_blocks: int | None = None
    assist_bytes: int | None = None
    # A question task's kind of question and failure reason (linux-questions).
    kind: str | None = None
    reason: str | None = None
    # CodeGraph's prompt hook (codegraph_install.py): its runs, the highest
    # tier it reached and the bytes it injected. None outside the codegraph arms.
    hook_runs: int | None = None
    hook_tier: str | None = None
    hook_bytes: int | None = None
    # The Read, Grep, Glob and Bash calls in the run's stored tool calls.
    displaced: Counter | None = None

    @property
    def other_seconds(self):
        return None if self.model_seconds is None else self.seconds - self.model_seconds

    @property
    def decode_rate(self):
        """Output tokens per second of model time."""
        return self.output_tokens / self.model_seconds if self.model_seconds else None

    @property
    def normalised_seconds(self):
        """Wall time with the model time recomputed at the model's pooled
        decode rate: a decode-speed gap between the arms (a slower host)
        drops out, while more output or more tool time still counts."""
        if self.other_seconds is None or not self.pooled_rate:
            return None
        return self.other_seconds + self.output_tokens / self.pooled_rate


# Every measure with an interval: (column, how to read it from a Run, kind).
# The first three make the verdict.
MEASURES = [
    ("pass", lambda r: r.passed, "points"),
    ("tokens", lambda r: r.tokens, "ratio"),
    ("time", lambda r: r.seconds, "ratio"),
    ("turns", lambda r: r.turns, "ratio"),
    ("output tokens", lambda r: r.output_tokens, "ratio"),
    ("model time", lambda r: r.model_seconds, "ratio"),
    ("other time", lambda r: r.other_seconds, "ratio"),
    ("decode rate", lambda r: r.decode_rate, "ratio"),
    ("normalised time", lambda r: r.normalised_seconds, "ratio"),
]


def call_seconds(event):
    """How long one model call took: the generation's own time, else
    Inspect's working time, else its start to its end."""
    for seconds in (event.output.time if event.output else None, event.working_time):
        if seconds is not None:
            return seconds
    if event.completed and event.timestamp:
        return (event.completed - event.timestamp).total_seconds()
    return 0.0


def transcript(sample):
    """Turns, model seconds and providers from a sample's model events, or
    None and None for a sample with none. Calls that errored were retried, so
    only the ones that returned count."""
    turns, seconds, providers = 0, 0.0, Counter()
    for event in sample.events or []:
        if event.event != "model" or event.error or getattr(event, "pending", None):
            continue
        turns += 1
        seconds += call_seconds(event)
        # Inspect keeps a call's raw response only with --log-model-api
        # (panel.sh passes it); without, only each model's first few.
        if event.call is None:
            providers["not logged"] += 1
        else:
            providers[clean(str((event.call.response or {}).get("provider") or "unknown"))] += 1
    return (turns, seconds, providers) if turns else (None, None, providers)


def clean(text, limit=40):
    """External text made safe for a table cell."""
    return " ".join(text.replace("|", "/").replace("`", "'").split())[:limit]


def pass_diff(code, base):
    return sum(code) / len(code) - sum(base) / len(base)


def median_ratio(code, base):
    m = median(base)
    if m == 0:
        return 0.0 if median(code) == 0 else float("inf")
    return median(code) / m - 1


def stopped(metadata):
    """Why the agent stopped: agent_timeout, agent_output, sandbox_error or None. Logs from
    before the two were told apart only carry timed_out, which meant either."""
    return metadata.get("stopped") or ("agent_timeout" if metadata.get("timed_out") else None)


def tool_calls(sample, tool="codecite"):
    """Count calls to this tool's native tools or binary in the transcript."""
    calls = 0
    for event in sample.events or []:
        if not isinstance(event, ModelEvent) or not event.output.choices:
            continue
        for call in event.output.message.tool_calls or []:
            if call.function.startswith(NATIVE[tool]):
                calls += 1
            elif call.function == "bash":
                command = call.arguments.get("command") if isinstance(call.arguments, dict) else None
                if isinstance(command, str) and command.startswith(ATTACHMENT):
                    # Inspect stores long strings apart, in the sample's attachments.
                    command = (sample.attachments or {}).get(command.removeprefix(ATTACHMENT))
                calls += isinstance(command, str) and bool(cli(tool).search(command))
    return calls


codecite_calls = tool_calls


def listed(error, limit=200):
    """An error on one line, short and fenced: the scorecard is posted where
    agents read it, and the text can carry whatever the sandbox printed."""
    text = " ".join(error.split()).replace("`", "'")
    return f"`{text[:limit]}…`" if len(text) > limit else f"`{text}`"


def fits(lo, hi, margin=MARGIN):
    """Whether an interval lies inside the margin on both sides of 0. With no
    margin (None), it always does: the measure is only reported."""
    return margin is None or (-margin <= lo and hi <= margin)


def past(measure, lo, hi):
    """Whether an interval is starred: for the gate's measures, wholly past
    the gate's margin on either side of 0, where the gate sees a sure
    difference (a loss on the high side for time, the low side for pass); for
    the rest, outside MARGIN. Tokens, with no margin, never are."""
    if measure not in GATE:
        return not fits(lo, hi)
    margin = GATE[measure]
    return margin is not None and (lo > margin or hi < -margin)


def losses(found):
    """The gate's measures this pair loses on: pass when its upper bound is
    below the margin under 0, time when its lower bound is past the margin
    over 0. Tokens never lose."""
    (_, pass_hi), (time_lo, _) = found["pass"], found["time"]
    return [m for m, lost in (("pass", pass_hi < -GATE["pass"]), ("time", time_lo > GATE["time"])) if lost]


def span(lo, hi, kind):
    if kind == "points":
        return f"{lo * 100:+.0f}..{hi * 100:+.0f} pts"
    return f"{lo:+.0%}..{hi:+.0%}"


def seconds(value):
    return f"{value:.0f}s" if value >= 10 else f"{value:.1f}s"


def medians(runs):
    """The transcript cells for one arm's runs: each measure's median over
    the runs that have it."""

    def cell(value, form):
        known = [v for v in map(value, runs) if v is not None]
        return form(median(known)) if known else "-"

    providers = sum((r.providers for r in runs), Counter())
    return " | ".join([
        cell(lambda r: r.turns, lambda m: f"{m:.0f}"),
        cell(lambda r: r.output_tokens, lambda m: f"{m:,.0f}"),
        cell(lambda r: r.model_seconds, seconds),
        cell(lambda r: r.other_seconds, seconds),
        cell(lambda r: r.decode_rate, lambda m: f"{m:.0f} tok/s"),
        cell(lambda r: r.normalised_seconds, seconds),
        ", ".join(f"{name} {n}" for name, n in providers.most_common()) or "-",
    ])


def task_name(log):
    """The task's name: its task_id argument when it ran as the `ab` task
    (codecite_evals/ab -T task_id=<id>, as a replay task does), else its own;
    for a size-dial task, with the corpus size it ran at after an @
    (house_rules@m), so each size gets its own table and a run left on the
    default size shares the default's."""
    args = log.eval.task_args or {}
    name = log.eval.task.removeprefix("codecite_evals/")
    name = args.get("task_id", name) if name == "ab" else name
    size = args.get("corpus") or default_corpus(name)
    return f"{name}@{size}" if size else name


def default_corpus(name: str) -> str:
    """A size-dial task's default corpus size, by its task's name (house_rules
    or house-rules); empty for any other task, or one not on disk."""
    try:
        meta = json.loads((config.task_dir(name.replace("_", "-")) / "task.json").read_text())
    except (OSError, ValueError):
        return ""
    return meta["corpus"].get("default", "") if meta.get("kind") == "corpus" else ""


def per_arm(log, arm, arms=2):
    """How many samples of the dataset are this arm's: sample ids are the arm
    (a code task) or `<arm>:<question>` (spec-questions). Without ids, the
    samples split evenly over the log's arms."""
    ids = log.eval.dataset.sample_ids
    if ids:
        return sum(str(i) == arm or str(i).startswith(f"{arm}:") for i in ids) or 1
    return max(1, (log.eval.dataset.samples or arms) // arms)


def calibrating(log):
    """Whether this log ran the baseline arm alone."""
    return (log.eval.task_args or {}).get("arms") == "baseline"


def log_arms(log):
    name = (log.eval.task_args or {}).get("arms", "ab")
    if name not in config.ARMS:
        raise ValueError(f"unknown arm set: {name}")
    return config.ARMS[name]


def pairs(pair):
    """Compare each arm to the reference, then the non-reference arms."""
    return [(arm, pair[0]) for arm in pair[1:]] + [
        (b, a) for i, a in enumerate(pair[1:]) for b in pair[i + 2 :]
    ]


def gated(comparison, pair):
    """Only codecite against the reference carries the gate."""
    code, base = comparison
    return code[1] == "codecite" and base == pair[0]


def scorecard(logs, tier=None, expect=()):
    """The scorecard for these eval logs, as markdown: a verdict line per
    gating model and task, then the tier, then tables per task: the A/B (or
    A/A) tables, or the calibration table when every log ran baseline alone.
    expect names the gating models that should have run; one with no log
    gets a verdict line that says so, never a pass."""
    logs = list(logs)
    kinds = {calibrating(log) for log in logs}
    if len(kinds) > 1:
        raise ValueError("these logs mix calibration runs (arms=baseline) with A/B runs; report them apart")
    runs = defaultdict(list)  # (task, model, arm) -> [Run]
    errors = defaultdict(list)  # task -> [(model, arm, question, epoch, sandbox error)]
    planned = {}  # (task, model, arm) -> runs
    arms = {}  # (task, model) -> ((label, condition), ...)
    for log in logs:
        name, model = task_name(log), log.eval.model
        pair = log_arms(log)
        if (name, model) in arms and arms[(name, model)] != pair:
            raise ValueError(f"incompatible arm sets for {name}, {model}; report logs apart")
        arms[(name, model)] = pair
        for label, _ in pair:
            planned[(name, model, label)] = per_arm(log, label, len(pair)) * (log.eval.config.epochs or 1)
        for s in log.samples or []:
            if s.error or not s.scores:
                continue
            arm = s.metadata["arm"]
            condition = dict(pair).get(arm, s.metadata.get("condition"))
            tool = CONDITION_TOOL.get(condition, "codecite")
            score = next(iter(s.scores.values()))
            usage = (s.model_usage or {}).values()
            metadata = score.metadata or {}
            why = stopped(metadata)
            turns, model_seconds, providers = transcript(s)
            # Claude Code's calls bypass Inspect: its agent keeps their
            # measures in the store (claude_code.py).
            agent = s.store or {}
            if "agent_turns" in agent:
                turns, model_seconds = agent["agent_turns"] or None, agent.get("agent_model_seconds")
            runs[(name, model, arm)].append(Run(
                passed=score.value == 1,
                tokens=agent.get("agent_tokens", sum(u.total_tokens or 0 for u in usage)),
                seconds=s.total_time or 0.0,
                stopped=why,
                turns=turns,
                output_tokens=agent.get("agent_output_tokens", sum(u.output_tokens or 0 for u in usage)),
                model_seconds=model_seconds,
                providers=providers,
                # An assist run reaches codecite only through its hook's blocks.
                used=agent["assist_blocks"] > 0 if "assist_blocks" in agent else agent.get(f"{tool}_calls", tool_calls(s, tool)) > 0,
                replies=sum(isinstance(m, ChatMessageAssistant) for m in s.messages or []),
                assist_calls=agent.get("assist_calls"),
                assist_blocks=agent.get("assist_blocks"),
                assist_bytes=agent.get("assist_bytes"),
                kind=metadata.get("kind"),
                reason=metadata.get("reason"),
                hook_runs=agent.get("codegraph_hook_runs"),
                hook_tier=agent.get("codegraph_hook_tier"),
                hook_bytes=agent.get("codegraph_hook_bytes"),
                displaced=(
                    Counter(c.get("name") for c in agent["tool_calls"] if isinstance(c, dict))
                    if isinstance(agent.get("tool_calls"), list) else None
                ),
            ))
            if why == "sandbox_error":
                # A question's sample is named by its question; a code task's by its arm alone.
                errors[name].append((model, arm, s.metadata.get("question"), s.epoch, metadata.get("sandbox_error") or "unknown error"))

    rng = random.Random(SEED)
    ruled = defaultdict(list)  # (task, model label) -> [gated verdict]
    if kinds == {True}:
        out = [CALIBRATION.format(tier=tier or "this")]
    else:
        out = [TIERS[tier]] if tier else []
        if any(len(pair) > 1 and len({condition for _, condition in pair}) == 1 for pair in arms.values()):
            out.append(AA)
    for name in sorted({k[0] for k in planned}):
        if out:
            out.append("")
        if kinds == {True}:
            out += calibration(name, runs, planned)
        else:
            out += table(rng, name, runs, planned, arms, ruled)
        out += listed_errors(errors[name])
    if kinds != {True}:
        out = gate_verdicts(planned, arms, ruled, expect) + out
    return "\n".join(out)


def ruling(verdict):
    """A gated pair's verdict, led by what it means for the gate."""
    if verdict.startswith("no loss"):
        return "passes, " + verdict
    if verdict.startswith("loses on"):
        return "fails, " + verdict
    return "no verdict, so not a pass: " + verdict


def model_ruling(found):
    """One gating model's line from its gated pairs, (label, verdict) each.
    With more than one pair, the line opens with the model's outcome: fails
    when any pair fails, no verdict when any has none, passes only when
    every one passes; then each pair, named."""
    if len(found) == 1:
        return ruling(found[0][1])
    rulings = [ruling(v) for _, v in found]
    if any(r.startswith("fails") for r in rulings):
        overall = "fails"
    elif all(r.startswith("passes") for r in rulings):
        overall = "passes"
    else:
        overall = "no verdict, so not a pass"
    return f"{overall}: " + "; ".join(f"{label} {r}" for (label, _), r in zip(found, rulings))


def gate_verdicts(planned, arms, ruled, expect):
    """The scorecard's first lines: per task, a line per gating model (any
    model outside UNGATED). A model with no gated pair, or named in expect
    with no log, gets no pass; with no logs at all, every expected model
    reads so. An A/A round has no verdict to give."""
    if not planned:
        lines = [f"- **{model}**: no verdict, so not a pass: no log." for model in sorted(set(expect))]
        return ["**Verdict**, per gating model:", ""] + (lines or ["- No logs, so no verdict: not a pass."]) + [""]
    out = []
    for name in sorted({k[0] for k in planned}):
        pairs_run = {model: pair for (task, model), pair in arms.items() if task == name}
        if pairs_run and all(len({c for _, c in pair}) == 1 for pair in pairs_run.values()):
            continue
        gating = sorted({m for m in pairs_run if not m.startswith(UNGATED)} | set(expect))
        if out:
            out.append("")
        out += [f"**Verdict on `{name}`**, per gating model:", ""]
        if not gating:
            out.append("- No gating model ran, so no verdict: not a pass.")
        for model in gating:
            if model not in pairs_run:
                line = "no verdict, so not a pass: no log for this task"
            elif found := ruled.get((name, model)):
                line = model_ruling(found)
            else:
                line = "no verdict, so not a pass: no gated pair"
            out.append(f"- **{model}**: {line}.")
    return out + ([""] if out else [])


def counts(r):
    """The cells every table shares: pass, fails, timeouts, sandbox errors."""
    return (
        f"{sum(x.passed for x in r) / len(r):.0%} | {sum(not x.passed for x in r)} | {sum(x.stopped == 'agent_timeout' for x in r)}"
        f" | {sum(x.stopped == 'sandbox_error' for x in r)}"
    )


def calibration(name, runs, planned):
    """One task's baseline alone, per model, and where the pooled pass rate
    falls against the band. No verdict: a calibration says nothing of codecite."""
    # A task whose questions have kinds (linux-questions) also shows how many
    # failures gave the real kernel's answer: answered from memory.
    kinded = any(x.kind for k, r in runs.items() if k[0] == name for x in r)
    out = [
        f"**Task: `{name}`**",
        "",
        "| model | runs | pass | fails | timeouts | sandbox errors | median turns | median tokens | median time |"
        + (" from memory |" if kinded else ""),
        "|---|---|---|---|---|---|---|---|---|" + ("---|" if kinded else ""),
    ]
    short, perfect, pooled, failed = [], [], [], []
    for model in sorted({k[1] for k in planned if k[0] == name}):
        r = runs.get((name, model, "baseline"), [])
        want = planned[(name, model, "baseline")]
        label = model.removeprefix("openrouter/")
        if len(r) < want:
            short.append(f"{label} {len(r)}/{want}")
        if r and all(x.passed for x in r):
            perfect.append(label)
        pooled += [x.passed for x in r]
        cells = (
            f"{counts(r)} | {median(x.turns if x.turns is not None else x.replies for x in r):.0f}"
            f" | {median(x.tokens for x in r):,.0f} | {median(x.seconds for x in r):.0f}s"
            if r
            else "- | - | - | - | - | - | -"
        )
        if kinded:
            fails = [x for x in r if not x.passed]
            failed += fails
            cells += f" | {sum(x.reason == 'from memory' for x in fails)} of {len(fails)}"
        out.append(f"| {label} | {len(r)} | {cells} |")
    low, high = BAND
    rate = sum(pooled) / len(pooled) if pooled else 0.0
    if short:
        band = f"incomplete ({', '.join(short)} runs)"
    else:
        misses = []
        if rate < low:
            misses.append(f"too hard: pooled pass rate under {low:.0%}")
        if rate > high:
            misses.append(f"too easy: pooled pass rate over {high:.0%}")
        if perfect:
            misses.append(f"passes every run: {', '.join(perfect)}")
        band = "in band" if not misses else "out of band (" + "; ".join(misses) + ")"
    out += ["", f"Pooled baseline pass rate: {rate:.0%} of {len(pooled)} runs. Band: {band}."]
    if kinded and failed:
        by_kind = Counter(x.kind for x in failed)
        memory = Counter(x.kind for x in failed if x.reason == "from memory")
        out.append("From memory by kind: " + ", ".join(f"{k} {memory[k]} of {n}" for k, n in sorted(by_kind.items())) + ".")
    return out


def adoption_shortfall(condition, runs):
    """Why a tool arm did not meet the adoption floor, or None."""
    used = sum(x.used for x in runs)
    if used < ADOPTION * len(runs):
        tool = CONDITION_TOOL.get(condition, "codecite")
        return f"{tool} used in {used} of {len(runs)} runs"


def table(rng, name, runs, planned, arms, ruled=None):
    """One task's tables: per model, the arms and their verdicts; the
    transcript medians; and every measure's interval. Each gating model's
    gated verdicts also go to ruled, keyed by task and model."""
    out = [f"**Task: `{name}`**", "", gate_line(), ""]
    tool_header = "used tool" if any(len(pair) > 2 for (task, _), pair in arms.items() if task == name) else "used codecite"
    out += [
        f"| model | arm | runs | {tool_header} | pass | fails | timeouts | sandbox errors | median tokens | median time | verdict |",
        "|---|---|---|---|---|---|---|---|---|---|---|",
    ]
    detail = [
        "",
        "Medians from the transcripts, and the upstream providers that served the model calls:",
        "",
        "| model | arm | turns | output tokens | model time | other time | decode rate | normalised time | providers |",
        "|---|---|---|---|---|---|---|---|---|",
    ]
    spans = [
        "",
        (
            "95% intervals, second arm against the first (* wholly past the gate's margin on either side of 0"
            f" for pass and time, outside {MARGIN:.0%} either side for the rest; tokens are never starred):"
        ),
        "",
        "| model | arms | " + " | ".join(measure for measure, _, _ in MEASURES) + " |",
        "|---|---|" + "---|" * len(MEASURES),
    ]
    assisted, hooked_arms, displaced = [], [], []
    for model in sorted({k[1] for k in planned if k[0] == name}):
        label = model.removeprefix("openrouter/")
        pair = arms[(name, model)]
        aa = len({condition for _, condition in pair}) == 1
        arm_runs = {arm: runs.get((name, model, arm), []) for arm, _ in pair}
        all_runs = [r for arm, _ in pair for r in arm_runs[arm]]
        timed = [r for r in all_runs if r.model_seconds]
        if timed:
            pooled = sum(r.output_tokens for r in timed) / sum(r.model_seconds for r in timed)
            for r in all_runs:
                r.pooled_rate = pooled
        verdicts = defaultdict(list)
        for comparison in pairs(pair):
            (b_label, b_condition), (a_label, a_condition) = comparison
            first, second = arm_runs[a_label], arm_runs[b_label]
            want_a, want_b = planned[(name, model, a_label)], planned[(name, model, b_label)]
            # Assist retains the existing codecite hook gate.
            is_gate = gated(comparison, pair) or (b_condition == "assist" and comparison[1] == pair[0])
            if len(first) < want_a or len(second) < want_b:
                of = want_a if want_a == want_b else f"{want_a}/{want_b}"
                verdict = f"incomplete ({len(first)}/{len(second)} of {of} runs)"
                spans.append(f"| {label} | {b_label} vs {a_label} | " + " | ".join("-" for _ in MEASURES) + " |")
            else:
                found = {}
                for measure, value, kind in MEASURES:
                    a = [v for v in map(value, first) if v is not None]
                    b = [v for v in map(value, second) if v is not None]
                    found[measure] = interval(rng, a, b, pass_diff if kind == "points" else median_ratio) if a and b else None
                cells = [
                    "-" if found[m] is None else span(*found[m], kind) + (" *" if past(m, *found[m]) else "")
                    for m, _, kind in MEASURES
                ]
                spans.append(f"| {label} | {b_label} vs {a_label} | " + " | ".join(cells) + " |")
                p, t, s = found["pass"], found["tokens"], found["time"]
                ranges = f" (pass {p[0]:+.0%}..{p[1]:+.0%}, tokens {t[0]:+.0%}..{t[1]:+.0%}, time {s[0]:+.0%}..{s[1]:+.0%})"
                adoption_arms = [(b_condition, second)]
                # A CodeGraph arm against a codecite arm, in either order:
                # both tools must meet the floor.
                tools = {CONDITION_TOOL.get(c) or c for c in (a_condition, b_condition)}
                if tools in ({"codegraph", "codecite"}, {"codegraph", "codecite-directive"}):
                    adoption_arms.append((a_condition, first))
                if aa:
                    # Noise alone made these differences: no verdict, only which
                    # intervals it pushed past the margin.
                    wide = [m for m, _, _ in MEASURES if found[m] is not None and past(m, *found[m])]
                    verdict = ("noise past the margin on " + ", ".join(wide) if wide else "noise inside the margin") + ranges
                elif shortfalls := [why for condition, r in adoption_arms if (why := adoption_shortfall(condition, r))]:
                    verdict = f"not measured ({', '.join(shortfalls)})"
                elif is_gate:
                    lost = losses(found)
                    verdict = ("loses on " + ", ".join(lost) if lost else "no loss") + ranges
                else:
                    verdict = "reported, not gated" + ranges
            crashed = [sum(x.stopped == "sandbox_error" for x in r) for r in (first, second)]
            if any(crashed):
                verdict += f", with sandbox errors ({a_label} {crashed[0]}, {b_label} {crashed[1]})"
            if not aa and (model.startswith(UNGATED) or not is_gate) and "reported, not gated" not in verdict:
                # Every verdict of a model outside the gating panel, incomplete
                # and not measured too.
                verdict += ", reported, not gated"
            verdicts[b_label].append((f"vs {a_label}: " if len(pair) > 2 else "") + verdict)
            if ruled is not None and is_gate and not aa and not model.startswith(UNGATED):
                ruled[(name, model)].append((f"{b_label} vs {a_label}", verdict))
        for arm, _ in pair:
            r = arm_runs[arm]
            cells = (
                f"{counts(r)} | {median(x.tokens for x in r):,.0f} | {median(x.seconds for x in r):.0f}s"
                if r else "- | - | - | - | - | -"
            )
            out.append(f"| {label} | {arm} | {len(r)} | {sum(x.used for x in r)}/{len(r)} | {cells} | {'; '.join(verdicts[arm])} |")
            detail.append(f"| {label} | {arm} | {medians(r)} |")
            if hooked := [x for x in r if x.assist_calls is not None]:
                assisted.append(f"| {label} | {arm} | {assist_medians(hooked)} |")
            if hooked := [x for x in r if x.hook_runs is not None]:
                hooked_arms.append(f"| {label} | {arm} | {hook_cells(hooked)} |")
            if shown := [x for x in r if x.displaced is not None]:
                displaced.append(f"| {label} | {arm} | {displacement_cells(shown)} |")
    return (
        out + detail + spans
        + (ASSISTED + assisted if assisted else [])
        + (HOOKED + hooked_arms if hooked_arms else [])
        + (DISPLACED + displaced if displaced else [])
    )


ASSISTED = [
    "",
    "What the assist hook added, medians per run (tokens are bytes / 4, an estimate):",
    "",
    "| model | arm | searches | blocks | bytes | tokens added (est.) |",
    "|---|---|---|---|---|---|",
]


def assist_medians(runs):
    """The assist table's cells for one arm's runs."""
    return " | ".join([
        f"{median(x.assist_calls for x in runs):.0f}",
        f"{median(x.assist_blocks for x in runs):.0f}",
        f"{median(x.assist_bytes for x in runs):,.0f}",
        f"{median(x.assist_bytes for x in runs) / 4:,.0f}",
    ])


def listed_errors(errors):
    """A task's sandbox errors, listed under its tables."""
    out = []
    if errors:
        out += ["", "Sandbox errors (scored as failures):", ""]
        for model, arm, which, epoch, error in sorted(errors, key=lambda e: (e[0], e[1], e[2] or "", e[3])):
            question = f"{which}, " if which else ""
            out.append(f"- {model.removeprefix('openrouter/')}, {arm}, {question}epoch {epoch}: {listed(error)}")
    return out


def main():
    parser = argparse.ArgumentParser(description="The A/B scorecard.")
    parser.add_argument("--tier", choices=sorted(TIERS))
    parser.add_argument(
        "--expect", action="append", default=[], metavar="MODEL",
        help="a gating model that should have run; one with no log reads as no verdict, never a pass",
    )
    parser.add_argument("logs", nargs="*", type=Path, help="log directories or files")
    args = parser.parse_args()
    try:
        print(scorecard(logs(args.logs, args.tier), args.tier, args.expect))
    except ValueError as e:
        sys.exit(str(e))


HOOKED = [
    "",
    "What CodeGraph's prompt hook injected, medians per run (tokens are bytes / 4, an estimate);"
    " tier is how many runs reached each tier at most:",
    "",
    "| model | arm | hook runs | tier | bytes | tokens added (est.) |",
    "|---|---|---|---|---|---|",
]


def hook_cells(runs):
    """The hook table's cells for one arm's runs."""
    tiers = Counter(x.hook_tier or "none" for x in runs)
    order = [t for t in ("high", "medium", "none") if t in tiers] + sorted(set(tiers) - {"high", "medium", "none"})
    return " | ".join([
        f"{median(x.hook_runs for x in runs):g}",
        ", ".join(f"{t} {tiers[t]}" for t in order),
        f"{median(x.hook_bytes or 0 for x in runs):,.0f}",
        f"{median(x.hook_bytes or 0 for x in runs) / 4:,.0f}",
    ])


DISPLACED = [
    "",
    "Calls that read or search files, median per run (does the tool displace them?):",
    "",
    "| model | arm | Read | Grep | Glob | Bash |",
    "|---|---|---|---|---|---|",
]


def displacement_cells(runs):
    """The displacement table's cells for one arm's runs."""
    return " | ".join(f"{median(x.displaced[name] for x in runs):g}" for name in ("Read", "Grep", "Glob", "Bash"))
