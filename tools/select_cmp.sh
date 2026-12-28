#!/bin/bash
# Run-only: the selection figures of the 2.1.3 tree (BASE) and of this one, alternating, one machine.
set -euo pipefail
BASE=a5fd4a5d7
ROOT=$PWD; W=/tmp/sel; mkdir -p "$W"
exe() { # $1 = tree, $2 = name, $3 = target dir (one per tree: equal crate hashes would share the build): build the app's test binary and keep a copy
  local path
  path=$( (cd "$1" && CARGO_TARGET_DIR=$3 cargo test --release --locked --no-run --message-format=json -p ddc-app --lib) |
    python3 -c 'import json,sys
for l in sys.stdin:
    m = json.loads(l) if l.startswith("{") else {}
    if m.get("reason") == "compiler-artifact" and m.get("executable") and m["profile"]["test"]:
        print(m["executable"])' | tail -n 1)
  cp "$path" "$W/bin-$2"
}
git worktree add -f "$W/base" $BASE
cp crates/app/src/elem/select_cmp.rs "$W/base/crates/app/src/elem/"
printf '#[cfg(test)]\nmod select_cmp;\n' >> "$W/base/crates/app/src/elem/mod.rs"
exe "$W/base" base "$W/target-base"
exe "$ROOT" fix "$ROOT/target"
if cmp -s "$W/bin-base" "$W/bin-fix"; then echo "both builds are one binary"; exit 1; fi
export APPDATA=$W/appdata XDG_DATA_HOME=$W/appdata CMP_DDC=$W/cmp.ddc
"$W/bin-fix" --ignored --nocapture --exact elem::select_cmp::cmp_make
: > "$W/figures.txt"
for n in 1 2 3 4 5 6 7 8 9; do
  for side in base fix; do
    cp "$W/cmp.ddc" "$W/run.ddc"
    CMP_DDC=$W/run.ddc "$W/bin-$side" --ignored --nocapture --exact elem::select_cmp::cmp_select > "$W/out" || { cat "$W/out"; exit 1; }
    grep -o 'CMP fig .*' "$W/out" | awk -v s=$side -v n=$n '{print s, n, $3, $4}' | tee -a "$W/figures.txt"
    grep -o 'CMP selection .*' "$W/out"
    rm -f "$W/run.ddc"
  done
done
python3 - "$W/figures.txt" <<'PY' | tee select_cmp.txt
import statistics, sys
rows = [l.split() for l in open(sys.argv[1])]
for key in dict.fromkeys(r[2] for r in rows):
    a, b = (statistics.median(float(r[3]) for r in rows if r[0] == s and r[2] == key) for s in ("base", "fix"))
    print(f"SEL {key}: {a:.1f} -> {b:.1f} ms ({(b / a - 1) * 100:+.1f}%){' SLOWER' if b > a * 1.05 and b - a > 1 else ''}")
PY
