#!/usr/bin/env bash
# Tests for scripts/describe-cache-key.sh on a copy of the files it reads:
# the key must change with anything that decides a stored vector's content
# (the embedding crate, the embed-text builder, the model libraries' locked
# versions) or which corpora are embedded (the history manifests), and
# must not change with unrelated code or dependencies.
set -euo pipefail

root="$(cd "$(dirname "$0")/../.." && pwd)"
fail=0
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT

fresh() {
  rm -rf "$work/repo"
  mkdir -p "$work/repo/scripts" "$work/repo/crates/codecite-core/src/store" "$work/repo/evals/history"
  cp "$root/scripts/describe-cache-key.sh" "$work/repo/scripts/"
  cp -R "$root/crates/codecite-embed" "$work/repo/crates/"
  cp "$root/crates/codecite-core/src/store/embedding.rs" "$root/crates/codecite-core/src/store/search.rs" \
    "$work/repo/crates/codecite-core/src/store/"
  cp -R "$root/evals/history/codecite" "$work/repo/evals/history/"
  cp "$root/Cargo.lock" "$work/repo/"
}

key() { "$work/repo/scripts/describe-cache-key.sh"; }

# expect <name> <changes|same> <edit command>
expect() {
  local name="$1" want="$2" edit="$3" before after
  fresh
  before="$(key)"
  (cd "$work/repo" && eval "$edit")
  after="$(key)"
  if [[ "$want" == changes && "$before" == "$after" ]] || [[ "$want" == same && "$before" != "$after" ]]; then
    echo "FAIL: $name: want the key to be $want ($before -> $after)"
    fail=1
  else
    echo "ok: $name"
  fi
}

expect "the key is stable" same 'true'
expect "the embedding crate's code" changes 'echo "// pooling" >>crates/codecite-embed/src/embed.rs'
expect "the model pins" changes 'sed -i "0,/sha256: \"0/s//sha256: \"1/" crates/codecite-embed/src/model.rs; echo "// pin" >>crates/codecite-embed/src/model.rs'
expect "the embed-text builder" changes 'sed -i "s/MAX_EMBED_CHARS: usize = 2000/MAX_EMBED_CHARS: usize = 1000/" crates/codecite-core/src/store/embedding.rs'
expect "a history manifest" changes 'echo "# moved" >>evals/history/codecite/manifest.toml'
expect "candle's locked version" changes 'awk "/^name = \"candle-core\"/{f=1} f&&/^version/{sub(/\"$/,\".1\\\"\");f=0} 1" Cargo.lock >l && mv l Cargo.lock'
expect "an unrelated locked dependency" same 'awk "/^name = \"serde_json\"/{f=1} f&&/^version/{sub(/\"$/,\".1\\\"\");f=0} 1" Cargo.lock >l && mv l Cargo.lock'
expect "unrelated search code" same 'echo "// ranking" >>crates/codecite-core/src/store/search.rs'

fresh
rm "$work/repo/crates/codecite-core/src/store/embedding.rs"
if key >/dev/null 2>&1; then
  echo "FAIL: a missing input must fail the key"
  fail=1
else
  echo "ok: a missing input fails"
fi

exit "$fail"
