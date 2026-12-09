"""The changed-tree engine: applying and checking a recorded set of changes."""

import os
import subprocess
import sys

import pytest

from codecite_evals import changed_tree as ct


def write(root, files):
    for path, text in files.items():
        p = root / path
        p.parent.mkdir(parents=True, exist_ok=True)
        p.write_bytes(text if isinstance(text, bytes) else text.encode())


def snapshot(root):
    return {
        str(p.relative_to(root)): (os.readlink(p) if p.is_symlink() else p.read_bytes())
        for p in sorted(root.rglob("*"))
        if p.is_symlink() or p.is_file()
    }


BASE = {
    "net/ipv4/tcp.c": "/* tcp_v4_connect: open */\nint tcp_v4_connect(void)\n{\n\treturn 0;\n}\n",
    "include/net/tcp.h": "int tcp_v4_connect(void);\n#define TCP_SYN_RETRIES\t 6\t/* resend 6 times */\n",
    "net/Kconfig": "help\n  calls tcp_v4_connect\n",
    "Documentation/x.rst": "See tcp_v4_connect().\n",
}


def rename(**kw):
    return {"id": "r", "kind": "rename", "questions": ["q"], "old": "tcp_v4_connect", "new": "tcp_v4_open_active", **kw}


def test_rename_reaches_every_file_and_comment(tmp_path):
    write(tmp_path, BASE)
    ct.apply([rename()], tmp_path)
    for path in BASE:
        text = (tmp_path / path).read_text()
        assert "tcp_v4_connect" not in text and "tcp_v4_open_active" in text, path


def test_rename_leaves_longer_words_unless_listed(tmp_path):
    write(tmp_path, {"a.c": "tcp_v4_connect tcp_v4_connect_init\n"})
    ct.apply([rename()], tmp_path)
    assert (tmp_path / "a.c").read_text() == "tcp_v4_open_active tcp_v4_connect_init\n"
    write(tmp_path, {"a.c": "tcp_v4_connect tcp_v4_connect_init\n"})
    ct.apply([rename(also=[{"old": "tcp_v4_connect_init", "new": "tcp_v4_open_active_init"}])], tmp_path)
    assert (tmp_path / "a.c").read_text() == "tcp_v4_open_active tcp_v4_open_active_init\n"


def test_rename_refuses_a_new_name_already_in_the_tree(tmp_path):
    write(tmp_path, {**BASE, "z.c": "int tcp_v4_open_active;\n"})
    before = snapshot(tmp_path)
    with pytest.raises(ct.ChangeError, match="^r: "):
        ct.apply([rename()], tmp_path)
    assert snapshot(tmp_path) == before


def test_rename_renames_paths(tmp_path):
    write(tmp_path, {"lib/tcp_v4_connect.c": "x\n", "lib/Makefile": "obj-y += tcp_v4_connect.o\n"})
    ct.apply([rename()], tmp_path)
    assert (tmp_path / "lib/tcp_v4_open_active.c").is_file()
    assert (tmp_path / "lib/Makefile").read_text() == "obj-y += tcp_v4_open_active.o\n"
    assert ct.check([rename()], tmp_path) == []


def value(**kw):
    return {
        "id": "v", "kind": "value", "questions": ["q"], "name": "TCP_SYN_RETRIES", "old": "6", "new": "5",
        "edits": [{"path": "include/net/tcp.h", "find": "#define TCP_SYN_RETRIES\t 6\t/* resend 6 times */",
                   "replace": "#define TCP_SYN_RETRIES\t 5\t/* resend 5 times */"}],
        **kw,
    }


@pytest.mark.parametrize("text", ["", "#define TCP_SYN_RETRIES\t 6\t/* resend 6 times */\n" * 2])
def test_edit_anchor_must_match_count(tmp_path, text):
    write(tmp_path, {"include/net/tcp.h": text, "a.c": "tcp_v4_connect\n"})
    with pytest.raises(ct.ChangeError, match="^v: "):
        ct.apply([rename(), value()], tmp_path)
    # The change before it stands; the one that can't apply wrote nothing.
    assert (tmp_path / "a.c").read_text() == "tcp_v4_open_active\n"
    assert (tmp_path / "include/net/tcp.h").read_text() == text


def test_edit_count_allows_several(tmp_path):
    write(tmp_path, {"e.c": "return -EINVAL;\nreturn -EINVAL;\n"})
    change = {"id": "e", "kind": "errno", "questions": ["q"], "old": "EINVAL", "new": "EOPNOTSUPP",
              "edits": [{"path": "e.c", "find": "return -EINVAL;", "replace": "return -EOPNOTSUPP;", "count": 2}]}
    ct.apply([change], tmp_path)
    assert (tmp_path / "e.c").read_text() == "return -EOPNOTSUPP;\nreturn -EOPNOTSUPP;\n"
    assert ct.check([change], tmp_path) == []


MOVE = {"id": "m", "kind": "move", "questions": ["q"], "path": "a/b.c", "begin": "/* x_fn: does x */",
        "end": "}", "to": "a/c.c", "after": "#include \"b.h\"\n",
        "edits": [{"path": "a/Makefile", "find": "obj-y += b.o", "replace": "obj-y += b.o c.o"}]}


def test_move_cuts_and_inserts(tmp_path):
    write(tmp_path, {
        "a/b.c": "int a;\n/* x_fn: does x */\nint x_fn(void)\n{\n\treturn 1;\n}\nint b;\n",
        "a/c.c": "#include \"b.h\"\nint c;\n",
        "a/Makefile": "obj-y += b.o\n",
    })
    ct.apply([MOVE], tmp_path)
    assert (tmp_path / "a/b.c").read_text() == "int a;\nint b;\n"
    assert (tmp_path / "a/c.c").read_text() == "#include \"b.h\"\n/* x_fn: does x */\nint x_fn(void)\n{\n\treturn 1;\n}\nint c;\n"
    assert (tmp_path / "a/Makefile").read_text() == "obj-y += b.o c.o\n"
    assert ct.check([MOVE], tmp_path) == []


TWIN = {"id": "t", "kind": "twin", "questions": ["q"], "path": "k.c", "begin": "static int y(int n)", "end": "}",
        "rename": {"old": "y", "new": "y_locked"}, "edits": [{"find": "return n;", "replace": "return n + 1;"}]}


def test_twin_copies_renames_and_edits(tmp_path):
    write(tmp_path, {"k.c": "static int y(int n)\n{\n\treturn n;\n}\nint z = 1;\n"})
    ct.apply([TWIN], tmp_path)
    assert (tmp_path / "k.c").read_text() == (
        "static int y(int n)\n{\n\treturn n;\n}\n\nstatic int y_locked(int n)\n{\n\treturn n + 1;\n}\nint z = 1;\n"
    )
    assert ct.check([TWIN], tmp_path) == []


def test_check_passes_a_sound_tree(tmp_path):
    write(tmp_path, BASE)
    ct.apply([rename(), value()], tmp_path)
    assert ct.check([rename(), value()], tmp_path) == []


def test_check_fails_on_a_leftover_substring(tmp_path):
    write(tmp_path, {"a.c": "tcp_v4_connect tcp_v4_connect_init\n"})
    ct.apply([rename()], tmp_path)
    failures = ct.check([rename()], tmp_path)
    assert len(failures) == 1 and failures[0].startswith("r: ") and "tcp_v4_connect" in failures[0] and "a.c" in failures[0]


def test_check_fails_on_an_old_name_in_a_path(tmp_path):
    write(tmp_path, {"tcp_v4_connect_x/a.c": "y\n"})
    failures = ct.check([rename()], tmp_path)
    assert len(failures) == 1 and "tcp_v4_connect_x" in failures[0]


def test_check_fails_when_a_value_comment_states_the_old_value(tmp_path):
    write(tmp_path, {**BASE, "Documentation/n.rst": "TCP_SYN_RETRIES defaults to 6.\n"})
    ct.apply([value()], tmp_path)
    failures = ct.check([value()], tmp_path)
    assert len(failures) == 1 and "Documentation/n.rst" in failures[0]


def test_check_fails_when_an_edit_is_missing(tmp_path):
    write(tmp_path, BASE)
    failures = ct.check([value()], tmp_path)
    assert failures and failures[0].startswith("v: ")


def test_rename_reaches_a_latin1_file(tmp_path):
    write(tmp_path, {"drivers/old.c": "/* Copyright J\xf6rg */ tcp_v4_connect\n".encode("latin-1")})
    ct.apply([rename()], tmp_path)
    assert (tmp_path / "drivers/old.c").read_bytes() == "/* Copyright J\xf6rg */ tcp_v4_open_active\n".encode("latin-1")


def test_binary_files_are_left_alone(tmp_path):
    write(tmp_path, {"fw.bin": b"\0tcp_v4_connect\0"})
    ct.apply([rename()], tmp_path)
    assert (tmp_path / "fw.bin").read_bytes() == b"\0tcp_v4_connect\0"


def test_symlinks_are_left_alone(tmp_path):
    write(tmp_path, {"a.c": "tcp_v4_connect\n"})
    os.symlink("a.c", tmp_path / "link.c")
    ct.apply([rename()], tmp_path)
    assert os.readlink(tmp_path / "link.c") == "a.c" and (tmp_path / "link.c").is_symlink()
    assert (tmp_path / "a.c").read_text() == "tcp_v4_open_active\n"


def test_apply_is_deterministic(tmp_path):
    a, b = tmp_path / "a", tmp_path / "b"
    for root in (a, b):
        write(root, BASE)
        ct.apply([rename(), value()], root)
    assert snapshot(a) == snapshot(b)


@pytest.mark.parametrize(
    "change,problem",
    [
        ({"id": "x", "kind": "paint", "questions": ["q"]}, "unknown kind"),
        ({"id": "x", "kind": "rename", "questions": ["q"], "old": "a"}, "new"),
        ({"kind": "rename", "questions": ["q"], "old": "a", "new": "b"}, "id"),
    ],
)
def test_validate(change, problem):
    with pytest.raises(ct.ChangeError, match=problem):
        ct.validate([change])


def test_validate_refuses_duplicate_ids():
    with pytest.raises(ct.ChangeError, match="duplicate"):
        ct.validate([rename(), rename()])


def test_cli(tmp_path):
    write(tmp_path / "tree", BASE)
    (tmp_path / "changes.toml").write_text(
        '[[change]]\nid = "r"\nkind = "rename"\nquestions = ["q"]\nold = "tcp_v4_connect"\nnew = "tcp_v4_open_active"\n'
    )
    script = ct.__file__
    run = lambda cmd: subprocess.run([sys.executable, "-I", script, cmd, str(tmp_path / "changes.toml"), str(tmp_path / "tree")], capture_output=True, text=True)
    assert run("check").returncode == 1
    assert run("apply").returncode == 0
    out = run("check")
    assert out.returncode == 0, out.stderr


def test_twin_edits_elsewhere_declare_and_call_it(tmp_path):
    write(tmp_path, {"k.c": "static int y(int n)\n{\n\treturn n;\n}\n", "k.h": "int y(int n);\n", "u.c": "y(1, NOWARN);\n"})
    twin = {**TWIN, "elsewhere": [
        {"path": "k.h", "find": "int y(int n);\n", "replace": "int y(int n);\nint y_locked(int n);\n"},
        {"path": "u.c", "find": "y(1, NOWARN)", "replace": "y_locked(1)"},
    ]}
    ct.apply([twin], tmp_path)
    assert (tmp_path / "k.h").read_text() == "int y(int n);\nint y_locked(int n);\n"
    assert (tmp_path / "u.c").read_text() == "y_locked(1);\n"
    assert ct.check([twin], tmp_path) == []


def test_check_fails_when_a_twin_edit_elsewhere_is_missing(tmp_path):
    write(tmp_path, {"k.c": "static int y(int n)\n{\n\treturn n;\n}\n\nstatic int y_locked(int n)\n{\n\treturn n + 1;\n}\n", "k.h": "int y(int n);\n"})
    twin = {**TWIN, "elsewhere": [{"path": "k.h", "find": "int y(int n);\n", "replace": "int y(int n);\nint y_locked(int n);\n"}]}
    failures = ct.check([twin], tmp_path)
    assert failures and "k.h" in failures[0]


MODULE = {
    "fs/notify/fsnotify.c": "#include <linux/fsnotify.h>\nint fsnotify(int x) { return __fsnotify_parent(x); }\n",
    "include/linux/fsnotify.h": "int fsnotify(int x);\n#define FSNOTIFY_EVENT 1\n",
    "fs/Makefile": "obj-$(CONFIG_FSNOTIFY) += notify/\n",
    "fs/Kconfig": 'source "fs/notify/Kconfig"\n',
    "fs/notify/Kconfig": "config FSNOTIFY\n",
    "mm/x.c": "/* see fs/notify/fsnotify.c */\n",
}


def module(**kw):
    return {
        "id": "m", "kind": "rename", "questions": ["q"], "substring": True,
        "old": "fsnotify", "new": "fsevent", "also": [{"old": "FSNOTIFY", "new": "FSEVENT"}, {"old": "fs/notify/", "new": "fs/events/"}],
        "paths": [{"from": "fs/notify", "to": "fs/events"}],
        "edits": [{"path": "fs/Makefile", "find": "+= notify/", "replace": "+= events/"}],
        **kw,
    }


def test_substring_rename_moves_a_module(tmp_path):
    write(tmp_path, MODULE)
    ct.apply([module()], tmp_path)
    assert not (tmp_path / "fs/notify").exists()
    assert (tmp_path / "fs/events/fsevent.c").read_text() == "#include <linux/fsevent.h>\nint fsevent(int x) { return __fsevent_parent(x); }\n"
    assert (tmp_path / "include/linux/fsevent.h").read_text() == "int fsevent(int x);\n#define FSEVENT_EVENT 1\n"
    assert (tmp_path / "fs/Makefile").read_text() == "obj-$(CONFIG_FSEVENT) += events/\n"
    assert (tmp_path / "fs/Kconfig").read_text() == 'source "fs/events/Kconfig"\n'
    assert (tmp_path / "mm/x.c").read_text() == "/* see fs/events/fsevent.c */\n"
    assert ct.check([module()], tmp_path) == []


def test_stale_traces_are_put_back_and_exempt_from_check(tmp_path):
    write(tmp_path, MODULE)
    change = module(stale=[{"path": "mm/x.c", "find": "fs/events/fsevent.c", "replace": "fs/notify/fsnotify.c"}])
    ct.apply([change], tmp_path)
    assert (tmp_path / "mm/x.c").read_text() == "/* see fs/notify/fsnotify.c */\n"
    assert ct.check([change], tmp_path) == []
    (tmp_path / "mm/y.c").write_text("fsnotify(1);\n")
    assert ct.check([change], tmp_path) == ["m: `fsnotify` is still in mm/y.c"]


def test_check_fails_when_a_stale_trace_is_missing(tmp_path):
    write(tmp_path, {"a.c": "/* x */\n"})
    change = {"id": "v", "kind": "remove", "questions": ["q"], "edits": [], "stale": [{"path": "a.c", "find": "y", "replace": "/* old */"}]}
    assert ct.check([change], tmp_path) == ["v: a.c lacks the stale trace `/* old */`"]


def test_move_into_a_new_file(tmp_path):
    write(tmp_path, {"fs/namei.c": "int a(void)\n{\n}\n\nint b(void)\n{\n}\n"})
    change = {"id": "s", "kind": "move", "questions": ["q"], "path": "fs/namei.c", "begin": "int b(void)", "end": "}",
              "to": "fs/dirops.c", "create": "// dirops\n", "after": "// dirops\n"}
    ct.apply([change], tmp_path)
    assert (tmp_path / "fs/dirops.c").read_text() == "// dirops\nint b(void)\n{\n}\n"
    assert (tmp_path / "fs/namei.c").read_text() == "int a(void)\n{\n}\n\n"
    assert ct.check([change], tmp_path) == []


def test_move_block_with_multiline_begin_and_end(tmp_path):
    write(tmp_path, {"n.c": "int a;\n/**\n * b - doc\n */\nint b(void)\n{\n}\n\nint c(void)\n{\n}\nint d;\n", "o.c": "// o\n"})
    change = {"id": "s", "kind": "move", "questions": ["q"], "path": "n.c", "begin": "/**\n * b - doc",
              "end": "int c(void)\n{\n}", "to": "o.c", "after": "// o\n"}
    ct.apply([change], tmp_path)
    assert (tmp_path / "n.c").read_text() == "int a;\nint d;\n"
    assert (tmp_path / "o.c").read_text() == "// o\n/**\n * b - doc\n */\nint b(void)\n{\n}\n\nint c(void)\n{\n}\n"
    assert ct.check([change], tmp_path) == []
