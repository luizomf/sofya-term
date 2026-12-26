#!/bin/bash
# Make target/Sofya.app, to open from the Dock or the Finder.
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release --locked
app=target/Sofya.app
mkdir -p $app/Contents/{MacOS,Resources}
cp target/release/sofya target/release/sofya-server $app/Contents/MacOS/
swift tools/icon.swift target/Sofya.iconset
iconutil -c icns -o $app/Contents/Resources/Sofya.icns target/Sofya.iconset
cat > $app/Contents/Info.plist <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>sofya</string>
  <key>CFBundleIconFile</key><string>Sofya</string>
  <key>CFBundleIdentifier</key><string>io.github.luizomf.sofya-term</string>
  <key>CFBundleName</key><string>Sofya</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$(cargo pkgid -p sofya | sed 's/.*[#@]//')</string>
  <key>NSHumanReadableCopyright</key><string>Sofya Term, under the GNU AGPL, version 3 or later</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
END
plutil -lint -s $app/Contents/Info.plist
# Without a certificate: enough for the Mac that made it.
codesign --force --sign - $app/Contents/MacOS/sofya-server
codesign --force --sign - $app
echo "$PWD/$app"
