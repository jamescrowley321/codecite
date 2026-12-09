"""The describe benchmark's name check: a query must not name what it asks for."""

import subprocess
import textwrap

from codecite_evals import describe


def test_a_query_naming_a_function_in_its_file_leaks():
    files = {"src/pkce.py": "def verify_code_challenge(verifier, challenge): ..."}
    assert describe.leaks("where is verify_code_challenge checked?", files) == ["verify_code_challenge"]


def test_consecutive_words_that_join_into_a_compound_identifier_leak():
    # Changed by the ruling: `challenge` alone no longer leaks from verify_code_challenge.
    files = {"src/pkce.py": "def verify_code_challenge(): ..."}
    assert describe.leaks("which code checks the challenge?", files) == []
    assert describe.leaks("which code does verify code challenge?", files) == ["verify code challenge"]
    assert describe.leaks("which code does verify-code-challenge?", files) == ["verify code challenge"]


def test_plain_english_and_short_words_do_not_leak():
    # Changed by round 3: a join leaks whenever it is in the vocabulary, so the
    # file here no longer holds `get_the_value`.
    files = {"src/a.py": "def get_value(): pass"}
    assert describe.leaks("where do we get the value from the user?", files) == []


def test_directory_names_are_free_but_a_file_stem_leaks():
    # Changed by the ruling: a directory name no longer leaks; the file's own stem does.
    assert describe.leaks("what does the middleware do?", {"src/middleware/auth.py": ""}) == []
    assert describe.leaks("what does the middleware do?", {"src/middleware.py": ""}) == ["middleware"]
    assert describe.leaks("where is the jwks cache?", {"src/jwks_cache.py": ""}) == ["jwks cache"]
    assert describe.leaks("where is the gate decided?", {"scripts/gate.cjs": ""}) == ["gate"]


def test_camel_case_joins():
    # Changed by the ruling: `tokenizer` alone is a part of NewTokenizer and is free.
    assert describe.leaks("how is the tokenizer built?", {"a.go": "func NewTokenizer() {}"}) == []
    assert describe.leaks("how is a new tokenizer built?", {"a.go": "func NewTokenizer() {}"}) == ["new tokenizer"]
    assert describe.leaks("what does refresh token do?", {"a.rs": "struct RefreshToken;"}) == ["refresh token"]
    assert describe.leaks("what does refresh token do?", {"a.py": "def refresh_token(): ..."}) == ["refresh token"]


def git(cwd, *args):
    return subprocess.run(["git", *args], cwd=cwd, check=True, capture_output=True, text=True).stdout.strip()


def test_check_lists_leaking_queries(tmp_path, capsys):
    history = tmp_path / "history" / "r"
    history.mkdir(parents=True)
    clone = tmp_path / "clones" / "r"
    clone.mkdir(parents=True)
    git(clone, "init", "-q")
    (clone / "pkce.py").write_text("def verify_code_challenge(): ...\n")
    git(clone, "add", ".")
    git(clone, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "x")
    commit = git(clone, "rev-parse", "HEAD")
    (history / "manifest.toml").write_text(f'name = "history-r"\n\n[[source]]\nkind = "git"\nname = "r"\ncommit = "{commit}"\n')
    describe_dir = tmp_path / "describe" / "r"
    describe_dir.mkdir(parents=True)
    (describe_dir / "queries.toml").write_text(
        textwrap.dedent(
            """\
            corpus = "history-r"

            [[query]]
            id = "ok"
            class = "describe"
            text = "what proves the client holds the secret it started with?"
            answers = ["pkce.py"]

            [[query]]
            id = "bad"
            class = "describe"
            text = "where is verify code challenge done?"
            answers = ["pkce.py"]
            """
        )
    )
    status = describe.main(["check", str(tmp_path / "clones")], describe_root=tmp_path / "describe", history_root=tmp_path / "history")
    out = capsys.readouterr().out
    assert status == 1
    assert "r bad: verify code challenge" in out
    assert "r ok" not in out


def test_check_fails_on_a_missing_answer_file_or_clone(tmp_path, capsys):
    history = tmp_path / "history" / "r"
    history.mkdir(parents=True)
    clone = tmp_path / "clones" / "r"
    clone.mkdir(parents=True)
    git(clone, "init", "-q")
    (clone / "a.py").write_text("x = 1\n")
    git(clone, "add", ".")
    git(clone, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "x")
    commit = git(clone, "rev-parse", "HEAD")
    (history / "manifest.toml").write_text(f'name = "history-r"\n\n[[source]]\nkind = "git"\nname = "r"\ncommit = "{commit}"\n')
    describe_dir = tmp_path / "describe" / "r"
    describe_dir.mkdir(parents=True)
    (describe_dir / "queries.toml").write_text(
        'corpus = "history-r"\n\n[[query]]\nid = "typo"\nclass = "describe"\ntext = "something"\nanswers = ["a.py", "nope.py"]\n'
    )
    status = describe.main(["check", str(tmp_path / "clones")], describe_root=tmp_path / "describe", history_root=tmp_path / "history")
    out = capsys.readouterr().out
    assert status == 1
    assert "r typo: missing answer nope.py" in out
    assert "a.py" not in out
    (clone.parent / "r").rename(tmp_path / "gone")
    status = describe.main(["check", str(tmp_path / "clones")], describe_root=tmp_path / "describe", history_root=tmp_path / "history")
    out = capsys.readouterr().out
    assert status == 1
    assert "r typo: missing clone" in out


def test_function_words_found_in_a_file_do_not_leak():
    files = {"src/a.rs": "// what does it do with each of them, into the whole\nfn run() {}"}
    assert describe.leaks("what does it do with each of them, into the whole?", files) == []


def test_a_word_only_in_a_comment_or_prose_does_not_leak():
    files = {"src/a.rs": "// the scheduler retries failed deliveries\nfn run_job() {}\n"}
    assert describe.leaks("how does the scheduler handle retries of failed deliveries?", files) == []


def test_a_single_word_name_after_a_definition_keyword_leaks():
    assert describe.leaks("which code does the throttle?", {"a.rs": "fn throttle() {}"}) == ["throttle"]
    assert describe.leaks("which code does the throttle?", {"a.py": "def throttle():\n    pass"}) == ["throttle"]
    assert describe.leaks("which code does the throttle?", {"a.go": "func (c *cache) throttle() {}"}) == ["throttle"]
    assert describe.leaks("which type is a widget?", {"a.ts": "interface Widget {}"}) == ["widget"]


def test_a_single_word_variable_that_is_not_a_definition_name_does_not_leak():
    assert describe.leaks("where is the throttle used?", {"a.py": "x = throttle\nprint(throttle)"}) == []


def test_a_definition_keyword_inside_a_comment_does_not_make_a_name():
    assert describe.leaks("how does the scheduler work?", {"a.rs": "// a function scheduler of sorts\nfn go() {}"}) == []


def test_a_compound_identifier_named_in_a_comment_leaks_as_a_whole():
    files = {"a.rs": "// see retry_policy\nfn go() {}"}
    assert describe.leaks("what handles the retry", files) == []
    assert describe.leaks("what handles the retry policy", files) == ["retry policy"]


def test_generic_impl_and_go_grouped_declarations_name_their_definitions():
    assert describe.leaks("what is the throttle?", {"a.rs": "impl<T> Throttle<T> {}"}) == ["throttle"]
    go = "type (\n\tThrottle struct{}\n\tbucket int\n)\nconst (\n\tLimiter = 1\n)\n"
    assert describe.leaks("what is the throttle?", {"a.go": go}) == ["throttle"]
    assert describe.leaks("what is the limiter?", {"a.go": go}) == ["limiter"]
    assert describe.leaks("what is the paperwork?", {"a.go": go}) == []


def test_short_file_stems_leak_at_any_length():
    assert describe.leaks("How is SSO configured?", {"internal/resources/sso.go": ""}) == ["sso"]
    assert describe.leaks("what does the JWT do?", {"go/pkg/jwt/jwt.go": ""}) == ["jwt"]
    assert describe.leaks("what is the key for?", {"go/pkg/dpop/key.go": ""}) == ["key"]


def test_joins_of_short_or_common_words_leak_when_the_joined_form_is_in_the_files():
    assert describe.leaks("how is an api key made?", {"a.ts": "const apiKey = 1;"}) == ["api key"]
    assert describe.leaks("where is the user name?", {"a.py": "user_name = 1"}) == ["user name"]
    assert describe.leaks("which SHA-256 is used?", {"a.py": "def sha256(): ..."}) == ["sha 256"]
    assert describe.leaks("what is the api for?", {"a.ts": "const apiKey = 1;"}) == []
