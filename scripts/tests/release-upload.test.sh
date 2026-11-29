#!/usr/bin/env bash
# Tests for scripts/release-upload.sh with a stub `gh` on PATH. The stub
# serves a release from a fixture directory instead of GitHub: `view` lists
# its files, `download` copies one, and `create` and `upload` log their
# arguments.
# Each case's checks are a single-quoted string that `expect` evals after the
# run, so they expand late (SC2016) and call the helpers indirectly (SC2329).
# shellcheck disable=SC2016,SC2329
set -euo pipefail

script="$(cd "$(dirname "$0")/.." && pwd)/release-upload.sh"
fail=0

stub="$(mktemp -d)"
trap 'rm -rf "$stub"' EXIT
cat >"$stub/gh" <<'STUB'
#!/usr/bin/env bash
# $RELEASE is the release's asset directory; it holds .draft for a draft and
# is missing when there is no release. Every call is logged to $GH_LOG.
set -euo pipefail
echo "$*" >>"$GH_LOG"
[[ "$1" == release ]] || exit 2
case "$2" in
  view)
    [[ -d "$RELEASE" ]] || { echo "release not found" >&2; exit 1; }
    draft=false
    [[ -e "$RELEASE/.draft" ]] && draft=true
    find "$RELEASE" -maxdepth 1 -type f ! -name .draft -printf '%f\n' |
      jq -R . | jq -s --argjson d "$draft" '{isDraft: $d, assets: map({name: .})}'
    ;;
  download)
    shift 2
    pattern="" dir=""
    while (($#)); do
      case "$1" in
        --pattern) pattern="$2"; shift 2 ;;
        --dir) dir="$2"; shift 2 ;;
        *) shift ;;
      esac
    done
    cp "$RELEASE/$pattern" "$dir/"
    ;;
  upload | create) ;;
  *) exit 2 ;;
esac
STUB
chmod +x "$stub/gh"

files=(codecite-1.0.0-x86_64-unknown-linux-gnu.tar.gz
  codecite-1.0.0-x86_64-unknown-linux-gnu.spdx.json SHA256SUMS)
archive="${files[0]}"

# setup <release state>: a fresh case directory with this run's dist/ and a
# release that is one of: none, draft, published, empty (published, no assets).
setup() {
  case_dir="$(mktemp -d)"
  mkdir "$case_dir/dist"
  for f in "${files[@]}"; do echo "built $f" >"$case_dir/dist/$f"; done
  release="$case_dir/release"
  case "$1" in
    none) ;;
    empty) mkdir "$release" ;;
    draft | published)
      mkdir "$release"
      cp "$case_dir/dist/"* "$release/"
      if [[ "$1" == draft ]]; then touch "$release/.draft"; fi
      ;;
  esac
  : >"$case_dir/gh.log"
}

# run <version> [repository]: run the script in the case directory; sets
# status, out (stdout and stderr) and calls (the stub's log).
run() {
  status=0
  out="$(cd "$case_dir" && PATH="$stub:$PATH" RELEASE="$release" GH_LOG="$case_dir/gh.log" \
    TAG="v$1" VERSION="$1" GITHUB_REPOSITORY="${2:-jamescrowley321/codecite}" \
    "$script" 2>&1)" || status=$?
  calls="$(cat "$case_dir/gh.log")"
}

# expect <name> <condition...>: report one case.
expect() {
  local name="$1"
  shift
  if "$@"; then
    echo "ok: $name"
  else
    echo "FAIL: $name (status $status)"
    echo "  output: $out"
    echo "  gh calls: $calls"
    fail=1
  fi
  rm -rf "$case_dir"
}

has() { grep -qE -- "$1" <<<"$calls"; }
lacks() { ! grep -qE -- "$1" <<<"$calls"; }
says() { grep -qF -- "$1" <<<"$out"; }
# all_files <verb>: one `gh release <verb>` call names every dist/ file.
all_files() {
  local f
  for f in "${files[@]}"; do has "^release $1 v[^ ]+ .*dist/$f( |$)" || return 1; done
}

setup none
run 1.0.0
expect "no release: create with every file" eval '[[ $status == 0 ]] &&
  all_files create && has "--verify-tag" &&
  lacks "--draft" && lacks "--prerelease" && lacks "^release upload"'

setup none
run 1.0.0-rc.1 someone/codecite
expect "no release on a fork, rc: draft prerelease" eval '[[ $status == 0 ]] &&
  has "^release create .*--draft" && has "^release create .*--prerelease"'

setup draft
echo "rebuilt" >"$case_dir/dist/$archive"
run 1.0.0
expect "draft: replace every asset" eval '[[ $status == 0 ]] &&
  all_files upload && has "--clobber" && lacks "^release create"'

setup published
run 1.0.0
expect "published, all identical: nothing to do" eval '[[ $status == 0 ]] && lacks "^release (upload|create)"'

setup published
rm "$release/$archive"
run 1.0.0
expect "published, archive missing: upload only it" eval '[[ $status == 0 ]] &&
  has "^release upload v1.0.0 dist/$archive --repo" && lacks "SHA256SUMS --repo" && lacks "--clobber"'

setup published
rm "$release/SHA256SUMS"
echo "rebuilt" >"$case_dir/dist/$archive"
run 1.0.0
expect "published, archive differs: refuse" eval '[[ $status == 1 ]] &&
  lacks "^release (upload|create)" && says "$archive" && says "new version"'

setup published
rm "$release/$archive"
echo "other sums" >"$case_dir/dist/SHA256SUMS"
run 1.0.0
expect "published, SHA256SUMS differs: refuse" eval '[[ $status == 1 ]] &&
  lacks "^release (upload|create)" && says "SHA256SUMS" && says "new version"'

setup empty
run 1.0.0
expect "published, no assets: upload every file" eval '[[ $status == 0 ]] &&
  all_files upload && lacks "--clobber"'

exit "$fail"
