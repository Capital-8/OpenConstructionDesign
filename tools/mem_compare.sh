#!/bin/bash
# Run-only: import and save-into-source of the 2.1.3 tree (BASE) and of this one, one 100k-wall project.
set -euo pipefail
BASE=${CMP_BASE:-a5fd4a5d7}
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
cp "$fix" /tmp/cmp/fix.exe; fix=/tmp/cmp/fix.exe
git worktree add -f "$W/base" $BASE
cp crates/io/tests/mem_compare.rs "$W/base/crates/io/tests/"
cp crates/io/src/ifc/patch/mod.rs "$W/base/crates/io/src/ifc/patch/"  # the stage clock, same on both
base=$(exes "$W/base" "$W/target-base")
# a third tree, the repair on top of this one
if [ -n "${CMP_NEW:-}" ]; then
  git worktree add -f "$W/new" "$CMP_NEW"
  cp crates/io/tests/mem_compare.rs "$W/new/crates/io/tests/"
  cp crates/io/src/ifc/patch/mod.rs "$W/new/crates/io/src/ifc/patch/"
  new=$(exes "$W/new" "$ROOT/target")
  cp "$new" "$W/new.exe"; new=$W/new.exe
fi
run() { # $1 = side, $2 = step, $3 = file it leaves; sets secs and rss
  local exe=$base; [ $1 = fix ] && exe=$fix
  CMP_DIR=${DIR:-$W} CMP_STEP=$2 CMP_OUT=$3 /usr/bin/time -f "%M" -o "$W/rss" \
    "$exe" --ignored --nocapture --exact cmp_step > "$W/out" || { tail -n 30 "$W/out"; exit 1; }
  secs=$(grep -o 'step=[a-z-]* secs=[0-9.]*' "$W/out" | cut -d= -f3); rss=$(cat "$W/rss")
}
# connected walls ("kind walls floors"): build, edits, checks and schedules, rooms, export, save into source
connected() {
  local kind=$1 side t0
  export CMP_PROJECT=$1 CMP_N=$2 CMP_FLOORS=$3
  DIR=$W/c; mkdir -p "$DIR"; : > mem_compare.txt
  say() { tee -a mem_compare.txt; }
  part() { # $1 = side, $2 = step, $3 = file it leaves: at most 7 minutes, a slower step is a finding
    local exe=$base s0 rc=0
    case $1 in fix) exe=$fix ;; new) exe=$new ;; esac
    s0=$(date +%s)
    CMP_DIR=$DIR CMP_STEP=$2 CMP_OUT=$3 timeout 420 "$exe" --ignored --nocapture --exact cmp_step > "$W/out" 2>&1 || rc=$?
    { grep -o 'CMP .*' "$W/out" || true; } | sed "s/^CMP/$kind $CMP_N x$CMP_FLOORS $1/" | say
    [ $rc = 0 ] && return 0
    echo "$kind $CMP_N x$CMP_FLOORS $1 $2 STOPPED rc=$rc after $(($(date +%s) - s0)) s" | say; tail -n 5 "$W/out"; return 1
  }
  # one file for both sides; the older build makes it, the newer one can read it
  for side in fix new; do part $side connected "$DIR/$side.ddc" || failed=1; done
  part base connected "$DIR/base.ddc" || return 1
  for step in ops reads rooms perf-export; do
    for side in base fix new; do
      rm -f "$DIR"/edited.run.ddc*; cp "$DIR/base.ddc" "$DIR/edited.run.ddc"
      part $side $step "$DIR/$side.$step.ifc" || true
    done
    same $step
  done
  # the exported file taken in as a source, one wall moved, saved back into it
  [ -s "$DIR/base.perf-export.ifc" ] || return 1
  cp "$DIR/base.perf-export.ifc" "$DIR/src.ifc"
  part fix import "$DIR/ignored.ddc" || failed=1
  part base import "$DIR/moved.ddc" && part base nudge "$DIR/moved.ddc" || return 1
  for side in base fix new; do
    rm -f "$DIR"/edited.run.ddc*; cp "$DIR/moved.ddc" "$DIR/edited.run.ddc"
    part $side save "$DIR/$side.save.ifc" || true
  done
  same save
}
same() { # 2.1.3 may write other text on purpose; the repair must write what this tree writes
  equal base fix $1 || true
  equal fix new $1 || failed=1
}
equal() { # $1, $2 = sides, $3 = step
  local a="$DIR/$1.$3.ifc" b="$DIR/$2.$3.ifc"
  if [ -s "$a" ] && [ -s "$b" ] && cmp -s <(grep -av '^FILE_NAME' "$a") <(grep -av '^FILE_NAME' "$b"); then
    echo "$CMP_PROJECT $3 $1/$2: EQUAL, $(wc -l < "$b") lines" | tee -a mem_compare.txt; return 0
  fi
  echo "$CMP_PROJECT $3 $1/$2: DIFFERENT" | tee -a mem_compare.txt
  diff <(grep -av '^FILE_NAME' "$a") <(grep -av '^FILE_NAME' "$b") | cut -c1-300 | sed -n 1,6p || true
  return 1
}
if [ -n "${CMP_CONNECTED:-}" ]; then
  failed=0
  connected $CMP_CONNECTED || failed=1
  exit $failed
fi
run base gen "$W/unused"
(cd "$W" && python3 -c 'import zipfile
with zipfile.ZipFile("src.ifczip", "w", zipfile.ZIP_DEFLATED) as z: z.write("src.ifc")')
ls -l "$W"/src.ifc "$W"/src.ifczip
: > "$W/figures.txt"
cat > "$W/cmp.py" <<'PY'
import sqlite3, statistics, sys
w, step = sys.argv[1], sys.argv[2]
rows = [l.split() for l in open(w + "/figures.txt")]
med = lambda s, k, i: statistics.median(float(r[i]) for r in rows if r[0] == s and r[1] == k)
bad = []

def tables(path):
    c = sqlite3.connect(path)
    c.text_factory = bytes
    names = [n.decode() for (n,) in c.execute("SELECT name FROM sqlite_master WHERE type='table'")]
    own = {"op": {"ts", "stamp"}, "src_file": {"first_import", "imported_at"}, "src_batch": {"at"}}
    out = {}
    for n in names:  # clock readings and the project's random tag are each process's own
        cols = [r[1].decode() for r in c.execute(f'PRAGMA table_info("{n}")')]
        cols = ",".join(f'"{k}"' for k in cols if k not in own.get(n, ()))
        where = " WHERE key <> 'project_uid'" if n == "meta" else ""
        out[n] = sorted(map(repr, c.execute(f'SELECT {cols} FROM "{n}"{where}')))
    return out

def lines(path):  # the header line carries the time of writing
    return [l for l in open(path, "rb").read().split(b"\n") if not l.startswith(b"FILE_NAME")]

bad = []
t0, t1 = med("base", step, 3), med("fix", step, 3)
print(f"{step}: median secs {t0:.3f} -> {t1:.3f} ({(t1 / t0 - 1) * 100:+.1f}%), "
      f"peak MB {med('base', step, 4) / 1024:.0f} -> {med('fix', step, 4) / 1024:.0f}")
if t1 > t0 * 1.05:
    bad.append(f"{step} more than 5 % slower")
if step in ("patch", "save", "perf-export"):
    a, b = lines(f"{w}/base.{step}.ifc"), lines(f"{w}/fix.{step}.ifc")
    diff = [(x, y) for x, y in zip(a, b) if x != y]
    print(f"{step}: lines {len(a)} / {len(b)}, differing {len(diff)}")
    if a != b:
        print("  first:", diff[:2])
        bad.append(f"{step} bytes differ")
else:
    a, b = tables(f"{w}/base.{step}.ddc"), tables(f"{w}/fix.{step}.ddc")
    diff = sorted(n for n in a.keys() | b.keys() if a.get(n) != b.get(n))
    print(f"{step}: tables {len(a)} / {len(b)}, rows {sum(map(len, a.values()))} / "
          f"{sum(map(len, b.values()))}, differing {diff}")
    for n in diff:
        only = sorted(set(a.get(n, [])) ^ set(b.get(n, [])))
        print(f"  {n}: {len(only)} rows, e.g. {[r[:200] for r in only[:2]]}")
        bad.append(f"{step} {n} differs")
print(f"{step}: " + ("FAILED: " + "; ".join(bad) if bad else "OK"))
sys.exit(1 if bad else 0)
PY
: > mem_compare.txt
failed=0
one() { # $1 = step, $2 = extension of what it leaves, $3 = sides
  for side in $3; do
    rm -f "$W/$side.$1.$2"*
    case $1 in patch|save|perf-export) cp "$W/edited.ddc" "$W/edited.run.ddc" ;; esac
    run $side $1 "$W/$side.$1.$2"
    echo "$side $1 1 $secs $rss" | tee -a "$W/figures.txt" mem_compare.txt
    grep -o 'CMP .*' "$W/out" | tee -a mem_compare.txt || true
  done
}
compare() { python3 "$W/cmp.py" "$W" $1 | tee -a mem_compare.txt || failed=1; }
# equality against BASE first: a time limit must not cut it off
for step in import; do one $step ddc "base fix"; compare $step; done
# one edited model for both sides, so that the patched files can be compared byte for byte
cp "$W/base.import.ddc" "$W/edited.ddc"
CMP_EDIT=many; export CMP_EDIT
run base edit "$W/edited.ddc"
echo "edit $secs $rss" | tee -a mem_compare.txt
for step in perf-export patch save; do one $step ifc "base fix"; compare $step; done
# the two sides over one model: $1 = label, $2 = step, $3 = extension; the model is $DIR/edited.run.ddc
both() {
  local side t0=
  for side in base fix; do
    run $side $2 "$DIR/$side.$2.$3"
    echo "$1 $2 $side $secs $rss" | tee -a mem_compare.txt
    grep -o 'CMP [^s].*' "$W/out" | tee -a mem_compare.txt || true
    if [ $side = base ]; then t0=$secs; fi
  done
  if cmp -s <(grep -v '^FILE_NAME' "$DIR/base.$2.$3") <(grep -v '^FILE_NAME' "$DIR/fix.$2.$3"); then
    echo "$1 $2: OK, $(wc -l < "$DIR/fix.$2.$3") lines equal, secs $t0 -> $secs" | tee -a mem_compare.txt
  else
    echo "$1 $2: FAILED, outputs differ" | tee -a mem_compare.txt; failed=1
  fi
}
# buildings with courtyards and rings inside rooms: the same rooms, areas, holes and export bytes
for project in office apartment_section school_campus islands; do
  export CMP_PROJECT=$project
  DIR=$W/p_$project; mkdir -p "$DIR"
  (run fix build "$DIR/edited.run.ddc") || { echo "$project: FAILED to build" | tee -a mem_compare.txt; failed=1; continue; }
  both $project rooms txt
  both $project perf-export ifc
done
# separate walls at three sizes: rooms, plain export and save-into-source of one moved wall
for count in 25000 50000 100000; do
  export CMP_N=$count
  DIR=$W/n$count; mkdir -p "$DIR"
  run fix gen "$W/unused"
  run fix import "$DIR/imported.ddc"
  cp "$DIR/imported.ddc" "$DIR/edited.run.ddc"
  both n$count rooms txt
  both n$count perf-export ifc
  CMP_EDIT=move run fix edit "$DIR/edited.run.ddc"
  both n$count perf-patch ifc
done
exit $failed
