# Throw-away, runs on the GitHub runner: builds the project file the site pictures are taken from.
set -eu
dir=tests/shots/site213
cargo build -p ddc-cli --features link --locked > cli.log 2>&1 || { grep -E -A6 "^error" cli.log | head -40; exit 1; }
ddc=$(ls target/debug/ddc.exe target/debug/ddc 2>/dev/null | head -1)
"$ddc" gen --brief $dir/brief_office.json --out office.ddc
"$ddc" tool edit_keynotes '{"action":"define","code":"21.21","text":"Exterior wall, reinforced concrete with mineral-wool insulation","title":"Keynote"}' --project office.ddc --out k1.ddc
cp k1.ddc $dir/office.ddc
for n in 4 5 6 7; do
  if "$ddc" tool edit_keynotes "{\"action\":\"assign\",\"code\":\"21.21\",\"refs\":[\"wall:$n\"],\"title\":\"Keynote\"}" --project $dir/office.ddc --out k2.ddc --force; then cp k2.ddc $dir/office.ddc; fi
done
# finishes of every room: real values, so no empty or TBD row (keys unproven until the first run; read the log)
p=$dir/office.ddc
for kv in '"floor_finish":"Porcelain tile 600x600"' '"wall_finish":"Gypsum plaster, two coats of paint"' '"ceiling_finish":"Mineral fibre grid ceiling"' '"FinishFloor":"Porcelain tile 600x600"' '"FinishWalls":"Gypsum plaster, two coats of paint"' '"FinishCeiling":"Mineral fibre grid ceiling"' '"Floor Finish":"Porcelain tile 600x600"' '"Wall Finish":"Gypsum plaster, two coats of paint"' '"Ceiling Finish":"Mineral fibre grid ceiling"'; do
  if "$ddc" tool update_elements "{\"title\":\"Finishes\",\"why\":\"sample project\",\"target\":{\"filter\":\"category=room\"},\"set\":{$kv}}" --project $p --out k2.ddc --force; then cp k2.ddc $p; else echo "not set: $kv"; fi
done
# ids for the scenes: door and window by element, printed for checking the frames
for c in door window wall room; do
  "$ddc" tool query_elements "{\"filter\":\"category=$c\",\"limit\":12}" --project $p > q_$c.txt || true
  echo "== $c"; head -c 1500 q_$c.txt; echo
done
id() { grep -oE "$1:[0-9]+" q_$1.txt | head -1 | cut -d: -f2; }
"$ddc" tool get_element "{\"ref\":\"room:$(id room)\"}" --project $p || true
sed -e "s/@DOOR@/$(id door)/" -e "s/@WINDOW@/$(id window)/" $dir/office.tpl > $dir/office.txt
