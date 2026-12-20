#!/usr/bin/env bash
# Run the A/B eval at one tier, then its scorecard.
#
#   inspect/panel.sh quick|full [inspect eval options...]
#
# Both tiers run the gating panel, Claude Code on haiku, sonnet and opus
# (docs/design.md, Success criteria). quick: the gate run, 5 epochs per arm.
# full: the rerun of a pair that lost on quick, 10 epochs per arm; a loss
# there blocks.
#
# Every tier runs Claude Code on Claude models (claude_code.py), billed to
# the Claude subscription CLAUDE_CODE_OAUTH_TOKEN belongs to. OPENROUTER=1
# adds pi on the tier's OpenRouter panel, billed per token to
# OPENROUTER_API_KEY (the full tier's also needs OPENROUTER_FULL=1), reported beside the gate and never part of it; OpenRouter picks the host within the account's privacy
# settings (ZDR, allowed providers). It is off unless set.
#
# Each agent's panel runs in its own Inspect process, the two sharing
# MAX_SANDBOXES. Each sandbox creates two Docker
# networks (its own and the proxy's way out), so twice MAX_SANDBOXES must stay
# under the daemon's free address pools (about 31 by default; 12 is safe). CI gives the daemon /24 pools and raises
# it. Inspect also caps its own subprocesses and docker CLI calls at the CPU
# count and twice it, and every sandbox exec takes one, so a sample past those
# caps waits, and the wait lands in its wall time; both caps are raised to
# twice the sandboxes. RETRY=1 reruns only the missing samples of the tier's unfinished logs
# (`inspect eval-retry`) instead of starting over. Extra arguments go to
# `inspect eval` (CI passes --sandbox-prebuilt). --log-model-api keeps every
# call's raw response, which names the upstream provider; by default Inspect
# keeps only the first few.
#
# TASK_ID names the task under tasks/ (default fastapi-middleware), run as
# codecite_evals/<task> with `_` for `-`; stage its image first (prepare.sh
# <task-id>). A task's task.json may set its own epochs per tier ("epochs":
# {"quick": 1}): spec-questions has a sample per question, so one epoch is
# already a run per question. ARMS picks the arms: ab (baseline against
# codecite, the default), aa (an A/A round, two baseline arms, logged to
# inspect/logs/<tier>-aa/<task>/), assist (baseline against codecite only
# through the grep and glob hook, logged to inspect/logs/<tier>-assist/<task>/),
# plugin (baseline against Claude Code with the codecite plugin, logged to
# inspect/logs/<tier>-plugin/<task>/), tools (baseline, codecite and codegraph,
# logged to inspect/logs/<tier>-tools/<task>/), channels (baseline against the
# four ways of telling the agent about codecite, logged to
# inspect/logs/<tier>-channels/<task>/), adoption (baseline, codecite, CodeGraph
# as its installer sets it up with and without its prompt hook, and codecite
# with a CodeGraph-style directive, logged to
# inspect/logs/<tier>-adoption/<task>/), or baseline (a calibration,
# evals/agent-eval.md: quick tier only, logged to inspect/logs/calibration/<task>/
# and reported with no verdict). CORPUS picks a size-dial task's corpus size
# (task.json kind "corpus": s, m or l, default the task's own; stage the image
# at the same size, CORPUS=<size> prepare.sh <task-id>): it runs with
# -T corpus=<size> and logs under <task>-<size> in place of <task>.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
TIER="${1:-}"
shift || true
# The quick tier's epochs, also the opt-in guard's fallback below.
QUICK_TIER_EPOCHS=5
case "$TIER" in
  quick)
    TIER_EPOCHS="$QUICK_TIER_EPOCHS"
    CLAUDE_PANEL=(claude-haiku-5-5 claude-sonnet-5-5 claude-opus-5-5)
    # The fastest pi model by round one's medians
    # (docs/superpowers/specs/2026-10-21-fast-eval-design.md), and Amazon
    # Ergo (#370). No Anthropic model: Claude Code's panel already runs them
    # on the subscription, so OpenRouter would bill per token for a repeat.
    OPENROUTER_PANEL=(
      openai/gpt-6.1-sol
      amazon/ergo-1.0
    )
    ;;
  full)
    TIER_EPOCHS=10
    CLAUDE_PANEL=(claude-haiku-5-5 claude-sonnet-5-5 claude-opus-5-5)
    # The models blind-peer-review measured in its latest round
    # (evals/results/2026-10-14-ceiling-32000), and Amazon Ergo (#370), less
    # the Anthropic pair (Claude Code's panel runs them), glm-5.2 (no host the
    # account's allowed providers permit) and gemini-3.8-flash (2.6M tokens a
    # run on 2026-12-03, timing out with codecite).
    OPENROUTER_PANEL=(
      google/gemini-4-argon
      openai/gpt-6.1-sol
      openai/gpt-6-luna-pro
      z-ai/glm-5.3
      mistralai/mistral-large-4-0
      amazon/ergo-1.0
    )
    ;;
  *)
    echo "usage: $0 quick|full [inspect eval options...]" >&2
    exit 2
    ;;
esac
# The token comes from the environment, else from the file
# inspect/claude-token.sh writes. The file is parsed, never sourced.
if [[ -z "${CLAUDE_CODE_OAUTH_TOKEN:-}" ]]; then
  token_file="${CODECITE_CLAUDE_ENV:-$HOME/.config/codecite/claude.env}"
  if [[ -r "$token_file" ]]; then
    CLAUDE_CODE_OAUTH_TOKEN="$(sed -n 's/^CLAUDE_CODE_OAUTH_TOKEN=//p' "$token_file" | head -n 1)"
    export CLAUDE_CODE_OAUTH_TOKEN
  fi
fi
[[ -n "${CLAUDE_CODE_OAUTH_TOKEN:-}" ]] || { echo "CLAUDE_CODE_OAUTH_TOKEN must be set: run inspect/claude-token.sh once" >&2; exit 2; }
# Each agent's panel runs in its own Inspect process and log directory
# (<log dir>/claude-code/, <log dir>/openrouter/), at the same time, sharing
# MAX_SANDBOXES. The pi process never holds the Claude token, so no pi sample's
# sandbox gets it, and the Claude Code process never holds the OpenRouter key.
CLAUDE_MODELS=("${CLAUDE_PANEL[@]/#/claude-code/}")
OPENROUTER_MODELS=()
case "${OPENROUTER:-0}" in
  1)
    [[ -n "${OPENROUTER_API_KEY:-}" ]] || { echo "OPENROUTER=1 needs OPENROUTER_API_KEY" >&2; exit 2; }
    OPENROUTER_MODELS=("${OPENROUTER_PANEL[@]/#/openrouter/}")
    ;;
  0) ;;
  *)
    echo "OPENROUTER must be 0 or 1, not '$OPENROUTER'" >&2
    exit 2
    ;;
esac
TASK_ID="${TASK_ID:-fastapi-middleware}"
[[ -f "tasks/$TASK_ID/task.json" ]] || { echo "no task $TASK_ID under tasks/" >&2; exit 2; }
# A replay task (task.json "kind": "replay", replay.py) is registered under
# no name of its own, so it runs as codecite_evals/ab -T task_id=<id>. Its
# panel is Claude Code alone: OpenRouter is skipped even when OPENROUTER=1.
TASK_KIND="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("kind", ""))' "tasks/$TASK_ID/task.json")"
TASK=("codecite_evals/${TASK_ID//-/_}")
if [[ "$TASK_KIND" == replay ]]; then
  TASK=(codecite_evals/ab -T task_id="$TASK_ID")
  ((${#OPENROUTER_MODELS[@]} == 0)) || echo "$TASK_ID is a replay task: Claude Code only, OpenRouter skipped" >&2
  OPENROUTER_MODELS=()
fi
LOG_TASK="$TASK_ID"
if [[ "$TASK_KIND" == corpus ]]; then
  CORPUS="${CORPUS:-$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["corpus"]["default"])' "tasks/$TASK_ID/task.json")}"
  [[ "$CORPUS" =~ ^[a-z]+$ ]] || { echo "CORPUS must be a size of $TASK_ID, not '$CORPUS'" >&2; exit 2; }
  TASK+=(-T corpus="$CORPUS")
  LOG_TASK="$TASK_ID-$CORPUS"
elif [[ -n "${CORPUS:-}" ]]; then
  echo "$TASK_ID has no corpus sizes; unset CORPUS" >&2
  exit 2
fi
TASK_EPOCHS="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("epochs", {}).get(sys.argv[2], ""))' "tasks/$TASK_ID/task.json" "$TIER")"
EPOCHS="${EPOCHS:-${TASK_EPOCHS:-$TIER_EPOCHS}}"
[[ "$EPOCHS" =~ ^[1-9][0-9]*$ ]] || { echo "EPOCHS must be a positive whole number, not '$EPOCHS'" >&2; exit 2; }
# OpenRouter on the full tier, or at more epochs than the task's quick tier,
# is the costliest run there is, billed per token. It runs only when asked
# for by name. A replay task has no OpenRouter panel, so it needs no opt-in.
QUICK_EPOCHS="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1])).get("epochs", {}).get("quick", sys.argv[2]))' "tasks/$TASK_ID/task.json" "$QUICK_TIER_EPOCHS")"
[[ "$QUICK_EPOCHS" =~ ^[1-9][0-9]*$ ]] || { echo "task.json's epochs.quick must be a positive whole number, not '$QUICK_EPOCHS'" >&2; exit 2; }
if ((${#OPENROUTER_MODELS[@]} > 0)) && [[ "$TIER" == full ]] || ((${#OPENROUTER_MODELS[@]} > 0 && EPOCHS > QUICK_EPOCHS)); then
  if [[ "${OPENROUTER_FULL:-0}" != 1 ]]; then
    echo "OpenRouter at the $TIER tier bills per token for ${#OPENROUTER_MODELS[@]} models at $EPOCHS epochs: set OPENROUTER_FULL=1 to run it, or run OpenRouter on the quick tier at its own epochs" >&2
    exit 2
  fi
fi
ARMS="${ARMS:-ab}"
case "$ARMS" in
  ab) LOG_DIR="inspect/logs/$TIER/$LOG_TASK" ;;
  aa) LOG_DIR="inspect/logs/$TIER-aa/$LOG_TASK" ;;
  assist) LOG_DIR="inspect/logs/$TIER-assist/$LOG_TASK" ;;
  plugin) LOG_DIR="inspect/logs/$TIER-plugin/$LOG_TASK" ;;
  tools) LOG_DIR="inspect/logs/$TIER-tools/$LOG_TASK" ;;
  channels) LOG_DIR="inspect/logs/$TIER-channels/$LOG_TASK" ;;
  adoption) LOG_DIR="inspect/logs/$TIER-adoption/$LOG_TASK" ;;
  baseline)
    [[ "$TIER" == quick ]] || { echo "calibrate (ARMS=baseline) on the quick tier" >&2; exit 2; }
    LOG_DIR="inspect/logs/calibration/$LOG_TASK"
    ;;
  *)
    echo "ARMS must be ab, aa, baseline, assist, plugin, tools or channels, not '$ARMS'" >&2
    exit 2
    ;;
esac
MAX_SANDBOXES="${MAX_SANDBOXES:-12}"
mkdir -p "$LOG_DIR"
AGENTS=$((1 + (${#OPENROUTER_MODELS[@]} > 0)))
((MAX_SANDBOXES >= AGENTS)) || { echo "MAX_SANDBOXES must be at least $AGENTS, one per agent" >&2; exit 2; }
SANDBOXES=$((MAX_SANDBOXES / AGENTS))
export INSPECT_DOCKER_CLI_CONCURRENCY="${INSPECT_DOCKER_CLI_CONCURRENCY:-$((2 * SANDBOXES))}"

# One agent's panel into <log dir>/<agent>/: its models, or with RETRY=1 its
# unfinished logs. --max-retries bounds Inspect's own retries of a failing
# model call, so a spent OpenRouter key fails the samples quickly instead of
# backing off for the whole run.
panel() {
  local agent="$1" dir="$LOG_DIR/$1"
  shift
  local models=("$@")
  local limits=(--max-tasks "${#models[@]}" --max-samples 10 --max-sandboxes "$SANDBOXES"
    --max-subprocesses "$((2 * SANDBOXES))" --retry-on-error 2 --max-retries 3)
  local args=()
  [[ "$agent" == openrouter ]] && args=(-M strict_tools=false)
  mkdir -p "$dir"
  if [[ "${RETRY:-0}" == 1 ]]; then
    local unfinished
    mapfile -t unfinished < <(
      for s in started error cancelled; do
        uv run --locked inspect log list --log-dir "$dir" --status "$s" --absolute
      done
    )
    if ((${#unfinished[@]} == 0)); then
      echo "no unfinished $agent logs in $dir" >&2
      return 0
    fi
    uv run --locked inspect eval-retry "${unfinished[@]}" "${limits[@]}" --log-dir "$dir" --display log "${EXTRA[@]}"
  else
    uv run --locked inspect eval "${TASK[@]}" -T arms="$ARMS" --model "$(IFS=,; echo "${models[*]}")" "${args[@]}" \
      --epochs "$EPOCHS" --log-model-api "${limits[@]}" --log-dir "$dir" --display log "${EXTRA[@]}"
  fi
}

EXTRA=("$@")
if [[ "${RETRY:-0}" == 1 ]]; then
  # A retry covers only the agents' folders: unfinished logs elsewhere (from
  # a run before the folders, or an agent now switched off) stay unfinished.
  covered=(-e "$PWD/$LOG_DIR/claude-code/")
  ((${#OPENROUTER_MODELS[@]})) && covered+=(-e "$PWD/$LOG_DIR/openrouter/")
  stray=$(for s in started error cancelled; do
    uv run --locked inspect log list --log-dir "$LOG_DIR" --status "$s" --absolute
  done | grep -v -F "${covered[@]}" || true)
  if [[ -n "$stray" ]]; then
    printf 'unfinished logs this retry will not cover:\n%s\n' "$stray" >&2
    exit 2
  fi
fi
start=$SECONDS
(unset OPENROUTER_API_KEY; panel claude-code "${CLAUDE_MODELS[@]}") &
pids=($!)
if ((${#OPENROUTER_MODELS[@]})); then
  (unset CLAUDE_CODE_OAUTH_TOKEN; panel openrouter "${OPENROUTER_MODELS[@]}") &
  pids+=($!)
fi
status=0
for pid in "${pids[@]}"; do
  wait "$pid" || status=$?
done
minutes=$(((SECONDS - start) / 60))
# The scorecard shows what finished even when a model's run failed, and
# leads with a verdict per gating model: one with no log reads as no
# verdict, never a pass. CI posts the copy in the log directory.
expect=()
for model in "${CLAUDE_MODELS[@]}"; do
  expect+=(--expect "$model")
done
{
  uv run --locked codecite-eval-report --tier "$TIER" "$LOG_DIR" "${expect[@]}"
  printf '\n%s, arms %s: %s models, %s epochs per sample, at most %s sandboxes: Inspect ran %s min (exit %s).\n' \
    "$LOG_TASK" "$ARMS" "$((${#CLAUDE_MODELS[@]} + ${#OPENROUTER_MODELS[@]}))" "$EPOCHS" "$MAX_SANDBOXES" "$minutes" "$status"
} | tee "$LOG_DIR/scorecard.md"
exit "$status"
