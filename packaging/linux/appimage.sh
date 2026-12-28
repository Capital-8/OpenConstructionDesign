#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# AppImage from a built Linux .tar.gz, on a machine of the same architecture.
# usage: appimage.sh <package.tar.gz> <version> <out.AppImage>
set -eu
pkg=$(realpath "$1"); ver=$2; out=$(realpath -m "$3")
here=$(cd "$(dirname "$0")" && pwd)
arch=$(uname -m)
case $arch in
  x86_64) tool_sum=ed4ce84f0d9caff66f50bcca6ff6f35aae54ce8135408b3fa33abfc3cb384eb0; run_sum=2fca8b443c92510f1483a883f60061ad09b46b978b2631c807cd873a47ec260d ;;
  aarch64) tool_sum=f0837e7448a0c1e4e650a93bb3e85802546e60654ef287576f46c71c126a9158; run_sum=00cbdfcf917cc6c0ff6d3347d59e0ca1f7f45a6df1a428a0d6d8a78664d87444 ;;
  *) echo "no AppImage for $arch"; exit 1 ;;
esac
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
fetch() { # <url> <sha256> <file>
  curl -fsSL --retry 3 -o "$3" "$1"
  echo "$2  $3" | sha256sum -c - >/dev/null || { echo "checksum of $1 differs"; exit 1; }
}
fetch "https://github.com/AppImage/appimagetool/releases/download/1.9.1/appimagetool-$arch.AppImage" "$tool_sum" "$work/appimagetool"
fetch "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-$arch" "$run_sum" "$work/runtime"
chmod +x "$work/appimagetool"

mkdir "$work/src"; tar -C "$work/src" -xzf "$pkg"
src=$(echo "$work"/src/*)
dir=$work/AppDir
mkdir -p "$dir/usr/bin" "$dir/usr/share/doc/openconstructiondesign"
cp "$src/ddc-app" "$src/ddc" "$dir/usr/bin/"
for f in "$src"/*; do
  case ${f##*/} in ddc|ddc-app) ;; *) cp "$f" "$dir/usr/share/doc/openconstructiondesign/" ;; esac
done
cp "$here/APPIMAGE-NOTICE.txt" "$dir/usr/share/doc/openconstructiondesign/"
cp -r "$here/appimage-licenses" "$dir/usr/share/doc/openconstructiondesign/appimage-runtime-licenses"
cp "$here/openconstructiondesign.desktop" "$dir/"
cp "$here/../../crates/app/data/brand/design-appicon-512.svg" "$dir/openconstructiondesign.svg"
cp "$here/AppRun" "$dir/AppRun"
chmod +x "$dir/AppRun"

# the build machine needs no FUSE this way
APPIMAGE_EXTRACT_AND_RUN=1 ARCH=$arch VERSION=$ver "$work/appimagetool" --no-appstream \
  --runtime-file "$work/runtime" "$dir" "$out"
