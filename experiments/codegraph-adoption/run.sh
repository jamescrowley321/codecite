#!/usr/bin/env bash
# Runs the adoption A/B: baseline, codecite, CodeGraph as its installer sets it
# up (with and without its prompt hook) and codecite with a CodeGraph-style
# directive, five arms, on the quick panel (Claude Code on Haiku, Sonnet and
# Opus), once per replay task, one task after another (the sandbox image
# holds one task). Each task's scorecard is copied to results/<task>.md.
#
#   experiments/codegraph-adoption/launch.sh        # detached, the usual way
#   experiments/codegraph-adoption/run.sh           # in the foreground
#   RETRY=1 experiments/codegraph-adoption/launch.sh   # rerun only unfinished samples
#   TASKS="replay-codecite-189-v2" experiments/codegraph-adoption/launch.sh
#   EPOCHS=1 experiments/codegraph-adoption/launch.sh  # panel.sh's epochs override
#
# Logs stay in evals/inspect/logs/quick-adoption/<task>/, a directory of this
# arm set alone. Without RETRY=1 run.sh refuses (exit 2) when one of those
# directories already holds logs, because a second run there would mix old and
# new samples in one scorecard: for a fresh rerun, move the directory aside
# first (mv quick-adoption/<task> quick-adoption-<date>-<task>). A scorecard
# is copied to results/ only when this run wrote it; a task that fails before
# its scorecard leaves results/ as it was, and the failure is logged.
set -euo pipefail
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
here="$repo/experiments/codegraph-adoption"
cd "$repo"
TASKS=${TASKS:-"replay-identity-model-908-v2 replay-identity-stack-449 replay-terraform-provider-descope-75-v2 replay-codecite-189-v2"}
logs=evals/inspect/logs/quick-adoption
if [[ "${RETRY:-0}" != 1 ]]; then
  for task in $TASKS; do
    if [[ -d "$logs/$task" ]] && [[ -n "$(find "$logs/$task" -name '*.eval' -print -quit)" ]]; then
      echo "$logs/$task already holds logs: move it aside for a fresh run, or set RETRY=1 to finish its unfinished samples" >&2
      exit 2
    fi
  done
fi
mkdir -p "$here/results"
cargo build --release --locked -p codecite
(cd evals && uv sync --locked)
status=0
for task in $TASKS; do
  echo "== $task: $(date -Is)"
  if ! { evals/inspect/prepare.sh "$task" && docker compose -f evals/inspect/compose.yaml build; }; then
    echo "== $task: prepare or image build failed, skipped"
    status=1
    continue
  fi
  card="$logs/$task/scorecard.md"
  rm -f "$card"
  rc=0
  (cd evals && TASK_ID="$task" ARMS=adoption MAX_SANDBOXES="${MAX_SANDBOXES:-7}" inspect/panel.sh quick) || rc=$?
  if [[ -f "$card" ]]; then
    cp "$card" "$here/results/$task.md"
  else
    echo "== $task: no scorecard written, nothing copied"
  fi
  echo "== $task: exit $rc, $(date -Is)"
  ((rc == 0)) || status=$rc
done
exit "$status"
