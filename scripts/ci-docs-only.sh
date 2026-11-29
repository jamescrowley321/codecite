#!/usr/bin/env bash
# Decide whether a pull request changes only documentation, so CI can skip
# its Rust, eval and benchmark jobs. Prints `docs_only=true` or
# `docs_only=false`, and appends the same line to $GITHUB_OUTPUT when set.
#
#   scripts/ci-docs-only.sh [BASE HEAD]
#
# With no arguments it compares HEAD^1 with HEAD: on a pull_request event
# actions/checkout (fetch-depth: 2) checks out the merge commit, whose first
# parent is the base branch, so that diff is exactly the PR's changes.
#
# Documentation means files under docs/, Markdown files at the repository
# root, and Markdown files directly in ralph/. Anything else, including
# Markdown under evals/ (frozen eval tasks) or website/ (built by docs-build),
# runs the full gate. docs/usage.md is not documentation here: its
# agent-snippet block is compiled into a Rust test (crates/codecite/src/hook.rs)
# and read by the evals (evals/src/codecite_evals/task.py). Renames count both
# paths (--no-renames), so moving code into docs/ runs the full gate. Fails
# closed: any error prints docs_only=false.
set -uo pipefail

emit() {
  echo "docs_only=$1"
  if [[ -n "${GITHUB_OUTPUT:-}" ]]; then
    echo "docs_only=$1" >>"$GITHUB_OUTPUT"
  fi
  exit 0
}

base="${1:-HEAD^1}"
head="${2:-HEAD}"

if ! changed="$(git diff --no-renames --name-only "$base" "$head" 2>/dev/null)"; then
  echo "could not diff $base..$head; running every job" >&2
  emit false
fi
if [[ -z "$changed" ]]; then
  emit false
fi

while IFS= read -r path; do
  case "$path" in
    docs/usage.md) emit false ;;
    docs/*) ;;
    */*) [[ "$path" == ralph/*.md && "$path" != ralph/*/* ]] || emit false ;;
    *.md) ;;
    *) emit false ;;
  esac
done <<<"$changed"

emit true
