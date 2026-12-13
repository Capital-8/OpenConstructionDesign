#!/bin/sh
# SPDX-License-Identifier: AGPL-3.0-only
# Ad-hoc signed, not notarized .dmg: make_dmg.sh <version> <dir with ddc-app and ddc> <out.dmg>
set -e
ver=$1; bin=$2; out=$3
st=$(mktemp -d)
app="$st/OpenConstructionDesign.app"
mkdir -p "$app/Contents/MacOS" "$app/Contents/Resources"
cp "$bin/ddc-app" "$app/Contents/MacOS/ddc-app"
cp "$bin/ddc" "$app/Contents/Resources/ddc"
cat > "$app/Contents/Info.plist" <<PL
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleName</key><string>OpenConstructionDesign</string>
<key>CFBundleIdentifier</key><string>io.datadrivenconstruction.openconstructiondesign</string>
<key>CFBundleExecutable</key><string>ddc-app</string>
<key>CFBundleVersion</key><string>$ver</string>
<key>CFBundleShortVersionString</key><string>$ver</string>
<key>CFBundlePackageType</key><string>APPL</string>
<key>NSHighResolutionCapable</key><true/>
<key>CFBundleDocumentTypes</key><array><dict>
<key>CFBundleTypeName</key><string>OpenConstructionDesign project</string>
<key>CFBundleTypeExtensions</key><array><string>ddc</string></array>
<key>CFBundleTypeRole</key><string>Editor</string>
</dict></array>
</dict></plist>
PL
chmod +x "$app/Contents/MacOS/ddc-app" "$app/Contents/Resources/ddc"
# Ad-hoc sign once the bundle is complete: the linker signs only the executable, so adding
# Info.plist left the bundle signature invalid and Gatekeeper reported the app as damaged.
codesign --force --sign - --timestamp=none "$app/Contents/Resources/ddc"
codesign --force --deep --sign - --timestamp=none "$app"
codesign --verify --deep --strict --verbose=2 "$app"
codesign -dv --verbose=4 "$app"
spctl -a -vv -t exec "$app" || echo "spctl: rejected as expected for ad-hoc"
ln -s /Applications "$st/Applications"
cat > "$st/HOW-TO-OPEN.txt" <<TX
This app is ad-hoc signed, not notarized. Copy OpenConstructionDesign.app to Applications, then
right-click it and choose Open. If macOS still blocks it: System Settings > Privacy & Security >
Open Anyway, or in Terminal: xattr -dr com.apple.quarantine /Applications/OpenConstructionDesign.app
TX
rm -f "$out"
mkdir -p "$(dirname "$out")"
hdiutil create -volname OpenConstructionDesign -srcfolder "$st" -ov -format UDZO "$out"
rm -rf "$st"
