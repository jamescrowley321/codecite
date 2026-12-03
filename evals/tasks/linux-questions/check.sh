#!/usr/bin/env bash
# Prove the task is well-formed: score.py passes each question's reference
# location and fails a wrong file, a line past the definition, a missing file
# and malformed output. It reads questions.toml only, so it needs no Linux
# checkout; `python -m codecite_evals.repo_questions` checks the labels
# against the tree.
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
exec python3 -I "$HERE/planted.py"
