#!/bin/sh
# Trial, not for main: the real window on Xvfb, with and without DRI3 and with a virtual card (virgl
# through virgl_test_server). usage: window_trial.sh <label> <dir with ddc-app> <out dir>
set -u
label=$1; bin=$(realpath "$2"); out=$(mkdir -p "$3" && realpath "$3")
export VK_DRIVER_FILES=/nonexistent VK_ICD_FILENAMES=/nonexistent
run() { # name, xvfb args, env assignments, app args
  name="$label-$1"; home=$(mktemp -d)
  Xvfb :99 -screen 0 1280x800x24 $2 > "$out/$name.xvfb" 2>&1 & x=$!
  sleep 3
  env DISPLAY=:99 LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe virgl_test_server > "$out/$name.virgl" 2>&1 & v=$!
  sleep 2
  env HOME="$home" DISPLAY=:99 $3 "$bin/ddc-app" --lang en $4 > "$out/$name.log" 2>&1 & a=$!
  sleep 60
  DISPLAY=:99 import -window root "$out/$name.png"
  colors=$(identify -format %k "$out/$name.png")
  alive=no; kill -0 $a 2>/dev/null && alive=yes
  echo "$name: colours=$colors alive=$alive | $(grep -E 'ok  |window failed|virtual graphics|fatal' "$out/$name.log" | tail -3 | tr '\n' ' ')" | tee -a "$out/summary.txt"
  pkill -f "$bin/ddc-app"; kill $v $x 2>/dev/null; wait 2>/dev/null; sleep 2
}
virtual="LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=virpipe"
run plain-dri3       ""                  ""         ""
run plain-nodri3     "-extension DRI3"   ""         ""
run virgl-dri3       ""                  "$virtual" ""
run virgl-nodri3     "-extension DRI3"   "$virtual" ""
run virgl-safe       "-extension DRI3"   "$virtual" --safe-graphics
run virgl-workaround "-extension DRI3"   "LIBGL_ALWAYS_SOFTWARE=1 GALLIUM_DRIVER=llvmpipe" --safe-graphics
