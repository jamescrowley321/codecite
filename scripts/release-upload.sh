#!/usr/bin/env bash
# Creates or finishes the GitHub Release for $TAG from the files in dist/:
# the archives, their SBOMs and the SHA256SUMS the release job wrote. Run by
# the release job in .github/workflows/release.yml with TAG, VERSION,
# GITHUB_REPOSITORY and GH_TOKEN set; tested by
# scripts/tests/release-upload.test.sh.
#
# A re-run after the release was created, say when an upload failed,
# finishes it instead of failing on the existing release:
# - a draft, which is how release-please makes every release, has every asset
#   replaced and is then published (a fork's stays a draft);
# - a published release never has an asset changed. Its existing assets are
#   downloaded and compared byte for byte with this run's files, SHA256SUMS
#   included, and the missing ones go up only when all of them match. That
#   holds for "Re-run failed jobs" while the build artifacts last (90 days).
#   Rebuilt archives are not byte-identical, so after that the job refuses
#   and the fix is a new version. An asset an interrupted upload left in a
#   state other than `uploaded` was never served; it counts as missing, and
#   is deleted before the missing ones go up.
# Only "release not found" from `gh release view` means there is no release;
# any other failure (auth, rate limit, network) stops the job.
set -euo pipefail

: "${TAG:?}" "${VERSION:?}" "${GITHUB_REPOSITORY:?}"
repo=(--repo "$GITHUB_REPOSITORY")

shopt -s nullglob
# Only the files the release job builds, never a stray file in dist/.
files=(dist/*.tar.gz dist/*.spdx.json)
if ((${#files[@]} == 0)); then
  echo "::error::No files in dist/ to release"
  exit 1
fi
if [[ ! -f dist/SHA256SUMS ]]; then
  echo "::error::No dist/SHA256SUMS to release"
  exit 1
fi
files+=(dist/SHA256SUMS)

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

view_err="$tmp/view.err"
if ! existing="$(gh release view "$TAG" "${repo[@]}" --json isDraft,assets 2>"$view_err")"; then
  if [[ "$(cat "$view_err")" != "release not found" ]]; then
    echo "::error::Could not read release $TAG: $(tr '\n' ' ' <"$view_err")"
    exit 1
  fi
  flags=()
  if [[ "$GITHUB_REPOSITORY" != jamescrowley321/codecite ]]; then
    flags+=(--draft)
  fi
  if [[ "$VERSION" == *-* ]]; then
    flags+=(--prerelease)
  fi
  gh release create "$TAG" "${files[@]}" "${repo[@]}" \
    --verify-tag \
    --title "codecite $VERSION" \
    --generate-notes \
    "${flags[@]}"
  exit 0
fi

if [[ "$(jq -r '.isDraft' <<<"$existing")" == true ]]; then
  echo "Release $TAG exists as a draft; replacing its assets"
  gh release upload "$TAG" "${files[@]}" "${repo[@]}" --clobber
  if [[ "$GITHUB_REPOSITORY" == jamescrowley321/codecite ]]; then
    flags=(--draft=false)
    if [[ "$VERSION" == *-* ]]; then
      flags+=(--prerelease)
    fi
    gh release edit "$TAG" "${repo[@]}" "${flags[@]}"
  fi
  exit 0
fi

missing=()
incomplete=()
differing=()
for file in "${files[@]}"; do
  name="$(basename "$file")"
  state="$(jq -r --arg n "$name" 'first(.assets[] | select(.name == $n) | .state) // ""' <<<"$existing")"
  if [[ -z "$state" ]]; then
    missing+=("$file")
    continue
  fi
  if [[ "$state" != uploaded ]]; then
    incomplete+=("$name")
    missing+=("$file")
    continue
  fi
  gh release download "$TAG" "${repo[@]}" --pattern "$name" --dir "$tmp"
  if ! cmp -s "$file" "$tmp/$name"; then
    differing+=("$name")
  fi
done

if ((${#differing[@]} > 0)); then
  echo "::error::Release $TAG is published and these assets differ from the files this run built: ${differing[*]}. A published asset never changes, and rebuilt archives are not byte-identical, so nothing was uploaded. Bump the version and tag a new version instead."
  exit 1
fi
if ((${#missing[@]} == 0)); then
  echo "Release $TAG is published with every asset; nothing to do"
  exit 0
fi
for name in "${incomplete[@]}"; do
  echo "Deleting $name, left incomplete by an interrupted upload"
  gh release delete-asset "$TAG" "$name" "${repo[@]}" --yes
done
echo "Release $TAG is published and its assets match this run; uploading the missing ones: ${missing[*]}"
gh release upload "$TAG" "${missing[@]}" "${repo[@]}"
