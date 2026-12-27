# Throw-away, runs on the GitHub runner: builds the project file the site pictures are taken from.
set -eu
dir=${DIR:-tests/shots/site213}
[ -n "${DDC:-}" ] || cargo build -p ddc-cli --features link --locked > cli.log 2>&1 || { grep -E -A6 "^error" cli.log | head -40; exit 1; }
echo "command line built after ${SECONDS}s"
ddc=${DDC:-$(ls target/debug/ddc.exe target/debug/ddc 2>/dev/null | head -1)}
"$ddc" gen --brief $dir/brief_office.json --out office.ddc
"$ddc" tool edit_keynotes '{"action":"define","code":"21.21","text":"Exterior wall, reinforced concrete with mineral-wool insulation","title":"Keynote"}' --project office.ddc --out k1.ddc
cp k1.ddc $dir/office.ddc
for n in 4 5 6 7; do
  if "$ddc" tool edit_keynotes "{\"action\":\"assign\",\"code\":\"21.21\",\"refs\":[\"wall:$n\"],\"title\":\"Keynote\"}" --project $dir/office.ddc --out k2.ddc --force; then cp k2.ddc $dir/office.ddc; fi
done
# finishes of every room: real values, so no empty or TBD row
p=$dir/office.ddc
for kv in '"floor_finish":"Porcelain tile"' '"wall_finish":"Plaster, painted"' '"ceiling_finish":"Mineral grid"' '"Floor Finish":"Porcelain tile"' '"Wall Finish":"Plaster, painted"' '"Ceiling Finish":"Mineral grid"'; do
  "$ddc" tool update_elements "{\"title\":\"Finishes\",\"why\":\"sample project\",\"target\":{\"filter\":\"category=room\"},\"set\":{$kv}}" --project $p --out k2.ddc --force; cp k2.ddc $p
done
# doors and windows of Level 1 as library types of their own size, with a keynote
python $dir/opening_types.py "${LIB:-crates/model/data/library.ddcf}" $p .
for k in door window; do "$ddc" tool load_family @$k.json --project $p --out k2.ddc --force; cp k2.ddc $p; done
"$ddc" tool --batch batch.json --project $p --out k2.ddc --force > batch.log 2>&1 || { tail -c 1500 batch.log; exit 1; }
cp k2.ddc $p
note() { "$ddc" tool edit_keynotes "$1" --project $p --out k2.ddc --force; cp k2.ddc $p; }
note '{"action":"define","code":"08.11","text":"Hinged door, timber leaf","title":"Keynote"}'
note '{"action":"define","code":"08.50","text":"Casement window, two lights","title":"Keynote"}'
note '{"action":"assign","code":"08.11","refs":["door:2"],"title":"Keynote"}'
note '{"action":"assign","code":"08.50","refs":["window:39"],"title":"Keynote"}'
for r in door:2 window:39 room:12; do "$ddc" tool elem_describe "{\"ref\":\"$r\"}" --project $p | head -c 1200; echo; done
cp $dir/office.tpl $dir/office.txt
