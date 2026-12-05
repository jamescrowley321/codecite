# Keep `SHA256SUMS` consistent when repairing a published release (#245) — plan

**Goal:** a re-run of the release job never leaves a published GitHub
Release whose `SHA256SUMS` disagrees with its archives. Before it adds any
asset to a published release, the job downloads the assets that release
already has and refuses to upload unless each one is byte-identical to the
file this run built, `SHA256SUMS` included. On a refusal it says to cut a new
version. `docs/design.md` describes the repair path.

**Settled by the issue and `docs/design.md`:** the issue offers two
acceptable fixes; this plan takes the first (compare, then upload), in its
strict form. Within the 90-day artifact window a "Re-run failed jobs"
reuses the original artifacts, so every existing asset matches and the
missing ones go up. After it, "Re-run all jobs" rebuilds archives that are
not byte-reproducible, so any asset already published differs and the job
fails before uploading anything. A draft keeps today's behaviour: every
asset is replaced. No design question is open.

## Shape

- **One script, tested outside Actions.** The logic of the step "Create or
  update the GitHub Release" moves from inline YAML into
  `scripts/release-upload.sh`, run from the release job. It reads `TAG`,
  `VERSION` and `GITHUB_REPOSITORY` from the environment and the files in
  `dist/` (the archives, SBOMs and `SHA256SUMS` the Checksums step wrote).
  The release job gains an `actions/checkout` step
  (`persist-credentials: false`) so the script is on disk.
- **Published-release check.** For a published release:
  1. List its assets (`gh release view --json isDraft,assets`).
  2. For each local file whose name is already an asset, download that
     asset into a scratch directory (`gh release download "$TAG" --pattern
     <name> --dir <tmp>`) and `cmp` it with the local file.
  3. Any difference → `::error::` naming every differing asset, saying a
     published asset never changes and a rebuilt archive is not
     byte-identical, and telling the owner to bump the version and tag the
     next one. Exit 1 with nothing uploaded.
  4. Otherwise upload only the missing files, as today.

  An asset whose `state` is not `uploaded`, left by an interrupted upload,
  was never served: it is not downloaded, counts as missing, and is deleted
  (`gh release delete-asset`) just before the missing files go up, so a
  refusal still changes nothing. Only "release not found" from `gh release
  view` takes the create path; any other error (auth, rate limit, network)
  fails with `::error::`. The script releases only `dist/*.tar.gz`,
  `dist/*.spdx.json` and `dist/SHA256SUMS`, never a stray file in `dist/`.

  Comparing whole files covers both failure modes in the issue: a new
  `SHA256SUMS` next to the original archives differs from the published
  `SHA256SUMS`; a rebuilt archive next to the original `SHA256SUMS` makes
  the local `SHA256SUMS` differ (and, if the archive itself was published,
  the archive differs too). A published release with no assets has nothing
  to disagree with, so every file goes up.
- **Tests with a stub `gh`.** `scripts/tests/release-upload.test.sh` puts a
  fake `gh` first on `PATH`. The fake serves a release from a fixture
  directory (`view` prints JSON built from the files there plus an
  `isDraft` flag; `download` copies one file; `upload` and `create` log
  their arguments to a file). CI runs the test in the `changes` job beside
  `ci-docs-only.test.sh`, which already runs on every PR.

## Tasks

### Task 1 — failing tests for the upload script

Create `scripts/tests/release-upload.test.sh` (executable, `set -euo
pipefail`, same `ok:`/`FAIL:` reporting as `ci-docs-only.test.sh`). Cases:

1. No release → `gh release create` with every `dist/` file, `--verify-tag`,
   and `--draft` only when `GITHUB_REPOSITORY` isn't upstream; a `-rc.1`
   version adds `--prerelease`.
2. Draft release → `gh release upload --clobber` with every file.
3. Published, every asset present and identical → no upload, exit 0.
4. Published, archive missing, everything else identical → uploads only that
   archive.
5. Published, `SHA256SUMS` missing, a published archive differs from the
   local one → exit 1, no upload, error names the archive.
6. Published, an archive missing, published `SHA256SUMS` differs from the
   local one (the rebuilt-archive case) → exit 1, no upload, error names
   `SHA256SUMS` and says to cut a new version.
7. Published with no assets → uploads every file.

Run it: every case fails because the script doesn't exist.

> Learn: a stub on `PATH` (`PATH="$stub_dir:$PATH"`) is the shell's mock —
> the script calls `gh` by name, so the test decides what `gh` does without
> touching GitHub.

### Task 2 — `scripts/release-upload.sh`

Move the inline step's logic into the script, then add the published-release
check above. Use `mktemp -d` with a `trap 'rm -rf "$tmp"' EXIT` for
downloads; collect differing names in an array and report them all at once.
Run the Task 1 test until it passes; run `shellcheck` on both files if it is
installed.

> Learn: `cmp -s a b` exits 0 only when the bytes match, so it answers
> "identical?" directly; hashing both sides would say the same thing with
> more steps.

### Task 3 — wire the workflow and CI

- `release.yml` release job: add the pinned `actions/checkout` step
  (`persist-credentials: false`, the same SHA the other jobs use) before
  `download-artifact`, and replace the inline step body with
  `scripts/release-upload.sh`. Rewrite the step's comment and the build
  job's retention comment to describe the repair path: within 90 days a
  re-run fills in missing assets; after it, a published release refuses
  rebuilt files, and a draft takes them.
- `ci.yml` `changes` job: run `scripts/tests/release-upload.test.sh` after
  `ci-docs-only.test.sh`.
- Check the workflows still parse (`zizmor` if installed, else a YAML load).

### Task 4 — docs

- `docs/design.md`, the release paragraph (Architecture): replace "a
  published release only gets the assets it is missing, so a published asset
  never changes" with the repair path: the job first downloads the assets
  the release already has and compares them byte for byte with this run's
  files, `SHA256SUMS` included; it uploads the missing ones only when all
  match, which holds for "Re-run failed jobs" within the 90-day artifact
  window. Rebuilt archives are not byte-reproducible, so after the window
  a published release refuses them and the fix is a new version.
- `docs/usage.md` Releases: check nothing there contradicts this; change
  only if it does.

### Task 5 — gates

`cargo fmt --check`, `cargo clippy --workspace --all-targets --locked -- -D
warnings`, `cargo test --workspace --locked`, `cargo deny check`, plus both
script tests. No Rust, indexing, search or CLI output changes, so the
history benchmark does not apply.
