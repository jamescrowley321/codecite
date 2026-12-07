"""The describe benchmark's name check.

A describe query says what a piece of code does in plain words, without naming
it. `leaks` finds the words in a query that appear in the identifiers or paths
of the files the query is labelled with; a query that leaks can be answered by
exact match and says nothing about meaning. Queries use the history
benchmark's format and reuse its manifests (`evals/history/<repo>/`).

    python -m codecite_evals.describe check CLONE_ROOT

reads `<CLONE_ROOT>/<repo>` (the history benchmark's clones, by default under
`~/.cache/codecite/history`) at each manifest's pinned commit and exits
non-zero, listing every leaking query.
"""

import argparse
import re
import subprocess
import sys
import tomllib
from pathlib import Path

MIN_WORD = 4
# Plain English that identifiers and comments use all the time; naming one of
# these gives nothing away. The checker reads whole files, comments included,
# so function words (pronouns, prepositions, auxiliaries, light verbs) must be
# free or no natural question could pass. Content words stay checked.
ALLOWED = {
    "where", "which", "value", "when", "with", "from", "that", "this", "user",
    "file", "code", "data", "list", "name", "type", "test", "error",
    "what", "does", "into", "each", "their", "they", "them", "there", "then",
    "than", "over", "only", "back", "also", "here", "have", "been", "were",
    "will", "would", "could", "should", "must", "might", "about", "after",
    "before", "other", "such", "some", "more", "most", "many", "much", "very",
    "just", "like", "make", "makes", "made", "uses", "used", "using", "same",
    "every", "both", "once", "again", "being", "those", "these", "your",
    "while", "whether", "because", "between", "under", "within", "without",
    "onto", "upon", "through", "against", "around", "across", "until", "still",
    "even", "ever", "never", "always", "need", "needs", "want", "gets", "goes",
    "take", "takes", "give", "gives", "tell", "know", "come", "comes", "long",
    "look", "something", "anything", "everything", "whole", "else",
}  # fmt: skip

TOKEN = re.compile(r"[A-Za-z0-9_]+")
# Case changes: fooBar, FOOBar -> foo, Bar.
CASE = re.compile(r"[A-Z]+(?![a-z])|[A-Z]?[a-z]+|[0-9]+")

HERE = Path(__file__).resolve().parent
EVALS = HERE.parent.parent
DESCRIBE_ROOT = EVALS / "describe"
HISTORY_ROOT = EVALS / "history"


def words(identifier: str) -> list[str]:
    """Lower-case words of one identifier, split on case changes and `_`."""
    return [w.lower() for part in identifier.split("_") for w in CASE.findall(part)]


DEFINITION = re.compile(
    r"\b(?:def|fn|func|function|class|struct|enum|trait|interface|type|impl|const|let|var|resource|module|macro|package)"
    r"\s+(?:\([^)]*\)\s*)?([A-Za-z_][A-Za-z0-9_]*)"
)
COMMENT = ("//", "#", "*", "/*", "--", ";")


def is_compound(identifier: str) -> bool:
    return "_" in identifier or len(words(identifier)) > 1


def label_vocabulary(files: dict[str, str]) -> tuple[set[str], set[str]]:
    """What a query may not say: the whole names and the words that name the labelled files' code.

    That is the words of each path component, the words of every compound
    identifier (one with `_` or a case change) and every name that follows a
    definition keyword. Plain words in comments, prose or single-word
    non-definition tokens are not in it.
    """
    whole: set[str] = set()
    parts: set[str] = set()

    def add(identifier: str) -> None:
        whole.add(identifier.lower())
        parts.update(words(identifier))

    for path, text in files.items():
        for component in re.split(r"[/.\-]", path):
            parts.update(words(component))
        for ident in TOKEN.findall(text):
            if is_compound(ident):
                add(ident)
        for line in text.splitlines():
            if line.lstrip().startswith(COMMENT):
                continue
            for name in DEFINITION.findall(line):
                add(name)
    return whole, parts


def leaks(text: str, files: dict[str, str]) -> list[str]:
    """The identifier words in `text` that occur in the files' identifiers or paths."""
    whole, parts = label_vocabulary(files)
    found: list[str] = []
    for token in TOKEN.findall(text):
        pieces = [token.lower()] if "_" in token and token.lower() in whole else words(token)
        for piece in pieces:
            if len(piece) < MIN_WORD or piece in ALLOWED:
                continue
            if (piece in whole or piece in parts) and piece not in found:
                found.append(piece)
    return found


def read_at(clone: Path, commit: str, path: str) -> str | None:
    result = subprocess.run(["git", "show", f"{commit}:{path}"], cwd=clone, capture_output=True, text=True)
    return result.stdout if result.returncode == 0 else None


def pinned_commit(manifest: Path) -> str:
    sources = tomllib.loads(manifest.read_text()).get("source", [])
    for source in sources:
        if source.get("kind") == "git":
            return source["commit"]
    raise SystemExit(f"{manifest}: no git source")


def check(clone_root: Path, describe_root: Path, history_root: Path) -> list[str]:
    """One line per problem query: leaking words, a missing answer file or a missing clone."""
    lines = []
    for queries in sorted(describe_root.glob("*/queries.toml")):
        repo = queries.parent.name
        commit = pinned_commit(history_root / repo / "manifest.toml")
        clone = clone_root / repo
        for query in tomllib.loads(queries.read_text()).get("query", []):
            if not clone.is_dir():
                lines.append(f"{repo} {query['id']}: missing clone {clone}")
                continue
            files = {}
            for path in query["answers"]:
                text = read_at(clone, commit, path)
                if text is None:
                    lines.append(f"{repo} {query['id']}: missing answer {path}")
                else:
                    files[path] = text
            found = leaks(query["text"], files)
            if found:
                lines.append(f"{repo} {query['id']}: {', '.join(found)}")
    return lines


def main(argv: list[str] | None = None, describe_root: Path = DESCRIBE_ROOT, history_root: Path = HISTORY_ROOT) -> int:
    parser = argparse.ArgumentParser(prog="codecite_evals.describe", description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)
    cmd = sub.add_parser("check", help="list the queries that name their answers")
    cmd.add_argument("clone_root", type=Path, help="directory holding one clone per repo")
    args = parser.parse_args(argv)
    lines = check(args.clone_root, describe_root, history_root)
    for line in lines:
        print(line)
    return 1 if lines else 0


if __name__ == "__main__":
    sys.exit(main())
