#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only

# Acceptance of a packaged Linux build: unpacks the .tar.gz and drives the programs in it, no window.
# Needs a Vulkan driver (mesa-vulkan-drivers is enough). usage: accept.sh <package.tar.gz>
set -eu
pkg=$(realpath "$1")
# resolved here: the run happens in a temporary folder
keep=${ACCEPT_OUT:+$(realpath -m "$ACCEPT_OUT")}
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
mkdir "$work/home" "$work/run"
export HOME="$work/home"
unset DISPLAY WAYLAND_DISPLAY XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
tar -C "$work" -xzf "$pkg"
app=$(echo "$work"/OpenConstructionDesign-*)
for f in ddc ddc-app LICENSE THIRD_PARTY_LICENSES.txt; do
  [ -s "$app/$f" ] || { echo "FAIL: $f is not in the package"; exit 1; }
done
if ldd "$app/ddc" "$app/ddc-app" | grep "not found"; then echo "FAIL: missing libraries"; exit 1; fi
"$app/ddc" --version

cd "$work/run"
cat > accept.txt <<'STEPS'
size 1280x800
lang en
sample-demo house
fit
assert walls >=4
assert doors >=1
save house.ddc
mark saved
open house.ddc
assert same saved
shot house.png
STEPS
timeout 900 "$app/ddc-app" --ui-shot accept.txt
# a blank frame packs to a few KB
[ "$(wc -c < house.png)" -gt 30000 ] || { echo "FAIL: the picture of the editor is blank"; exit 1; }

timeout 300 "$app/ddc" open house.ddc --export ifc house.ifc --export glb house.glb
grep -q IFCWALL house.ifc || { echo "FAIL: no walls in the IFC"; exit 1; }
[ "$(head -c 4 house.glb)" = glTF ] || { echo "FAIL: house.glb is not a binary glTF"; exit 1; }
if [ -n "$keep" ]; then mkdir -p "$keep" && cp house.png house.ifc "$keep/"; fi
echo "accept: ok"
