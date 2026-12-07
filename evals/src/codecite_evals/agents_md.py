"""The agents-md arm: codecite described in the task repository's own
AGENTS.md, which CLAUDE.md imports, with the binary on PATH and the MCP config
as in the codecite arm and no note in the prompt. pi reads AGENTS.md itself.
"""

import shlex

from codecite_evals import config

SECTION = config.EVALS_DIR / "agents-md" / "codecite.md"
IMPORT = "@AGENTS.md"


def stage_agents_md(repo: str) -> list[str]:
    """Shell commands that append the section to the repository's AGENTS.md
    (creating it) once, and make CLAUDE.md contain the import (creating it,
    or adding the line once). Run in order, in one shell, they can be rerun."""
    text = SECTION.read_text().strip()
    agents, claude = shlex.quote(f"{repo}/AGENTS.md"), shlex.quote(f"{repo}/CLAUDE.md")
    first_line = shlex.quote(text.splitlines()[0])  # the unique marker comment
    return [
        f"touch {agents} {claude}",
        # A file not ending in a newline gets one, then a blank line, before the section.
        f"if ! grep -qxF {first_line} {agents}; then "
        f"[ ! -s {agents} ] || {{ [ -z \"$(tail -c1 {agents})\" ] || echo >>{agents}; echo >>{agents}; }}; "
        f"printf '%s\\n' {shlex.quote(text)} >>{agents}; fi",
        f"if ! grep -qxF {shlex.quote(IMPORT)} {claude}; then "
        f"[ -z \"$(tail -c1 {claude})\" ] || echo >>{claude}; "
        f"echo {shlex.quote(IMPORT)} >>{claude}; fi",
    ]
