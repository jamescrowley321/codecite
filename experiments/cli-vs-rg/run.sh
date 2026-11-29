#!/usr/bin/env bash
# Rerun the whole cli-vs-rg matrix (#335): validate, prepare, measure warm and cold, summarize,
# then copy the run's results/ into experiments/cli-vs-rg/results/.
#
# Usage, from the repository root after `cargo build --release --locked -p codecite`:
#
#   systemd-run --user --unit=cli-vs-rg --setenv=PATH="$PATH" --setenv=RG="$RG" \
#     --working-directory="$PWD" experiments/cli-vs-rg/run.sh [RUN_DIR] [bench.py measure flags]
#   journalctl --user -fu cli-vs-rg
#
# Run it detached: the full matrix takes hours, and a systemd unit's own PATH has no linuxbrew
# `codegraph`, hence --setenv=PATH. RG names ripgrep (in a Claude Code shell `rg` is a function).
# REPOS="linux keycloak" limits the repositories; the history clones come from
# evals/history/run.sh. INDEX=0 resumes on a run directory whose trees and indexes exist, keeping
# their fresh index timings (a reindex would replace them with not-fresh rows). Extra flags (e.g. --rounds 2 --cold-rounds 1) go to every measure call.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
binary="$root/target/release/codecite"
run="${1:-/var/tmp/cli-vs-rg}"
shift || true
rg="${RG:-$(command -v rg || true)}"

[[ -x "$binary" ]] || { echo "missing $binary; cargo build --release --locked -p codecite" >&2; exit 2; }
[[ -n "$rg" ]] || { echo "set RG to a ripgrep binary" >&2; exit 2; }
command -v codegraph >/dev/null || { echo "codegraph is not on PATH" >&2; exit 2; }
export RG="$rg"

read -r -a repos <<<"${REPOS:-blind-peer-review codecite identity-model identity-stack terraform-provider-descope keycloak kubernetes linux}"
repo_flags=()
for repo in "${repos[@]}"; do repo_flags+=(--repo "$repo"); done

bench=(python3 "$here/bench.py")
prepare_flags=()
[[ "${INDEX:-1}" == 0 ]] && prepare_flags=(--no-index)
"${bench[@]}" prepare "$run" --binary "$binary" "${repo_flags[@]}" "${prepare_flags[@]}"
"${bench[@]}" validate "$run" --binary "$binary" "${repo_flags[@]}"
for repo in "${repos[@]}"; do
  cold=()
  # Linux's cold rounds evict ~90k files per call: three rounds, not five.
  [[ "$repo" == linux ]] && cold=(--cold-rounds 3)
  "${bench[@]}" measure "$run" --binary "$binary" --repo "$repo" "${cold[@]}" "$@"
done
"${bench[@]}" summarize "$run"

mkdir -p "$here/results"
cp "$run"/results/* "$here/results/"
echo "results copied to $here/results"
