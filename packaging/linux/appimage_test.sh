#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Starts a built AppImage on a clean machine with a Vulkan driver, no window.
# usage: appimage_test.sh <file.AppImage>
set -eu
img=$(realpath "$1")
work=$(mktemp -d); trap 'rm -rf "$work"' EXIT
mkdir "$work/home"; export HOME="$work/home"
unset DISPLAY WAYLAND_DISPLAY XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
chmod +x "$img"
cd "$work"
"$img" ddc --version
printf '%s\n' 'size 1280x800' 'lang en' 'sample-demo house' 'fit' 'assert walls >=4' \
  'save house.ddc' 'mark saved' 'open house.ddc' 'assert same saved' 'shot house.png' > accept.txt
timeout 900 "$img" --ui-shot accept.txt
[ "$(wc -c < house.png)" -gt 30000 ] || { echo "FAIL: the picture of the editor is blank"; exit 1; }
timeout 300 "$img" ddc open house.ddc --export ifc house.ifc
grep -q IFCWALL house.ifc || { echo "FAIL: no walls in the IFC"; exit 1; }
# without FUSE the same file still starts
"$img" --appimage-extract-and-run ddc --version
echo "appimage: ok"
