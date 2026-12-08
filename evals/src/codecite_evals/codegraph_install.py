"""The adoption arms' CodeGraph, as its own installer sets it up.

`codegraph-install` runs `codegraph install --yes` in the sandbox at sample
time, and keeps whatever it writes: the MCP entry in ~/.claude.json, the
auto-allow rule and the UserPromptSubmit hook in ~/.claude/settings.json, and
its block in ~/.claude/CLAUDE.md. `codegraph-nohook` is the same with
CodeGraph's own kill switch for that hook set. The harness writes no MCP
config for either, and Claude Code runs without --strict-mcp-config so it
reads the installer's. `codecite-directive` is codecite with a CodeGraph-style
block in the same user-level CLAUDE.md (evals/agents-md/codecite-directive.md).
"""

import json

from codecite_evals import config

CONDITIONS = ("codegraph-install", "codegraph-nohook")
DIRECTIVE_CONDITION = "codecite-directive"
DIRECTIVE = config.EVALS_DIR / "agents-md" / "codecite-directive.md"
DIRECTIVE_CLAUDE_MD = "/root/.claude/CLAUDE.md"
# What the codegraph arms run with, so nothing reaches out: the image has no
# route but the Anthropic proxy, and these keep the CLI from trying.
ENV = {"CODEGRAPH_TELEMETRY": "0", "CODEGRAPH_NO_UPDATE_CHECK": "1"}
NO_HOOK_ENV = {"CODEGRAPH_NO_PROMPT_HOOK": "1"}


def install_commands() -> list[str]:
    """Shell commands that run CodeGraph's installer for Claude Code, globally."""
    return ["HOME=/root /opt/codegraph/bin/codegraph install --yes --target=claude --location=global"]


# A shim on PATH ahead of the real binary, for the codegraph arms. The
# installer's hook runs `codegraph prompt-hook` and its MCP entry runs
# `codegraph`, both from PATH, so both reach it. It changes nothing the agent
# or Claude Code sees; it only keeps a line per hook run.
REAL = "/opt/codegraph/bin/codegraph"
SHIM_PATH = "/opt/codegraph-shim/codegraph"
HOOK_LOG = "/tmp/codegraph-hook.jsonl"
TIERS = (("high", b"Structural context from CodeGraph"), ("medium", b"CodeGraph found indexed symbols"))

# Any subcommand but prompt-hook is exec'd, so stdio, signals and the exit
# status are the real binary's (the MCP server runs this way). prompt-hook
# gets the same stdin, and its stdout and exit status come back unchanged;
# logging never fails the hook.
SHIM = """#!/usr/bin/python3 -I
import json
import os
import subprocess
import sys

REAL = @REAL@
LOG = @LOG@
TIERS = @TIERS@

if sys.argv[1:2] != ["prompt-hook"]:
    os.execv(REAL, [REAL, *sys.argv[1:]])
res = subprocess.run([REAL, *sys.argv[1:]], stdout=subprocess.PIPE)
sys.stdout.buffer.write(res.stdout)
sys.stdout.buffer.flush()
try:
    tier = next((t for t, marker in TIERS if marker.encode("latin-1") in res.stdout), "none")
    with open(LOG, "a") as f:
        f.write(json.dumps({"bytes": len(res.stdout), "tier": tier}) + "\\n")
except Exception:
    pass
sys.exit(res.returncode)
"""


def shim(real: str = REAL, log: str = HOOK_LOG) -> str:
    """The shim's source, for `real` and `log`."""
    markers = [(tier, marker.decode()) for tier, marker in TIERS]
    return (
        SHIM.replace("@REAL@", json.dumps(real)).replace("@LOG@", json.dumps(log)).replace("@TIERS@", json.dumps(markers))
    )


RANK = {"none": 0, "medium": 1, "high": 2}


def measures(log: str) -> dict:
    """The hook runs, the highest tier any reached and the bytes injected, from
    the shim's log. A line it can't read is skipped."""
    runs = size = 0
    tier = "none"
    for line in log.splitlines():
        try:
            entry = json.loads(line)
        except ValueError:
            continue
        n = entry.get("bytes") if isinstance(entry, dict) else None
        t = entry.get("tier") if isinstance(entry, dict) else None
        if not isinstance(n, int) or isinstance(n, bool) or t not in RANK:
            continue
        runs += 1
        size += n
        tier = max(tier, t, key=RANK.get)
    return {"codegraph_hook_runs": runs, "codegraph_hook_tier": tier, "codegraph_hook_bytes": size}
