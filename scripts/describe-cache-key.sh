#!/usr/bin/env bash
# The Actions cache key for the describe benchmark's embedding cache: the
# pinned model files (~/.cache/codecite/models) and each repository's corpus
# indexed with embeddings (~/.cache/codecite-describe). It changes when the
# model's pinned commit or any file's sha256 changes
# (crates/codecite-embed/src/model.rs), or when a history manifest's pinned
# commit does (evals/history/*/manifest.toml). The bench job in ci.yml
# restores it; describe-warm.yml builds and saves it.
#
#   scripts/describe-cache-key.sh
set -euo pipefail
cd "$(dirname "$0")/.."

# The pins above the tests, so a test fixture's commit doesn't count.
pins="$(sed '/#\[cfg(test)\]/q' crates/codecite-embed/src/model.rs |
  grep -E '^[[:space:]]*(commit|sha256): "')"
[[ -n "$pins" ]] || {
  echo "no model pins found in crates/codecite-embed/src/model.rs" >&2
  exit 1
}
model="$(sha256sum <<<"$pins" | cut -c1-16)"
corpora="$(cat evals/history/*/manifest.toml | sha256sum | cut -c1-16)"
echo "describe-embeddings-v1-$model-$corpora"
