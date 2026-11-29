#!/usr/bin/env bash
# Creates or finishes the GitHub Release for $TAG from the files in dist/:
# the archives, their SBOMs and the SHA256SUMS the release job wrote. Run by
# the release job in .github/workflows/release.yml with TAG, VERSION,
# GITHUB_REPOSITORY and GH_TOKEN set; tested by
# scripts/tests/release-upload.test.sh.
#
# A re-run after the release was created, say when an upload failed,
# finishes it instead of failing on the existing release:
# - a draft has every asset replaced;
# - a published release never has an asset changed. Its existing assets are
#   downloaded and compared byte for byte with this run's files, SHA256SUMS
#   included, and the missing ones go up only when all of them match. That
#   holds for "Re-run failed jobs" while the build artifacts last (90 days).
#   Rebuilt archives are not byte-identical, so after that the job refuses
#   and the fix is a new version.
set -euo pipefail

: "${TAG:?}" "${VERSION:?}" "${GITHUB_REPOSITORY:?}"
repo=(--repo "$GITHUB_REPOSITORY")

shopt -s nullglob
files=(dist/*)
if ((${#files[@]} == 0)); then
  echo "::error::No files in dist/ to release"
  exit 1
fi

if ! existing="$(gh release view "$TAG" "${repo[@]}" --json isDraft,assets 2>/dev/null)"; then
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
  exit 0
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
missing=()
differing=()
for file in "${files[@]}"; do
  name="$(basename "$file")"
  if ! jq -e --arg n "$name" 'any(.assets[]; .name == $n)' <<<"$existing" >/dev/null; then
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
echo "Release $TAG is published and its assets match this run; uploading the missing ones: ${missing[*]}"
gh release upload "$TAG" "${missing[@]}" "${repo[@]}"
