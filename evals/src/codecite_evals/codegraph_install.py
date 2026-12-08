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
