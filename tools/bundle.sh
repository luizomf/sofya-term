#!/bin/bash
# Make target/Sofya.app, to open from the Dock or the Finder.
set -euo pipefail
cd "$(dirname "$0")/.."
command -v cargo-about > /dev/null || { echo "cargo-about isn't here: brew install cargo-about, or see docs/linux.md" >&2; exit 1; }
tools/build.sh
tools/kits.sh
# Made beside the last one, which may be running, and takes its place when it's whole.
app=target/new/Sofya.app
rm -rf target/new
mkdir -p $app/Contents/{MacOS,Resources}
cp target/release/sofya target/release/sofya-server $app/Contents/MacOS/
cp -R target/kits $app/Contents/Resources/ # for other machines: see cli/src/bring.rs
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
# By when it was committed, as in rpm.sh. macOS takes two apps with the same number for one, and shows the icon of the first in
# notifications.
when=$(git log -1 --format=%ct 2> /dev/null || date +%s)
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
  <key>CFBundleVersion</key><string>$when</string>
  <key>NSHumanReadableCopyright</key><string>Copyright © 2026 Luiz Otávio Miranda
MIT License</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
$(wishes)
</dict>
</plist>
END
plutil -lint -s $app/Contents/Info.plist
if grep -raqF "$HOME" $app; then
  echo "the path of your home is in the app: does RUSTFLAGS or a Cargo config replace the flag in build.sh?" >&2
  exit 1
fi
# For everybody to read, whatever the modes are here.
chmod -R u=rwX,go=rX $app
# Without a certificate: enough for the Mac that made it. sign.sh gives it the one that a release has.
# The server goes by the app's identifier here. Signed with a certificate it gets one of its own, with
# `.sofya-server` at the end. macOS ties what the user allowed to it, so neither should change.
codesign --force --sign - --identifier $id $app/Contents/MacOS/sofya-server
codesign --force --sign - $app
rm -rf target/Sofya.app
mv $app target/Sofya.app
echo "$PWD/target/Sofya.app"
