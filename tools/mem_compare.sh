#!/bin/bash
# Run-only: import and save-into-source of the 2.1.3 tree (BASE) and of this one, one 100k-wall project.
set -euo pipefail
BASE=a5fd4a5d7
ROOT=$PWD; W=/tmp/cmp; mkdir -p "$W"
exes() { # $1 = tree, $2 = target dir
  (cd "$1" && CARGO_TARGET_DIR=$2 cargo test --release --locked --no-run --message-format=json-render-diagnostics -p ddc-io --test mem_compare) |
    python3 -c 'import json,sys
for l in sys.stdin:
    m = json.loads(l) if l.startswith("{") else {}
    if m.get("reason") == "compiler-artifact" and m.get("executable") and m["target"]["name"] == "mem_compare":
        print(m["executable"])'
}
fix=$(exes "$ROOT" "$ROOT/target")
base=$fix
run() { # $1 = side, $2 = step, $3 = file it leaves; sets secs and rss
  local exe=$base; [ $1 = fix ] && exe=$fix
  CMP_DIR=${DIR:-$W} CMP_STEP=$2 CMP_OUT=$3 /usr/bin/time -f "%M" -o "$W/rss" \
    "$exe" --ignored --nocapture --exact cmp_step > "$W/out" || { tail -n 30 "$W/out"; exit 1; }
  secs=$(grep -o 'step=[a-z-]* secs=[0-9.]*' "$W/out" | cut -d= -f3); rss=$(cat "$W/rss")
}
# where save-into-source of one moved wall spends its time, and whether plain export does too
: > mem_compare.txt
for count in 25000 50000; do
  export CMP_N=$count
  DIR=$W/n$count; mkdir -p "$DIR"
  run fix gen "$W/unused"
  run fix import "$DIR/imported.ddc"
  cp "$DIR/imported.ddc" "$DIR/edited.run.ddc"
  CMP_EDIT=move run fix edit "$DIR/edited.run.ddc"
  for step in perf-export perf-patch; do
    run fix $step "$DIR/$step.ifc"
    echo "grow $count $step $secs $rss" | tee -a mem_compare.txt
    grep -o 'CMP .*' "$W/out" | tee -a mem_compare.txt || true
  done
done
