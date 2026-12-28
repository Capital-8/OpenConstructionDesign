#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Source of the libraries under the LGPL in the AppImage runtime, to attach to the same release.
# usage: appimage_sources.sh <out.tar.gz>
set -eu
out=$(realpath -m "$1")
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
mkdir "$work/src"; cd "$work/src"
# the runtime, its libfuse patch and build scripts, at the commit of release 20251108
git -c init.defaultBranch=x init -q ../git
git -C ../git fetch -q --depth 1 https://github.com/AppImage/type2-runtime.git dd6cebedcbddde9c82f89b011e8e1d40b6e43868
git -C ../git archive --prefix=type2-runtime-20251108/ -o "$work/src/type2-runtime-20251108.tar" FETCH_HEAD
fetch() { # <url> <sha256> <file>
  curl -fsSL --retry 3 -o "$3" "$1"
  echo "$2  $3" | sha256sum -c - >/dev/null || { echo "checksum of $1 differs"; exit 1; }
}
fetch https://github.com/libfuse/libfuse/releases/download/fuse-3.15.0/fuse-3.15.0.tar.xz 70589cfd5e1cff7ccd6ac91c86c01be340b227285c5e200baa284e401eea2ca0 fuse-3.15.0.tar.xz
fetch https://github.com/vasi/squashfuse/archive/0.5.2.tar.gz db0238c5981dabbd80ee09ae15387f390091668ca060a7bc38047912491443d3 squashfuse-0.5.2.tar.gz
tar -czf "$out" .
