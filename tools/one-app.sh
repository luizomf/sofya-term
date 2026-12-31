#!/bin/bash
# Stops unless macOS takes all the programs of an app for that app: tools/one-app.sh APP
#
# `sofya-server` asks for what the programs in a window want. For the local network macOS doesn't look at which app it's in: it finds the
# name, the icon and the reason by the identifier in the signature. With one of its own the box says "sofya-server". With the app's it
# says "Sofya", but macOS still tells the two programs apart by their UUIDs, and so it asks and lists twice, once for the window. After
# a no, a yes to the second box goes to the wrong line, and lasts until the next update.
set -euo pipefail
app=${1:?the app}
id=$(plutil -extract CFBundleIdentifier raw "$app/Contents/Info.plist")
main=$app/Contents/MacOS/$(plutil -extract CFBundleExecutable raw "$app/Contents/Info.plist")
uuid() { dwarfdump --uuid "$1" | cut -d ' ' -f 2; }
[[ -n $(uuid "$main") ]] || { echo "one-app.sh: $main has no UUID" >&2; exit 1; }
[[ -f $app/Contents/MacOS/sofya-server ]] || { echo "one-app.sh: $app has no sofya-server" >&2; exit 1; }
# Without this name the box has that of the folder, which is .Sofya-before.app after an update.
name=$(plutil -extract CFBundleDisplayName raw "$app/Contents/Info.plist" 2> /dev/null) || true
[[ $name == Sofya ]] || { echo "one-app.sh: the CFBundleDisplayName of $app isn't Sofya" >&2; exit 1; }
for program in "$app"/Contents/MacOS/*; do
  codesign --verify -R="identifier \"$id\"" "$program" || { echo "one-app.sh: $program isn't signed as $id" >&2; exit 1; }
  [[ $(uuid "$program") == "$(uuid "$main")" ]] || { echo "one-app.sh: $program has another UUID than $main" >&2; exit 1; }
done
