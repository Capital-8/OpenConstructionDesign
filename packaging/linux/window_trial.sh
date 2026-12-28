#!/bin/sh
# Trial, not for main: the real window on Xvfb (no DRI3, no Vulkan), one difference per start, three
# fresh starts each. usage: window_trial.sh <out dir> <name=dir with ddc-app>...
set -u
out=$(mkdir -p "$1" && realpath "$1"); shift
export VK_DRIVER_FILES=/nonexistent VK_ICD_FILENAMES=/nonexistent
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME WAYLAND_DISPLAY
Xvfb :99 -screen 0 1280x800x24 > "$out/xvfb.txt" 2>&1 & x=$!
sleep 3
echo "DRI3 lines in xdpyinfo: $(DISPLAY=:99 xdpyinfo | grep -c DRI3)" | tee -a "$out/summary.txt"
env DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe virgl_test_server --use-egl-surfaceless > "$out/virgl.txt" 2>&1 & v=$!
sleep 2
kill -0 $v 2>/dev/null || echo "virgl_test_server did not stay up" | tee -a "$out/summary.txt"
run() { # name, binary dir, env assignments
  for n in 1 2 3; do
    name="$1-$n"; home=$(mktemp -d)
    env HOME="$home" DISPLAY=:99 $3 "$2/ddc-app" --lang en > "$out/$name.log" 2>&1 & a=$!
    sleep 45
    DISPLAY=:99 import -window root "$out/$name.png"
    alive=no; kill -0 $a 2>/dev/null && alive=yes
    adapter=$(grep -E ' ok  ' "$out/$name.log" | tail -1 | sed 's/.*→ //' | cut -c1-70)
    echo "$name: colours=$(identify -format %k "$out/$name.png") alive=$alive adapter=$adapter $(grep -cE 'recovery start|one sample|virtual graphics|lost connection' "$out/$name.log") notes" | tee -a "$out/summary.txt"
    pkill -f "$2/ddc-app"; wait $a 2>/dev/null; sleep 2
  done
}
for v_ in "$@"; do
  run "${v_%%=*}" "$(realpath "${v_#*=}")" ""
done
for v_ in "$@"; do
  run "virgl-${v_%%=*}" "$(realpath "${v_#*=}")" "LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=virpipe"
done
kill $v $x 2>/dev/null
