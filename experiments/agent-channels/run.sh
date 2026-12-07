#!/usr/bin/env bash
# Runs the agent channel A/B: baseline against the four ways of telling the
# agent about codecite (the prompt note, AGENTS.md, the assist hook, the
# plugin), five arms, on the quick panel (Claude Code on Haiku, Sonnet and
# Opus), once per replay task, one task after another (the sandbox image
# holds one task). Each task's scorecard is copied to results/<task>.md.
#
#   experiments/agent-channels/launch.sh        # detached, the usual way
#   experiments/agent-channels/run.sh           # in the foreground
#   RETRY=1 experiments/agent-channels/launch.sh   # rerun only unfinished samples
#   TASKS="replay-codecite-189-v2" experiments/agent-channels/launch.sh
#
# Logs stay in evals/inspect/logs/quick-channels/<task>/, a directory of this
# arm set alone, so a retry never mixes in another arm set's logs.
set -euo pipefail
repo=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
here="$repo/experiments/agent-channels"
cd "$repo"
TASKS=${TASKS:-"replay-identity-model-908-v2 replay-identity-stack-449 replay-terraform-provider-descope-75-v2 replay-codecite-189-v2"}
mkdir -p "$here/results"
cargo build --release --locked -p codecite
(cd evals && uv sync --locked)
status=0
for task in $TASKS; do
  echo "== $task: $(date -Is)"
  evals/inspect/prepare.sh "$task"
  docker compose -f evals/inspect/compose.yaml build
  rc=0
  (cd evals && TASK_ID="$task" ARMS=channels MAX_SANDBOXES=7 inspect/panel.sh quick) || rc=$?
  card="evals/inspect/logs/quick-channels/$task/scorecard.md"
  [[ -f "$card" ]] && cp "$card" "$here/results/$task.md"
  echo "== $task: exit $rc, $(date -Is)"
  ((rc == 0)) || status=$rc
done
exit "$status"
