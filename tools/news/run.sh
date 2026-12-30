#!/usr/bin/env bash
set -u
VER=${VER:-2.1.4}
REL=https://github.com/datadrivenconstruction/OpenConstructionDesign/releases/download/v$VER
SAMPLE='https://raw.githubusercontent.com/buildingSMART/Sample-Test-Files/main/IFC%204.0.2.1%20(IFC%204%20ADD2%20TC1)/Simple-Scene/Building-Architecture.ifc'
mkdir -p out app && cd out
LOG=run.log; : > $LOG
step() { echo; echo "\$ $*"; "$@"; echo "[exit $?]"; }
curl -sfLO "$REL/OpenConstructionDesign-v$VER-linux-x64.tar.gz" && curl -sfLO "$REL/SHA256SUMS.txt" && sha256sum -c --ignore-missing SHA256SUMS.txt | tee -a $LOG
tar xzf OpenConstructionDesign-v$VER-linux-x64.tar.gz -C ../app && rm OpenConstructionDesign-v$VER-linux-x64.tar.gz
DDC=$(find "$PWD/../app" -type f \( -name ddc -o -name ddc-cli \) | head -1)
[ -n "$DDC" ] || { find ../app -type f | head -50; exit 1; }
curl -sfL "$SAMPLE" -o received.ifc
{
  echo "release $VER, $(date -u +%F)"
  step sha256sum received.ifc
  step "$DDC" --version
  step "$DDC" info received.ifc
  step "$DDC" check received.ifc
  step "$DDC" open received.ifc --export ddc:$VER project.ddc
  step "$DDC" info project.ddc --verify
  step "$DDC" open project.ddc --export ifc4 unchanged.ifc
  step "$DDC" ifc-diff received.ifc unchanged.ifc
  step "$DDC" tool list_levels --project project.ddc
  step "$DDC" tool model_summary --project project.ddc
  step "$DDC" tool query_elements '{"filter":"category=wall"}' --project project.ddc
  step "$DDC" tool query_elements '{"filter":"category=door or category=window"}' --project project.ddc
  step "$DDC" tool quantities '{"group_by":"category"}' --project project.ddc
  step "$DDC" tool show update_elements
  step "$DDC" tool help field_notes
} 2>&1 | sed "s#$DDC#ddc#g" | tee -a $LOG
"$DDC" info received.ifc --json > info.json 2>&1
"$DDC" ifc-diff received.ifc unchanged.ifc --json > diff-unchanged.json 2>&1
exit 0
