"""The agents-md arm: codecite described in the repository's own AGENTS.md."""

import subprocess

from codecite_evals import agents_md, claude_code, config, task


def stage(repo, times=1):
    for _ in range(times):
        subprocess.run(["bash", "-c", " && ".join(agents_md.stage_agents_md(str(repo)))], check=True)


def test_the_section_is_appended_to_an_existing_agents_md_once(tmp_path):
    (tmp_path / "AGENTS.md").write_text("# Rules\n\nBe kind.\n")
    stage(tmp_path, times=2)
    text = (tmp_path / "AGENTS.md").read_text()
    assert text.startswith("# Rules\n\nBe kind.\n")
    assert text.count(agents_md.SECTION.read_text().strip()) == 1


def test_agents_md_is_created_when_absent(tmp_path):
    stage(tmp_path)
    assert (tmp_path / "AGENTS.md").read_text().strip() == agents_md.SECTION.read_text().strip()


def test_claude_md_is_created_with_the_import(tmp_path):
    stage(tmp_path)
    assert (tmp_path / "CLAUDE.md").read_text().splitlines() == ["@AGENTS.md"]


def test_an_existing_import_is_not_duplicated(tmp_path):
    (tmp_path / "CLAUDE.md").write_text("Notes.\n@AGENTS.md\n")
    stage(tmp_path, times=2)
    assert (tmp_path / "CLAUDE.md").read_text().count("@AGENTS.md") == 1


def test_the_import_is_added_to_a_claude_md_without_it(tmp_path):
    (tmp_path / "CLAUDE.md").write_text("Notes without a newline")
    stage(tmp_path, times=2)
    assert (tmp_path / "CLAUDE.md").read_text().splitlines() == ["Notes without a newline", "@AGENTS.md"]


def test_an_existing_codecite_section_does_not_stop_ours_being_appended_once(tmp_path):
    (tmp_path / "AGENTS.md").write_text("# Rules\n\n## codecite\n\nCodecite init wrote this.\n")
    stage(tmp_path, times=2)
    text = (tmp_path / "AGENTS.md").read_text()
    assert "Codecite init wrote this." in text
    assert text.count(agents_md.SECTION.read_text().strip()) == 1


def test_the_section_is_short_and_names_the_calls_in_order():
    text = agents_md.SECTION.read_text()
    assert len(text.splitlines()[1:]) < 25  # the marker comment line is not text the agent reads
    at = [text.index(f"`codecite {c} eval") for c in ("search", "def", "grep", "read")]
    assert at == sorted(at)


def test_the_prompt_has_no_codecite_note_in_the_agents_md_arm():
    d = config.task_dir("fastapi-middleware")
    assert task.note(d, "agents-md") is None
    assert task.prompt(d, "agents-md") == task.prompt(d, "baseline")


def test_the_channels_arm_set_has_five_conditions():
    assert config.ARMS["channels"] == (
        ("baseline", "baseline"),
        ("codecite", "codecite"),
        ("agents-md", "agents-md"),
        ("assist", "assist"),
        ("plugin", "plugin"),
    )


def test_claude_code_gets_the_mcp_config_in_the_agents_md_arm():
    cmd = claude_code.command("agents-md", "p", "m", 10)
    assert "--mcp-config" in cmd and claude_code.MCP in cmd


def test_pi_runs_the_agents_md_arm_like_codecite_and_reads_agents_md_itself():
    cmd = task.pi_command("agents-md", "p")
    assert cmd == task.pi_command("codecite", "p")
