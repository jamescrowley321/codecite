"""Apply a recorded set of changes to a source tree, and check the result.

    python3 -I changed_tree.py apply <changes.toml> <tree>
    python3 -I changed_tree.py check <changes.toml> <tree>

The linux-questions task (docs/superpowers/specs/2026-12-05-linux-changed-tree-design.md)
asks about a kernel changed on purpose, so an answer from memory of the real
kernel is wrong. `changes.toml` holds `[[change]]` tables, applied in order:

- `rename`: `old` becomes `new` as a whole word in every file and path, with
  each `also` pair the same way; with `substring = true`, wherever it occurs,
  so a module's prefix goes with it (`fsnotify_add_mark` becomes
  `fsevent_add_mark`). `paths` moves files or directories first, and
  `edits` runs last;
- `value`, `errno`, `remove`: exact-text `edits` (`path`, `find`, `replace`,
  `count`, default 1); a `value` names the identifier (`name`) and its `old`
  and `new` values, an `errno` its `old` and `new` error;
- `move`: the block from the line holding `begin` to the first line after it
  that is exactly `end` leaves `path` and goes after `after` in `to`, plus
  `edits`; when `to` doesn't exist, it starts as `create`;
- `twin`: that block is copied, `rename` inside the copy, `edits` applied to
  the copy (each `find` once), and the copy goes after the original;
  `elsewhere` holds ordinary edits to other files, which declare the copy
  and give it its callers, as kernel review requires.

Any change may list `stale` edits, applied after the rest of it: traces of
the original put back on purpose (an old name in a comment, an old default in
a doc), as a refactoring leaves them. `check` requires each one and exempts
it.

Every anchor of a change is checked before any file is written, so a change
that can't apply stops the run with the tree as it was before that change.
Files are read and written as bytes; symlinks and files holding a NUL byte
are left alone. `check` fails when any trace of a change's original survives.
Stdlib only, no package imports: prepare.sh runs it with the host's python3.
"""

import os
import re
import sys
import tomllib
from pathlib import Path

REQUIRED = {
    "rename": ("old", "new"),
    "value": ("name", "old", "new", "edits"),
    "errno": ("old", "new", "edits"),
    "remove": ("edits",),
    "move": ("path", "begin", "end", "to", "after"),
    "twin": ("path", "begin", "end", "rename"),
}


class ChangeError(Exception):
    pass


def validate(changes: list[dict]) -> list[dict]:
    seen = set()
    for i, c in enumerate(changes):
        if "id" not in c:
            raise ChangeError(f"change {i + 1}: no id")
        if c["id"] in seen:
            raise ChangeError(f"{c['id']}: duplicate id")
        seen.add(c["id"])
        if c.get("kind") not in REQUIRED:
            raise ChangeError(f"{c['id']}: unknown kind {c.get('kind')!r}")
        missing = [k for k in (*REQUIRED[c["kind"]], "questions") if k not in c]
        if missing:
            raise ChangeError(f"{c['id']}: missing {', '.join(missing)}")
    return changes


def load(path: Path) -> list[dict]:
    return validate(tomllib.loads(Path(path).read_text()).get("change", []))


def word(name: str) -> re.Pattern:
    return re.compile(rb"(?<![A-Za-z0-9_])" + re.escape(name.encode()) + rb"(?![A-Za-z0-9_])")


def files(tree: Path):
    """(relative path, bytes) of every text file, sorted; no symlinks, no .git."""
    for top, dirs, names in os.walk(tree):
        dirs[:] = sorted(d for d in dirs if d != ".git" and not os.path.islink(os.path.join(top, d)))
        for name in sorted(names):
            p = Path(top, name)
            if p.is_symlink() or not p.is_file():
                continue
            data = p.read_bytes()
            if b"\0" not in data:
                yield p.relative_to(tree), data


def paths(tree: Path):
    for top, dirs, names in os.walk(tree):
        dirs[:] = sorted(d for d in dirs if d != ".git")
        for name in sorted(dirs + names):
            yield Path(top, name).relative_to(tree)


def edit(cid: str, where: str, data: bytes, e: dict) -> bytes:
    find, replace, count = e["find"].encode(), e["replace"].encode(), e.get("count", 1)
    found = data.count(find)
    if found != count:
        raise ChangeError(f"{cid}: {where}: `{e['find'][:60]}` occurs {found} times, want {count}")
    return data.replace(find, replace)


def block(cid: str, where: str, data: bytes, begin: str, end: str) -> tuple[int, int]:
    """The byte span from the start of the line holding `begin` to the end of
    the first line after it that is exactly `end` (or, when `end` spans
    several lines, the end of their first occurrence)."""
    b = begin.encode()
    if data.count(b) != 1:
        raise ChangeError(f"{cid}: {where}: `{begin}` occurs {data.count(b)} times, want 1")
    start = data.rfind(b"\n", 0, data.find(b)) + 1
    if "\n" in end:
        # A block ending in several lines ends where those lines first occur.
        at = data.find(end.encode(), start)
        if at < 0:
            raise ChangeError(f"{cid}: {where}: no `{end[:40]}` after `{begin[:40]}`")
        nl = data.find(b"\n", at + len(end.encode()) - 1)
        return start, len(data) if nl < 0 else nl + 1
    pos = data.find(b"\n", start) + 1
    while pos:
        nl = data.find(b"\n", pos)
        line = data[pos:] if nl < 0 else data[pos:nl]
        if line == end.encode():
            return start, len(data) if nl < 0 else nl + 1
        if nl < 0:
            break
        pos = nl + 1
    raise ChangeError(f"{cid}: {where}: no line `{end}` after `{begin}`")


def apply(changes: list[dict], tree: Path) -> None:
    tree = Path(tree)
    for c in validate(changes):
        writes = {}
        cid = c["id"]
        if c["kind"] == "rename":
            pairs = [(c["old"], c["new"])] + [(a["old"], a["new"]) for a in c.get("also", [])]
            find = (lambda name: re.compile(re.escape(name.encode()))) if c.get("substring") else word
            news = [(new, new.encode(), find(new)) for _, new in pairs]
            for rel, data in files(tree):
                for new, raw, pat in news:
                    # The plain find first: the whole-word regex is slow over a kernel.
                    if raw in data and pat.search(data):
                        raise ChangeError(f"{cid}: `{new}` is already in {rel}")
            for m in c.get("paths", []):
                src, dest = tree / m["from"], tree / m["to"]
                if not src.exists() or dest.exists():
                    raise ChangeError(f"{cid}: can't move {m['from']} to {m['to']}")
                dest.parent.mkdir(parents=True, exist_ok=True)
                src.rename(dest)
            for old, new in pairs:
                pat, raw = find(old), old.encode()
                for rel, data in files(tree):
                    if raw in data and pat.search(data):
                        (tree / rel).write_bytes(pat.sub(new.encode(), data))
                for rel in sorted(paths(tree), key=lambda p: -len(p.parts)):
                    if pat.search(rel.name.encode()):
                        (tree / rel).rename((tree / rel).with_name(pat.sub(new.encode(), rel.name.encode()).decode()))
            for e in c.get("edits", []) + c.get("stale", []):
                (tree / e["path"]).write_bytes(edit(cid, e["path"], (tree / e["path"]).read_bytes(), e))
            continue
        if c["kind"] in ("move", "twin"):
            src = (tree / c["path"]).read_bytes()
            start, stop = block(cid, c["path"], src, c["begin"], c["end"])
            chunk = src[start:stop]
            if c["kind"] == "move":
                to = tree / c["to"]
                dest = to.read_bytes() if to.exists() or "create" not in c else c["create"].encode()
                after = c["after"].encode()
                if dest.count(after) != 1:
                    raise ChangeError(f"{cid}: {c['to']}: `{c['after'][:60]}` occurs {dest.count(after)} times, want 1")
                at = dest.find(after) + len(after)
                writes[c["path"]] = src[:start] + src[stop:]
                writes[c["to"]] = dest[:at] + chunk + dest[at:]
            else:
                copy = word(c["rename"]["old"]).sub(c["rename"]["new"].encode(), chunk)
                for e in c.get("edits", []):
                    copy = edit(cid, f"{c['path']} (copy)", copy, {**e, "count": 1})
                writes[c["path"]] = src[:stop] + b"\n" + copy + src[stop:]
            edits = c.get("elsewhere", []) if c["kind"] == "twin" else c.get("edits", [])
        else:
            edits = c["edits"]
        for e in [*edits, *c.get("stale", [])]:
            data = writes.get(e["path"])
            data = (tree / e["path"]).read_bytes() if data is None else data
            writes[e["path"]] = edit(cid, e["path"], data, e)
        for rel, data in writes.items():
            (tree / rel).parent.mkdir(parents=True, exist_ok=True)
            (tree / rel).write_bytes(data)


def check(changes: list[dict], tree: Path) -> list[str]:
    tree = Path(tree)
    failures = []
    olds = {}
    stale = {}
    for c in changes:
        for e in c.get("stale", []):
            stale.setdefault(Path(e["path"]), []).append(e["replace"].encode())

    def scanned(rel, data):
        """The text check reads: a file without its recorded stale traces."""
        for trace in stale.get(Path(rel), []):
            data = data.replace(trace, b"")
        return data

    for c in validate(changes):
        if c["kind"] == "rename":
            for old in [c["old"]] + [a["old"] for a in c.get("also", [])]:
                olds.setdefault(old.encode(), c["id"])
    if olds:
        pat = re.compile(b"|".join(re.escape(o) for o in sorted(olds, key=len, reverse=True)))
        hit = {}
        for rel in paths(tree):
            m = pat.search(str(rel).encode())
            if m and m[0] not in hit:
                hit[m[0]] = f"path {rel}"
        for rel, data in files(tree):
            for m in pat.finditer(scanned(rel, data)):
                hit.setdefault(m[0], f"{rel}")
        for old, where in hit.items():
            failures.append(f"{olds[old]}: `{old.decode()}` is still in {where}")

    def read(rel):
        p = tree / rel
        return p.read_bytes() if p.is_file() else None

    for c in changes:
        cid = c["id"]
        for e in c.get("stale", []):
            data = read(e["path"])
            if data is None or e["replace"].encode() not in data:
                failures.append(f"{cid}: {e['path']} lacks the stale trace `{e['replace'][:60]}`")
        if c["kind"] in ("value", "errno", "remove", "move", "twin", "rename"):
            for e in c.get("elsewhere" if c["kind"] == "twin" else "edits", []):
                data = read(e["path"])
                if data is None:
                    failures.append(f"{cid}: {e['path']} is missing")
                elif e["replace"] and e["replace"].encode() not in data:
                    failures.append(f"{cid}: {e['path']} lacks `{e['replace'][:60]}`")
                elif not e["replace"] and e["find"].encode() in data:
                    failures.append(f"{cid}: {e['path']} still has `{e['find'][:60]}`")
        if c["kind"] == "value":
            name, old, raw = word(c["name"]), word(c["old"]), c["name"].encode()
            for rel, data in files(tree):
                if raw not in data:
                    continue
                for line in scanned(rel, data).splitlines():
                    if name.search(line) and old.search(line):
                        failures.append(f"{cid}: {rel} states `{c['name']}` with the old value {c['old']}")
                        break
        if c["kind"] == "move":
            src, dest = read(c["path"]), read(c["to"])
            if src is not None and c["begin"].encode() in src:
                failures.append(f"{cid}: `{c['begin']}` is still in {c['path']}")
            if dest is None or c["begin"].encode() not in dest:
                failures.append(f"{cid}: `{c['begin']}` is not in {c['to']}")
        if c["kind"] == "twin":
            data = read(c["path"]) or b""
            if data.count(c["begin"].encode()) != 1 or not word(c["rename"]["new"]).search(data):
                failures.append(f"{cid}: {c['path']} lacks the original and its copy `{c['rename']['new']}`")
    return failures


def main(argv=None):
    argv = sys.argv[1:] if argv is None else argv
    if len(argv) != 3 or argv[0] not in ("apply", "check"):
        print(__doc__.split("\n\n")[1], file=sys.stderr)
        return 2
    try:
        changes = load(Path(argv[1]))
        if argv[0] == "apply":
            apply(changes, Path(argv[2]))
            print(f"applied {len(changes)} changes to {argv[2]}")
            return 0
    except ChangeError as err:
        print(f"changed_tree: {err}", file=sys.stderr)
        return 1
    failures = check(changes, Path(argv[2]))
    for f in failures:
        print(f"changed_tree: {f}", file=sys.stderr)
    if not failures:
        print(f"{len(changes)} changes: no trace of the original")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
