#!/usr/bin/env bash
# Starts run.sh detached as a user unit with a unique name, logging to
# experiments/codegraph-adoption/run-<timestamp>.log (gitignored). RETRY, EPOCHS,
# TASKS and MAX_SANDBOXES in the environment pass through.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
stamp=$(date +%Y%m%d-%H%M%S)
unit="codegraph-adoption-$stamp"
env_args=()
for v in RETRY TASKS EPOCHS MAX_SANDBOXES; do
  [[ -n "${!v:-}" ]] && env_args+=(-E "$v=${!v}")
done
systemd-run --user --unit "$unit" --collect \
  -E PATH="$PATH" -E HOME="$HOME" "${env_args[@]}" \
  -p StandardOutput="append:$here/run-$stamp.log" -p StandardError="append:$here/run-$stamp.log" \
  "$here/run.sh"
echo "unit $unit, log $here/run-$stamp.log"
