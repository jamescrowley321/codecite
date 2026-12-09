#!/usr/bin/env bash
# Prove the changed tree builds, as kernel review would require: x86_64
# defconfig, vmlinux and modules, warnings as errors (the kernel's default
# CONFIG_WERROR). Runs in a container, since the host lacks the kernel's
# build tools; the container reads the tree prepare.sh staged in
# evals/inspect/build/project and writes objects to evals/inspect/build/kout,
# both git-ignored. Rancher Desktop's VM shares only $HOME, which the
# worktree is under.
#
#   evals/inspect/prepare.sh linux-questions && evals/tasks/linux-questions/build.sh
set -euo pipefail
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
BUILD="$(cd "$HERE/../../inspect" && pwd)/build"
[[ -f "$BUILD/project/Makefile" ]] || { echo "build.sh: no staged tree; run inspect/prepare.sh linux-questions first" >&2; exit 2; }
docker build -q -t codecite-kbuild -f "$HERE/build.Dockerfile" "$HERE" >/dev/null
mkdir -p "$BUILD/kout"
docker run --rm -u "$(id -u):$(id -g)" -v "$BUILD/project:/src:ro" -v "$BUILD/kout:/out" -w /src codecite-kbuild \
  bash -c 'make O=/out -s defconfig && make O=/out -s -j"$(nproc)" -k vmlinux modules' >"$BUILD/kbuild.log" 2>&1 \
  && { echo "build.sh: the changed tree builds"; exit 0; }
grep -E "error|warning:" "$BUILD/kbuild.log" | grep -v "Clock skew" | head -40 >&2
echo "build.sh: the changed tree does not build; the log is $BUILD/kbuild.log" >&2
exit 1
