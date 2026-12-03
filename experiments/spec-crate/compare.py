# /// script
# requires-python = ">=3.11"
# dependencies = ["click>=8.1"]
# ///
"""The spec corpora index and cite exactly as before the move (#191).

Indexes `corpora/identity.toml` and a small guidance fixture with two
codecite binaries, each into its own data directory and each with its own
checkout's manifest (the base refuses the `adapter` key), then compares
every stored chunk and the `--json` output of fixed `read`, `cite`,
`cite check`, `requirements`, `diff` and `context` calls.

    uv run experiments/spec-crate/compare.py index --side base \\
        --bin /var/tmp/spec-crate/base-target/release/codecite \\
        --checkout /var/tmp/spec-crate/base --work /var/tmp/spec-crate/run
    uv run experiments/spec-crate/compare.py index --side branch ...
    uv run experiments/spec-crate/compare.py dump --side base ...
    uv run experiments/spec-crate/compare.py diff --work /var/tmp/spec-crate/run \\
        --out experiments/spec-crate/results
"""

from __future__ import annotations

import json
import re
import os
import shutil
import sqlite3
import subprocess
from pathlib import Path

import click

CHUNKS = """
SELECT d.path, c.kind, c.number, c.anchor, c.title, c.start_line, c.end_line,
       c.strength, c.text
FROM chunk c JOIN document d ON d.id = c.document_id
ORDER BY 1, 2, 3, 6
"""

# (label, corpus, argv after the corpus). Written forms, aliases, a step, a
# spec URL, a superseded version, a topic, a version diff and a guidance rule.
CALLS = [
    ("read-rfc-written", "identity", ["read", "{c}", "RFC 9449 §4.3", "--json"]),
    ("read-alias-step", "identity", ["read", "{c}", "OIDC Core §3.1.3.7 step 13", "--json"]),
    ("read-spec-url", "identity",
     ["read", "{c}", "https://www.rfc-editor.org/rfc/rfc6749.html#section-4.1", "--json"]),
    ("cite-alias", "identity", ["cite", "{c}", "Back-Channel Logout §2.4", "--json"]),
    ("cite-superseded", "identity",
     ["cite", "{c}", "openid-connect-backchannel-1_0@sha256:02343424f9e5#section-2.4", "--json"]),
    ("cite-check-file", "identity", ["cite", "check", "{c}", "{notes}", "--json"]),
    ("requirements-citation", "identity", ["requirements", "{c}", "RFC 6749 §3.2.1", "--json"]),
    ("requirements-topic", "identity",
     ["requirements", "{c}", "--topic", "logout token validation",
      "--document", "Back-Channel Logout", "--json"]),
    ("diff-backchannel", "identity", ["diff", "{c}", "Back-Channel Logout", "--json"]),
    ("context-guidance", "rules", ["context", "{c}", "{repo}/src/app.py", "--json"]),
    ("read-guidance-rule", "rules", ["read", "{c}", "House Rules §1", "--json"]),
]

NOTES = """# Notes

Validate the logout token as [Back-Channel Logout 1.0 §2.4](https://openid.net/specs/openid-connect-backchannel-1_0.html#Validation) says.
The token endpoint authenticates clients (RFC 6749 §3.2.1, OIDC Core §9).
An older pin: openid-connect-backchannel-1_0@sha256:02343424f9e5#section-2.4.
A missing one: RFC 6749 §99.
"""

RULES = """# House rules

## 1. Use httpx for HTTP

<!-- codecite-scope
languages = ["python"]
-->

Code MUST use `httpx`, not `requests`, for outbound HTTP.

## 2. Log with structlog

Services SHOULD log through `structlog`.
"""

# The one field that differs by when each side indexed.
INDEXED_AT = re.compile(r'(\\?"indexed_at\\?":\\?")[0-9TZ:-]+')

APP = "import requests\n\nrequests.get('https://example.com')\n"


def run(argv: list[str], env: dict[str, str], cwd: Path) -> subprocess.CompletedProcess:
    return subprocess.run(argv, env=env, cwd=cwd, capture_output=True, text=True)


def git(repo: Path, *args: str) -> None:
    subprocess.run(["git", "-C", str(repo), *args], check=True, capture_output=True)


def fixtures(work: Path) -> tuple[Path, Path, Path]:
    """The guidance fixture (a git repo and its manifest) and the notes file,
    shared by both sides so their bytes are the same."""
    fx = work / "fixtures"
    repo = fx / "app"
    if not repo.exists():
        (repo / "src").mkdir(parents=True)
        (repo / "src" / "app.py").write_text(APP)
        git(repo, "init", "-q")
        git(repo, "add", ".")
        git(repo, "-c", "user.name=f", "-c", "user.email=f@example.com",
            "commit", "-q", "-m", "fixture")
        (fx / "rules.md").write_text(RULES)
        (fx / "notes.md").write_text(NOTES)
        (fx / "rules.toml").write_text(
            'name = "rules"\n\n'
            f'[[source]]\nkind = "local"\npath = "{repo}"\nuse = "adapt"\n\n'
            '[[source]]\nkind = "guidance"\nname = "house-rules"\n'
            f'path = "{fx / "rules.md"}"\nuse = "quote"\naliases = ["House Rules"]\n'
        )
    return repo, fx / "rules.toml", fx / "notes.md"


def side_env(work: Path, side: str) -> dict[str, str]:
    env = dict(os.environ)
    env["XDG_DATA_HOME"] = str(work / side / "data")
    return env


@click.group()
def cli() -> None:
    pass


@cli.command()
@click.option("--side", required=True)
@click.option("--bin", "binary", required=True, type=click.Path(exists=True))
@click.option("--checkout", required=True, type=click.Path(exists=True, path_type=Path))
@click.option("--work", required=True, type=click.Path(path_type=Path))
def index(side: str, binary: str, checkout: Path, work: Path) -> None:
    """Index identity and the guidance fixture with one binary."""
    _, rules, _ = fixtures(work)
    env = side_env(work, side)
    shutil.rmtree(work / side, ignore_errors=True)
    for corpus, manifest in [("identity", checkout / "corpora/identity.toml"), ("rules", rules)]:
        p = run([binary, "index", corpus, "--manifest", str(manifest)], env, checkout)
        click.echo(f"{side} {corpus}: exit {p.returncode}\n{p.stderr[-2000:]}")
        if p.returncode:
            raise SystemExit(1)


@cli.command()
@click.option("--side", required=True)
@click.option("--bin", "binary", required=True, type=click.Path(exists=True))
@click.option("--checkout", required=True, type=click.Path(exists=True, path_type=Path))
@click.option("--work", required=True, type=click.Path(path_type=Path))
def dump(side: str, binary: str, checkout: Path, work: Path) -> None:
    """Dump the chunks and the fixed calls' output of one side."""
    repo, _, notes = fixtures(work)
    env = side_env(work, side)
    out = work / side / "out"
    out.mkdir(parents=True, exist_ok=True)
    for corpus in ["identity", "rules"]:
        db = Path(env["XDG_DATA_HOME"]) / "codecite" / f"{corpus}.db"
        con = sqlite3.connect(f"file:{db}?mode=ro", uri=True)
        rows = con.execute(CHUNKS).fetchall()
        (out / f"chunks-{corpus}.jsonl").write_text(
            "".join(json.dumps(r, ensure_ascii=False) + "\n" for r in rows))
        click.echo(f"{side} {corpus}: {len(rows)} chunks")
    for label, corpus, argv in CALLS:
        argv = [a.format(c=corpus, notes=notes, repo=repo) for a in argv]
        p = run([binary, *argv], env, checkout)
        (out / f"{label}.json").write_text(
            json.dumps({"exit": p.returncode, "stdout": INDEXED_AT.sub(r"\1<indexed_at>", p.stdout),
                        "stderr": p.stderr},
                       ensure_ascii=False, indent=1) + "\n")
        click.echo(f"{side} {label}: exit {p.returncode}, {len(p.stdout)} bytes")


@cli.command("diff")
@click.option("--work", required=True, type=click.Path(exists=True, path_type=Path))
@click.option("--out", required=True, type=click.Path(path_type=Path))
def diff_cmd(work: Path, out: Path) -> None:
    """Compare base and branch; copy the branch outputs and a summary to --out."""
    base, branch = work / "base" / "out", work / "branch" / "out"
    out.mkdir(parents=True, exist_ok=True)
    lines, same = ["| output | base | branch | identical |", "| --- | --- | --- | --- |"], True
    for f in sorted(base.iterdir()):
        a, b = f.read_text(), (branch / f.name).read_text()
        same &= a == b
        size = (lambda t: f"{t.count(chr(10))} rows") if f.suffix == ".jsonl" else (
            lambda t: f"exit {json.loads(t)['exit']}, {len(json.loads(t)['stdout'])} B")
        lines.append(f"| {f.name} | {size(a)} | {size(b)} | {'yes' if a == b else 'NO'} |")
        if f.suffix == ".json":
            shutil.copy(branch / f.name, out / f.name)
    summary = "\n".join(lines) + f"\n\nAll identical: {'yes' if same else 'NO'}\n"
    (out / "summary.md").write_text(summary)
    click.echo(summary)
    raise SystemExit(0 if same else 1)


if __name__ == "__main__":
    cli()
