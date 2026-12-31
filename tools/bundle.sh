#!/bin/bash
# Make target/Sofya.app, to open from the Dock or the Finder. With the word `try` it takes the programs that the tests left in
# target/debug, in seconds, only to see that macOS would take them for one app, and deletes that.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1-} == try ]]; then
  programs=${CARGO_TARGET_DIR:-target}/debug
  new=target/try
else
  programs=target/release
  new=target/new
  command -v cargo-about > /dev/null || { echo "cargo-about isn't here: brew install cargo-about, or see docs/linux.md" >&2; exit 1; }
  tools/build.sh
  tools/kits.sh
fi
# The last one may be running, so it's only replaced when this one is complete.
app=$new/Sofya.app
rm -rf $new
mkdir -p $app/Contents/{MacOS,Resources}
cp "$programs"/{sofya,sofya-server} $app/Contents/MacOS/
if [[ $new == target/new ]]; then
  cp -R target/kits $app/Contents/Resources/ # for other machines: see cli/src/bring.rs
  swift tools/icon.swift target/Sofya.iconset
  iconutil -c icns -o $app/Contents/Resources/Sofya.icns target/Sofya.iconset
  # Our license and those of all code inside, which includes a part of Rust itself.
  cp LICENSE $app/Contents/Resources/
  cp -R licenses $app/Contents/Resources/
  cargo about generate --workspace --locked --fail -o $app/Contents/Resources/licenses/crates.txt tools/notices.hbs
  cp "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" $app/Contents/Resources/licenses/rust.html
fi
# Before a program in Sofya gets to these, macOS asks the user, with this text. Without one it refuses or kills the program, and
# never asks.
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
# When it was committed, as in rpm.sh. If two builds have the same number, notifications show the icon of the first.
when=$(git log -1 --format=%ct 2> /dev/null || date +%s)
# After an update the open shells run from .Sofya-before.app. Without CFBundleDisplayName macOS calls them by that name.
cat > $app/Contents/Info.plist <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>sofya</string>
  <key>CFBundleIconFile</key><string>Sofya</string>
  <key>CFBundleIdentifier</key><string>$id</string>
  <key>CFBundleName</key><string>Sofya</string>
  <key>CFBundleDisplayName</key><string>Sofya</string>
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
if [[ $new == target/new ]] && grep -raqF "$HOME" $app; then
  echo "the path of your home is in the app: does RUSTFLAGS or a Cargo config replace the flag in build.sh?" >&2
  exit 1
fi
chmod -R u=rwX,go=rX $app
# Without a certificate, which is enough for this Mac. sign.sh signs a release. macOS ties what the user allowed to the identifier,
# so it should never change. The server has the app's, and its UUID: see one-app.sh.
python3 tools/uuid.py $app/Contents/MacOS/sofya $app/Contents/MacOS/sofya-server
codesign --force --sign - --identifier $id $app/Contents/MacOS/sofya-server
codesign --force --sign - $app
tools/one-app.sh $app
if [[ $new == target/try ]]; then
  rm -rf $new
  exit
fi
rm -rf target/Sofya.app
mv $app target/Sofya.app
echo "$PWD/target/Sofya.app"
