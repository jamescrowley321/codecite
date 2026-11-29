#!/usr/bin/env bash
# Tests for scripts/ci-docs-only.sh against throwaway git repositories.
set -euo pipefail

script="$(cd "$(dirname "$0")/.." && pwd)/ci-docs-only.sh"
fail=0

# check <expected> <file>... : commit the files on top of a base commit and
# assert what the script prints for that diff.
check() {
  local want="$1"
  shift
  local dir
  dir="$(mktemp -d)"
  git -C "$dir" init -q
  git -C "$dir" -c user.email=t@t -c user.name=t commit -q --allow-empty -m base
  for f in "$@"; do
    mkdir -p "$dir/$(dirname "$f")"
    echo x >"$dir/$f"
  done
  if [[ $# -gt 0 ]]; then
    git -C "$dir" add -A
  fi
  git -C "$dir" -c user.email=t@t -c user.name=t commit -q --allow-empty -m change
  local got
  got="$(cd "$dir" && GITHUB_OUTPUT="$dir/out" "$script")"
  if [[ "$got" != "docs_only=$want" ]] || [[ "$(cat "$dir/out")" != "docs_only=$want" ]]; then
    echo "FAIL: $* -> $got (want docs_only=$want)"
    fail=1
  else
    echo "ok: ${*:-<no files>} -> $want"
  fi
  rm -rf "$dir"
}

check true docs/design.md
check true docs/superpowers/specs/2026-11-28-x.md docs/usage.md
check true README.md AGENTS.md
check true ralph/PROMPT.md
check true docs/img/diagram.svg
check false src/main.rs
check false docs/usage.md crates/codecite/src/main.rs
check false Cargo.toml
check false evals/tasks/house-rules/README.md
check false website/docs/intro.md
check false ralph/tests/review-1.md
check false ralph/run.sh
check false .github/workflows/ci.yml
check false

# Fails closed when the diff can't be computed.
dir="$(mktemp -d)"
git -C "$dir" init -q
got="$(cd "$dir" && "$script" 2>/dev/null)"
if [[ "$got" == "docs_only=false" ]]; then echo "ok: no commits -> false"; else echo "FAIL: no commits -> $got"; fail=1; fi
rm -rf "$dir"

exit "$fail"
