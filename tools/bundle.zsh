#!/bin/zsh
# Make target/toyterm.app, to open from the Dock or the Finder.
set -eu
cd ${0:A:h}/..
cargo build --release
app=target/toyterm.app
mkdir -p $app/Contents/MacOS
cp target/release/toyterm target/release/toyterm-server $app/Contents/MacOS/
cat > $app/Contents/Info.plist <<END
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>CFBundleExecutable</key><string>toyterm</string>
  <key>CFBundleIdentifier</key><string>local.toyterm</string>
  <key>CFBundleName</key><string>toyterm</string>
  <key>CFBundlePackageType</key><string>APPL</string>
  <key>CFBundleShortVersionString</key><string>$(cargo pkgid -p toyterm | sed 's/.*[#@]//')</string>
  <key>LSMinimumSystemVersion</key><string>13.0</string>
  <key>NSHighResolutionCapable</key><true/>
</dict>
</plist>
END
plutil -lint -s $app/Contents/Info.plist
# Without a certificate: enough for the Mac that made it.
codesign --force --sign - $app/Contents/MacOS/toyterm-server
codesign --force --sign - $app
echo $PWD/$app
