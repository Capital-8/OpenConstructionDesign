#!/bin/sh
# Check of the files of a release, installed over 2.1.4. usage: PKG=<dir with old/ new/> release_accept.sh <tag> <x64|arm64> [appimage]
# The files are fetched by another job; this script and the programs it starts get no token.
# Writes accept-out/summary.txt and pictures; exit 1 when a FAIL line was written.
set -u
tag=$1; arch=$2; kind=${3:-package}; old=v2.1.4
os=$(uname -s)
out=$PWD/accept-out; work=$(mktemp -d)
mkdir -p "$out" "$work/new" "$work/old" "$work/run"
pkg=$(cd "${PKG:?}" && pwd) || exit 1
sum=$out/summary.txt
say() { echo "$*" | tee -a "$sum"; }
fail() { say "FAIL: $*"; }
unset XDG_CONFIG_HOME XDG_DATA_HOME XDG_CACHE_HOME
if [ "$kind" = appimage ]; then
  if [ "$arch" = x64 ]; then pat="*-linux-x64.AppImage"; else pat="*-linux-$arch*.AppImage"; fi
elif [ "$os" = Darwin ]; then pat="*-macos-$arch*.dmg"; else pat="*-linux-$arch*.tar.gz"; fi
take() { # <old|new>
  for f in "$pkg/$1"/$pat; do [ -f "$f" ] && cp "$f" "$work/$1/" && return 0; done
  return 1
}
take new || { fail "no $tag file $pat"; exit 1; }
[ "$kind" = appimage ] || take old || { fail "no $old file $pat"; exit 1; }
say "file: $(ls "$work/new")"
# a runner without FUSE tools is no fault of the program: unpack and run, and say so
if [ "$kind" = appimage ]; then
  if [ -c /dev/fuse ] && { command -v fusermount3 || command -v fusermount; } >/dev/null; then
    say "appimage: started mounted (FUSE)"
  else
    export APPIMAGE_EXTRACT_AND_RUN=1
    say "appimage: no FUSE on this runner, started with APPIMAGE_EXTRACT_AND_RUN=1 (mounting not checked)"
  fi
fi

install_pkg() { # <dir with the downloaded file>
  if [ "$os" = Darwin ]; then
    mnt=$work/mnt; mkdir -p "$mnt"
    hdiutil attach "$1"/*.dmg -mountpoint "$mnt" -nobrowse -quiet || { fail "dmg does not mount"; exit 1; }
    ls "$mnt" | tr '\n' ' ' | sed 's/^/dmg holds: /' | tee -a "$sum"; echo >> "$sum"
    rm -rf /Applications/OpenConstructionDesign.app
    cp -R "$mnt/OpenConstructionDesign.app" /Applications/ || { fail "copy to Applications"; exit 1; }
    hdiutil detach "$mnt" -quiet
    app=/Applications/OpenConstructionDesign.app
    gui=$app/Contents/MacOS/ddc-app; cli=$app/Contents/Resources/ddc
  elif [ "$kind" = appimage ]; then
    gui=$(echo "$1"/*.AppImage); chmod +x "$gui"
  else
    rm -rf "$work/app"; mkdir -p "$work/app"
    tar -C "$work/app" -xzf "$1"/*.tar.gz || { fail "archive does not unpack"; exit 1; }
    d=$(echo "$work"/app/*); gui=$d/ddc-app; cli=$d/ddc
  fi
}

# the AppImage is both programs in one file
run_cli() { if [ "$kind" = appimage ]; then "$gui" ddc "$@"; else "$cli" "$@"; fi; }

real_start() { # <name>: the real window for 30 s, a picture of the screen
  rm -f "$HOME/.config/ddc-editor/logs/startup.log"
  if [ "$os" = Darwin ]; then
    open -n "$app" || fail "$1: open refused"
    sleep 30
    screencapture -x "$out/$1.png" || say "$1: no screen picture"
    if pgrep -x ddc-app >/dev/null; then say "$1: running after 30 s"; else fail "$1: the program is gone after start"; fi
    pkill -x ddc-app; sleep 3
  else
    Xvfb :99 -screen 0 1280x800x24 >/dev/null 2>&1 & x=$!
    sleep 3
    DISPLAY=:99 "$gui" >"$out/$1.log" 2>&1 & p=$!
    sleep 30
    DISPLAY=:99 import -window root "$out/$1.png" || say "$1: no screen picture"
    if kill -0 $p 2>/dev/null; then say "$1: running after 30 s"; else fail "$1: the program is gone after start"; fi
    c=$(identify -format %k "$out/$1.png" 2>/dev/null)
    say "$1: colours=$c (1 = blank window)"
    case "$1" in new-start|with-vulkan-driver) [ "${c:-1}" -gt 1 ] || fail "$1: blank window";; esac
    pkill -x ddc-app; kill $p $x 2>/dev/null; wait $p $x 2>/dev/null
  fi
  cp "$HOME/.config/ddc-editor/logs/startup.log" "$out/$1-startup.log" 2>/dev/null || say "$1: no startup log"
}

shot() { # <name> <script>: offscreen run with its own settings folder
  ( cd "$work/run" && printf '%s\n' "$2" > "$1.txt" && XDG_CONFIG_HOME="$work/shotcfg" "$gui" --ui-shot "$1.txt" ) > "$out/$1.log" 2>&1
  r=$?
  if [ $r = 0 ]; then say "$1: ok"; else fail "$1: exit $r: $(tail -n 3 "$out/$1.log" | tr '\n' ' ')"; fi
  return $r
}

sample='size 1280x800
lang en
sample-demo house
fit
assert walls >=4
assert doors >=1'

# the same machine without and with the Vulkan driver, a fresh settings folder for each start
if [ "$os" = Linux ]; then
  install_pkg "$work/new"
  home=$HOME
  sudo apt-get purge -y mesa-vulkan-drivers > "$out/apt-purge.log" 2>&1
  dpkg -s mesa-vulkan-drivers >/dev/null 2>&1 && fail "mesa-vulkan-drivers is still installed"
  export HOME="$work/home-novulkan"; mkdir -p "$HOME"; real_start without-vulkan-driver
  sudo apt-get install -y --no-install-recommends mesa-vulkan-drivers > "$out/apt-install.log" 2>&1 || fail "driver not installed"
  export HOME="$work/home-vulkan"; mkdir -p "$HOME"; real_start with-vulkan-driver
  export HOME="$home"
fi

cfg=$HOME/.config/ddc-editor
mkdir -p "$cfg"
printf 'lang=de\ntheme=dark\n' > "$cfg/prefs.txt"
# no AppImage was published before, so it has no update to check
if [ "$kind" != appimage ]; then
  install_pkg "$work/old"
  real_start old-start
  shot old-save "$sample
save old.ddc
shot old.png"
  cp "$cfg/prefs.txt" "$out/prefs-after-old.txt"
fi

install_pkg "$work/new"
v=$(run_cli --version 2>&1); say "version: $v"
case "$v" in *"${tag#v}"*) ;; *) fail "ddc says '$v', not ${tag#v}";; esac
if [ "$os" = Darwin ]; then
  pv=$(/usr/libexec/PlistBuddy -c 'Print CFBundleShortVersionString' "$app/Contents/Info.plist")
  [ "$pv" = "${tag#v}" ] || fail "Info.plist says $pv"
  say "archs: $(lipo -archs "$gui")"
  codesign --verify --deep --strict "$app" || fail "signature of the app does not verify"
  say "spctl: $(spctl -a -vv -t exec "$app" 2>&1 | tr '\n' ' ')"
elif [ "$kind" != appimage ]; then
  if ldd "$gui" "$cli" | grep "not found"; then fail "missing libraries"; fi
fi
real_start new-start
cp "$cfg/prefs.txt" "$out/prefs-after-new.txt"
for k in lang=de theme=dark; do
  grep -qx "$k" "$cfg/prefs.txt" || fail "setting $k lost after the update"
done
shot new-sample "$sample
save house.ddc
mark saved
open house.ddc
assert same saved
shot house.png" && cp "$work/run/house.png" "$out/"
[ -f "$work/run/old.ddc" ] && shot new-opens-old "size 1280x800
lang en
open old.ddc
assert walls >=4
shot opened.png"
if [ -f "$work/run/house.ddc" ]; then
  ( cd "$work/run" && run_cli open house.ddc --export ifc house.ifc --export glb house.glb ) > "$out/export.log" 2>&1 \
    && grep -q IFCWALL "$work/run/house.ifc" && say "export: ok" || fail "export of IFC/GLB"
fi
ls "$HOME/Library/Logs/DiagnosticReports" 2>/dev/null | grep -i ddc && fail "a crash report exists"
! grep -q '^FAIL' "$sum"
