#!/bin/bash
# Make target/Sofya.app, to open from the Dock or the Finder.
set -euo pipefail
cd "$(dirname "$0")/.."
command -v cargo-about > /dev/null || { echo "cargo-about isn't here: run just setup" >&2; exit 1; }
cargo build --release --locked
# Made beside the last one, which may be running, and takes its place when it's whole.
app=target/new/Sofya.app
rm -rf target/new
mkdir -p $app/Contents/{MacOS,Resources}
cp target/release/sofya target/release/sofya-server $app/Contents/MacOS/
swift tools/icon.swift target/Sofya.iconset
iconutil -c icns -o $app/Contents/Resources/Sofya.icns target/Sofya.iconset
# Ours, and what the others ask to go with their code: a part of Rust itself is inside too.
cp LICENSE $app/Contents/Resources/
cp -R licenses $app/Contents/Resources/
cargo about generate --workspace --locked --fail -o $app/Contents/Resources/licenses/crates.txt tools/notices.hbs
cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" $app/Contents/Resources/licenses/rust.html
# macOS asks the user, in the name of the app, before a program inside it gets to these. Without a
# text here it kills the program, or refuses, and never asks.
wishes() {
  while read -r key wish; do
    echo "  <key>NS${key}UsageDescription</key><string>A program running in Sofya would like to $wish.</string>"
  done <<END
AppleEvents control another app
BluetoothAlways use Bluetooth
Calendars see and change your calendars
Camera use the camera
Contacts see your contacts
LocalNetwork reach other devices on your network
Microphone use the microphone
PhotoLibrary see your photos
Reminders see and change your reminders
SpeechRecognition turn speech into text
END
}
id=io.github.luizomf.sofya-term
cat > $app/Contents/Info.plist <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>sofya</string>
  <key>CFBundleIconFile</key><string>Sofya</string>
  <key>CFBundleIdentifier</key><string>$id</string>
  <key>CFBundleName</key><string>Sofya</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$(cargo pkgid -p sofya | sed 's/.*[#@]//')</string>
  <key>NSHumanReadableCopyright</key><string>Copyright © 2026 Luiz Otávio Miranda
GNU AGPL, version 3 or later</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
$(wishes)
</dict>
</plist>
END
plutil -lint -s $app/Contents/Info.plist
# Without a certificate: enough for the Mac that made it.
# The server has the name of the app: what the user allows one, the other has.
codesign --force --sign - --identifier $id $app/Contents/MacOS/sofya-server
codesign --force --sign - $app
rm -rf target/Sofya.app
mv $app target/Sofya.app
echo "$PWD/target/Sofya.app"
