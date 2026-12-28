#!/usr/bin/env bash
# SPDX-License-Identifier: AGPL-3.0-only
# SPDX-FileCopyrightText: 2026 Artem Boiko / DataDrivenConstruction.io and OpenConstructionDesign Contributors
# Run-only: the app folders compare.py serves. usage: build.sh <out dir>
set -euo pipefail
HERE="$(cd "$(dirname "$0")" && pwd)"; ROOT="$(cd "$HERE/../../.." && pwd)"; OUT="$1"; mkdir -p "$OUT"
app() { # name, checkout with the built bundle, checkout with the page
  d="$OUT/$1"; mkdir -p "$d/samples"; cp -r "$2/dist/web-editor" "$d/editor"
  v=$(python3 -c 'import json,sys;print(json.load(open(sys.argv[1]))["version"])' "$d/editor/manifest.json")
  sed "s/__VERSION__/$v/g" "$3/tools/web/demo.html" > "$d/index.html"
  python3 - "$d" "$HERE/housing.ddc.br" <<'PY'
import brotli, pathlib, sys
d = pathlib.Path(sys.argv[1]); packed = pathlib.Path(sys.argv[2]).read_bytes()
(d / "samples/housing.ddc").write_bytes(brotli.decompress(packed)); (d / "samples/housing.ddc.br").write_bytes(packed)
for f in [*d.glob("editor/*.wasm"), *d.glob("editor/*.js")]:
    pathlib.Path(f"{f}.br").write_bytes(brotli.compress(f.read_bytes(), quality=11 if "names" != d.name else 1))
PY
}
for r in base:a5fd4a5d7 3d:origin/fix/web-3d-later-214 stream:origin/fix/web-stream-compile-214; do git -C "$ROOT" worktree add -q --detach "$ROOT/../${r%%:*}" "${r#*:}"; done
build() { bash "$1/tools/web/build_bundle.sh"; }
build "$ROOT/../base"; app base "$ROOT/../base" "$ROOT/../base"; app stream "$ROOT/../base" "$ROOT/../stream"
build "$ROOT/../3d"; app 3d "$ROOT/../3d" "$ROOT/../base"
build "$ROOT"; app all "$ROOT" "$ROOT"
# unoptimised, with function names: for the profile and the size report, never for timing
WASM_OPT=none WASM_REPORT="$OUT/wasm-size.json" build "$ROOT" || echo "size budget of the named build: not a finding"
app names "$ROOT" "$ROOT"
