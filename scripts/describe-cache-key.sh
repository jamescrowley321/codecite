#!/usr/bin/env bash
# The Actions cache key for the describe benchmark's embedding cache: the
# pinned model files (~/.cache/codecite/models) and each repository's corpus
# indexed with embeddings (~/.cache/codecite-describe). A cached vector is
# reused by its model id and the hash of its input text, so the key covers
# everything else that decides a vector's content, and which corpora are
# embedded:
#
# - the embedding crate, crates/codecite-embed (model pins, tokenizing,
#   pooling, quantisation, truncation);
# - the embed-text builder, crates/codecite-core/src/store/embedding.rs
#   (the `<path>[ <title>]\n<text>` input and its character cut);
# - the locked versions of the model libraries (candle, gemm, safetensors,
#   tokenizers) in Cargo.lock;
# - the history manifests' pinned commits, evals/history/*/manifest.toml.
#
# A change to any of them misses the cache, so the bench job in ci.yml
# reports dense and hybrid as skipped instead of scoring old vectors;
# describe-warm.yml builds and saves the new key.
#
#   scripts/describe-cache-key.sh
set -euo pipefail
cd "$(dirname "$0")/.."

inputs=(crates/codecite-embed/Cargo.toml crates/codecite-core/src/store/embedding.rs)
for f in "${inputs[@]}" Cargo.lock; do
  [[ -f "$f" ]] || {
    echo "describe-cache-key: $f is missing" >&2
    exit 1
  }
done
[[ -d crates/codecite-embed/src ]] || {
  echo "describe-cache-key: crates/codecite-embed/src is missing" >&2
  exit 1
}

# Each file's path and hash, in a fixed order.
code="$(
  {
    find crates/codecite-embed/src -type f -print0 | LC_ALL=C sort -z | xargs -0 sha256sum
    sha256sum "${inputs[@]}"
  } | sha256sum | cut -c1-16
)"
# The lock entries of the model libraries.
libs="$(awk '
  /^\[\[package\]\]/ { keep = 0 }
  /^name = "(candle-|gemm|safetensors|tokenizers)/ { keep = 1 }
  keep
' Cargo.lock)"
[[ -n "$libs" ]] || {
  echo "describe-cache-key: no model libraries in Cargo.lock" >&2
  exit 1
}
libs="$(sha256sum <<<"$libs" | cut -c1-16)"
corpora="$(cat evals/history/*/manifest.toml | sha256sum | cut -c1-16)"
echo "describe-embeddings-v2-$code-$libs-$corpora"
