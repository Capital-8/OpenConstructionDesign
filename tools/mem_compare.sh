#!/bin/bash
# Run-only: exports of the 2.1.3 tree (BASE) and of this one, from one generated project.
set -euo pipefail
BASE=a5fd4a5d7
ROOT=$PWD; W=/tmp/cmp; mkdir -p "$W"  # beside temp_dir: the kept project is renamed there
exes() { # $1 = tree, $2 = target dir, rest = cargo selection
  local tree=$1 target=$2; shift 2
  (cd "$tree" && CARGO_TARGET_DIR=$target cargo test --release --locked --no-run --message-format=json -p ddc-io "$@") |
    python3 -c 'import json,sys
for l in sys.stdin:
    m = json.loads(l) if l.startswith("{") else {}
    if m.get("reason") == "compiler-artifact" and m.get("executable") and m["profile"]["test"]:
        print(m["target"]["name"], m["executable"])'
}
exes "$ROOT" "$ROOT/target" --lib --test mem_compare > "$W/fix.exe"
git worktree add -f "$W/base" $BASE
cp crates/io/tests/mem_compare.rs "$W/base/crates/io/tests/"
exes "$W/base" "$W/target-base" --test mem_compare > "$W/base.exe"
io=$(awk '$1=="ddc_io"{print $2}' "$W/fix.exe")
fix=$(awk '$1=="mem_compare"{print $2}' "$W/fix.exe")
base=$(awk '$1=="mem_compare"{print $2}' "$W/base.exe")
DDC_SPEED_DDC=$W/src.ddc "$io" --ignored --nocapture speed_bench_big_ddc
CMP_SRC=$W/src.ddc CMP_DDC=$W/cmp.ddc "$fix" --ignored --nocapture --exact cmp_make
: > "$W/figures.txt"
for n in 1 2 3; do
  for side in base fix; do
    for what in ifc csv; do
      exe=$base; [ $side = fix ] && exe=$fix
      cp "$W/cmp.ddc" "$W/run.ddc"
      CMP_DDC=$W/run.ddc CMP_WHAT=$what CMP_OUT=$W/$side.$what /usr/bin/time -f "%M" -o "$W/rss" \
        "$exe" --ignored --nocapture --exact cmp_export > "$W/out"
      secs=$(grep -o 'secs=[0-9.]*' "$W/out" | cut -d= -f2)
      echo "$side $what $n $secs $(cat "$W/rss")" | tee -a "$W/figures.txt"
      rm -f "$W/run.ddc"
    done
  done
done
cp "$W/figures.txt" mem_compare.txt
python3 - "$W" <<'PY' | tee -a mem_compare.txt
import hashlib, statistics, sys
w = sys.argv[1]
rows = [l.split() for l in open(w + "/figures.txt")]
med = lambda s, k, i: statistics.median(float(r[i]) for r in rows if r[0] == s and r[1] == k)
bad = []
for what in ("ifc", "csv"):
    a, b = (open(f"{w}/{s}.{what}", "rb").read() for s in ("base", "fix"))
    if what == "ifc":  # the header line carries the time of writing
        a, b = (b"\n".join(l for l in x.split(b"\n") if not l.startswith(b"FILE_NAME")) for x in (a, b))
    print(f"{what}: bytes {len(a)} / {len(b)}, same={a == b}, sha256 {hashlib.sha256(b).hexdigest()[:16]}")
    t0, t1 = med("base", what, 3), med("fix", what, 3)
    print(f"{what}: median secs {t0:.3f} -> {t1:.3f} ({(t1 / t0 - 1) * 100:+.1f}%), "
          f"peak MB {med('base', what, 4) / 1024:.0f} -> {med('fix', what, 4) / 1024:.0f}")
    if a != b:
        bad.append(f"{what} bytes differ")
    if what == "ifc" and t1 > t0 * 1.05:
        bad.append("ifc export more than 5 % slower")
    for x in (b"Pset_Gone",):
        assert x not in b or what == "csv", "a row of an element that is not exported was written"
    assert "Стена-".encode() in b or b"\\X2\\" in b, "non-Latin text is in the file"
print("FAILED: " + "; ".join(bad) if bad else "OK")
sys.exit(1 if bad else 0)
PY
