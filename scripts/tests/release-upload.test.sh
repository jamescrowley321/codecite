#!/usr/bin/env bash
# Tests for scripts/release-upload.sh with a stub `gh` on PATH. The stub
# serves a release from a fixture directory instead of GitHub: `view` lists
# its files, `download` copies one, and `create`, `upload` and `delete-asset`
# log their arguments, as does `edit`.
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
# is missing when there is no release. A marker .partial-<name> leaves asset
# <name> in the `starter` state an interrupted upload leaves. $VIEW_ERROR,
# when set, makes `view` fail with that message. Every call is logged to
# $GH_LOG.
set -euo pipefail
echo "$*" >>"$GH_LOG"
[[ "$1" == release ]] || exit 2
case "$2" in
  view)
    if [[ -n "${VIEW_ERROR:-}" ]]; then echo "$VIEW_ERROR" >&2; exit 1; fi
    [[ -d "$RELEASE" ]] || { echo "release not found" >&2; exit 1; }
    draft=false
    [[ -e "$RELEASE/.draft" ]] && draft=true
    find "$RELEASE" -maxdepth 1 -type f ! -name '.*' -printf '%f\n' |
      while read -r name; do
        state=uploaded
        [[ -e "$RELEASE/.partial-$name" ]] && state=starter
        jq -n --arg n "$name" --arg s "$state" '{name: $n, state: $s}'
      done | jq -s --argjson d "$draft" '{isDraft: $d, assets: .}'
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
  upload | create | delete-asset | edit) ;;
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
    VIEW_ERROR="${view_error:-}" \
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
expect "draft: replace every asset, then publish it" eval '[[ $status == 0 ]] &&
  all_files upload && has "--clobber" && lacks "^release create" &&
  [[ "$(tail -n 1 <<<"$calls")" == "release edit v1.0.0 "*"--draft=false"* ]]'

setup draft
run 1.0.0-rc.1
expect "draft, rc: publish it as a prerelease" eval '[[ $status == 0 ]] &&
  has "^release edit v1.0.0-rc.1 .*--draft=false.*--prerelease"'

setup draft
run 1.0.0 someone/codecite
expect "draft on a fork: stays a draft" eval '[[ $status == 0 ]] &&
  all_files upload && lacks "^release edit"'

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

view_error="HTTP 401: Bad credentials (https://api.github.com/graphql)"
setup none
run 1.0.0
view_error=""
expect "view fails for another reason: abort, create nothing" eval '[[ $status == 1 ]] &&
  lacks "^release (upload|create)" && says "::error::" && says "Bad credentials"'

setup published
echo "truncat" >"$release/$archive"
touch "$release/.partial-$archive"
run 1.0.0
expect "published, archive upload interrupted: replace only it" eval '[[ $status == 0 ]] &&
  has "^release delete-asset v1.0.0 $archive --repo .* --yes" &&
  has "^release upload v1.0.0 dist/$archive --repo" && lacks "--pattern $archive" &&
  lacks "SHA256SUMS --repo" && lacks "--clobber"'

setup published
touch "$release/.partial-$archive"
echo "other sums" >"$case_dir/dist/SHA256SUMS"
run 1.0.0
expect "published, archive interrupted but SHA256SUMS differs: refuse, delete nothing" eval '[[ $status == 1 ]] &&
  lacks "^release (upload|create|delete-asset)" && says "SHA256SUMS"'

setup none
echo "stray" >"$case_dir/dist/notes.txt"
run 1.0.0
expect "a stray file in dist/ is never released" eval '[[ $status == 0 ]] &&
  all_files create && lacks "notes.txt"'

setup none
rm "$case_dir/dist/SHA256SUMS"
run 1.0.0
expect "no SHA256SUMS in dist/: refuse" eval '[[ $status == 1 ]] &&
  lacks "^release" && says "SHA256SUMS"'

exit "$fail"
