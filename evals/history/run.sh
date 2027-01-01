#!/usr/bin/env bash
# Run the history benchmark: for each mined repository (all of them, or the
# ones named), index its pinned corpus, score codecite, the git grep
# baseline, the query-blind popular-files floor and plain BM25 over whole
# files (a comparator, never gated) on its queries, measure
# the output bytes and time of codecite and rg per query, and rebuild
# results/scorecard.md.
#
#   evals/history/run.sh [repo ...]
#
# Needs release builds of codecite and codecite-bench
# (`cargo build --release --locked -p codecite -p codecite-bench`), uv and
# ripgrep (RG names the program, default `rg`).
# A repository that fails is reported in the scorecard and the run goes on;
# one whose cost step fails keeps its recall rows, with the failure under the
# cost table, and one whose plain BM25 fails keeps its other rows, with the
# failure under the comparators. The script exits non-zero at the end if any
# repository failed; a failed cost step or plain BM25 alone doesn't, since
# neither is a gate.
set -uo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../.." && pwd)"
bin="${CODECITE_BIN:-$root/target/release}"
clones="${HISTORY_CLONES:-$HOME/.cache/codecite/history}"
results="$here/results"
mkdir -p "$results"
# A fresh index every run, so each repository's chunk count and time in the
# scorecard describe a full build, not what changed since the last one.
XDG_DATA_HOME="$(mktemp -d)"
export XDG_DATA_HOME
checkout="$(mktemp -d)"
trap 'rm -rf "$XDG_DATA_HOME" "$checkout"' EXIT

if [ "$#" -eq 0 ]; then
  # A directory with only a manifest is a corpus of the describe benchmark.
  set -- $(cd "$here" && ls */queries.toml | cut -d/ -f1)
  # A full run drops the results of a repository whose queries are gone,
  # so the bench gate sees it missing instead of comparing a stale copy.
  for report in "$results"/*-codecite.json; do
    [ -e "$report" ] || continue
    repo="$(basename "$report" -codecite.json)"
    [ -f "$here/$repo/queries.toml" ] && continue
    for kind in codecite.json grep.json popular.json bm25files.json zoekt.json semble.json codanna.json probe.json ck.json cost.json index.txt failed.txt; do
      rm -f "$results/$repo-$kind"
    done
    rm -f "$results/$repo.cost-failed.txt" "$results/$repo.bm25files-failed.txt"
  done
fi

failed=0
for repo in "$@"; do
  dir="$here/$repo"
  # The committed comparators' reports (evals/comparators) are kept: a run
  # here doesn't make them.
  for kind in codecite.json grep.json popular.json bm25files.json cost.json index.txt failed.txt; do
    rm -f "$results/$repo-$kind"
  done
  # `.`, not `-`, so no repository's `<repo>-failed.txt` reads as another's.
  rm -f "$results/$repo.cost-failed.txt" "$results/$repo.bm25files-failed.txt"
  fail() {
    printf '%s\n' "$1" | head -n 1 >"$results/$repo-failed.txt"
    echo "$repo: failed: $1" >&2
    failed=1
  }
  # Reported, but leaves the exit status alone.
  cost_failed() {
    printf '%s\n' "$1" | head -n 1 >"$results/$repo.cost-failed.txt"
    echo "$repo: cost failed: $1" >&2
  }
  bm25_failed() {
    printf '%s\n' "$1" | head -n 1 >"$results/$repo.bm25files-failed.txt"
    echo "$repo: plain BM25 failed: $1" >&2
  }
  commit="$(sed -n 's/^commit = "\([0-9a-f]*\)"$/\1/p' "$dir/manifest.toml")"
  url="$(sed -n 's/^url = "\(.*\)"$/\1/p' "$dir/manifest.toml")"
  clone="$clones/$repo"
  if [ ! -d "$clone" ]; then
    git clone -q --filter=blob:none "$url" "$clone" 2>/dev/null || { fail "cannot clone $url"; continue; }
  fi
  git -C "$clone" cat-file -e "$commit^{commit}" 2>/dev/null || git -C "$clone" fetch -q origin
  # Indexed from a staged copy without the sources' `use` and `license`,
  # which codecite refuses without the policy opt-in; the committed
  # manifests are frozen (codecite_evals/manifest.py).
  staged="$checkout/$repo.toml"
  # Standard library only, so the host's Python runs it.
  if ! PYTHONPATH="$root/evals/src" python3 -c \
    'import sys; from codecite_evals.manifest import without_license_keys; sys.stdout.write(without_license_keys(open(sys.argv[1]).read()))' \
    "$dir/manifest.toml" >"$staged"; then
    fail "cannot stage $dir/manifest.toml"
    continue
  fi
  # HISTORY_EMBEDDINGS=1 sets `retrieval = "hybrid"`, so every chunk is
  # embedded and search fuses the dense ranking with BM25's (needs a binary
  # built with `--features codecite/embeddings`).
  if [ "${HISTORY_EMBEDDINGS:-}" = 1 ]; then
    sed -i '0,/^name = /s//retrieval = "hybrid"\nname = /' "$staged"
  fi
  if ! out="$("$bin/codecite" index "history-$repo" --manifest "$staged" 2>&1)"; then
    fail "$(printf '%s\n' "$out" | grep -m1 -i error || printf '%s\n' "$out" | tail -n 1)"
    continue
  fi
  printf '%s\n' "$out" | grep -E '^(chunks|elapsed):' | paste -sd ' ' | sed 's/ elapsed/ · elapsed/' >"$results/$repo-index.txt"
  # Each report is written whole or not at all, so a failed run leaves no
  # partial JSON for the scorecard to trip on.
  report() {
    local engine="$1"
    shift
    if "$bin/codecite-bench" --queries "$dir/queries.toml" --json "$@" >"$results/.$repo-$engine.json"; then
      mv "$results/.$repo-$engine.json" "$results/$repo-$engine.json"
    else
      rm -f "$results/.$repo-$engine.json"
      return 1
    fi
  }
  report codecite --codecite "$bin/codecite" || { fail "codecite-bench failed for codecite"; continue; }
  report grep --grep "$clone" --commit "$commit" || { fail "codecite-bench failed for grep"; continue; }
  report popular --popular "$clone" --commit "$commit" || { fail "codecite-bench failed for popular"; continue; }
  # A comparator, never gated: its failure is reported and the run goes on.
  report bm25files --bm25 "$clone" --commit "$commit" || bm25_failed "codecite-bench failed for bm25files"
  # The cost report compares with rg over the pinned tree, extracted from
  # the clone so no work-tree state leaks in.
  mkdir -p "$checkout/$repo"
  git -C "$clone" archive "$commit" | tar -x -C "$checkout/$repo" || { cost_failed "cannot extract $commit"; continue; }
  report cost --codecite "$bin/codecite" --rg "${RG:-rg}" --cost "$checkout/$repo" ||
    cost_failed "codecite-bench failed for cost"
done

# A scorecard that can't be rebuilt is removed, not left standing as this
# run's result.
rm -f "$results/scorecard.md"
if ! (cd "$root/evals" && uv run --locked -q codecite-history-scorecard "$results"); then
  echo "scorecard: failed" >&2
  failed=1
fi
exit "$failed"
