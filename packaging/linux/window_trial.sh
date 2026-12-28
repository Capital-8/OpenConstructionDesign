#!/bin/sh
# Trial, not for main: the real window on Xvfb (it has no DRI3), with llvmpipe and with a virtual card
# (virgl through virgl_test_server). usage: window_trial.sh <label> <dir with ddc-app> <out dir>
set -u
label=$1; bin=$(realpath "$2"); out=$(mkdir -p "$3" && realpath "$3")
export VK_DRIVER_FILES=/nonexistent VK_ICD_FILENAMES=/nonexistent
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME WAYLAND_DISPLAY
Xvfb :99 -screen 0 1280x800x24 > "$out/$label.xvfb" 2>&1 & x=$!
sleep 3
echo "$label: DRI3 extension lines: $(DISPLAY=:99 xdpyinfo | grep -c DRI3)" | tee -a "$out/summary.txt"
env DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe virgl_test_server --use-egl-surfaceless > "$out/$label.virgl" 2>&1 & v=$!
sleep 2
kill -0 $v 2>/dev/null || echo "$label: virgl_test_server did not stay up" | tee -a "$out/summary.txt"
run() { # name, env assignments, app args, start rung to seed
  name="$label-$1"; home=$(mktemp -d)
  # the program keeps its state under HOME/.config/ddc-editor
  if [ -n "${4:-}" ]; then mkdir -p "$home/.config/ddc-editor" && echo "$4" > "$home/.config/ddc-editor/gfx_safe.txt"; fi
  env HOME="$home" DISPLAY=:99 $2 "$bin/ddc-app" --lang en $3 > "$out/$name.log" 2>&1 & a=$!
  sleep 60
  DISPLAY=:99 import -window root "$out/$name.png"
  alive=no; kill -0 $a 2>/dev/null && alive=yes
  echo "$name: colours=$(identify -format %k "$out/$name.png") alive=$alive | $(grep -E 'ok  |recovery|window failed|virtual graphics|fatal|lost connection' "$out/$name.log" | cut -c1-120 | tail -3 | tr '\n' ' ')" | tee -a "$out/summary.txt"
  pkill -f "$bin/ddc-app"; wait $a 2>/dev/null; sleep 2
}
virtual="LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=virpipe"
run plain            ""          ""
run plain-one-sample ""          "" "rung=1"
run safe             ""          --safe-graphics
run virgl            "$virtual"  ""
run virgl-safe       "$virtual"  --safe-graphics
run virgl-workaround "LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe" --safe-graphics
kill $v $x 2>/dev/null
