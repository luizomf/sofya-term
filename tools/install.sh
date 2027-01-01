#!/bin/sh
# Installs Sofya on a Mac, or updates it. Each release has this file, and docs/install.md the same steps by hand.
# It writes in /Applications and in a temporary folder, and asks for no password. SOFYA_FROM is another address for the files, such as
# https://github.com/luizomf/sofya-term/releases/download/v0.1.0-alpha.1
set -eu
PATH=/usr/bin:/bin:/usr/sbin:/sbin # another tar could break the signature of the app

# The certificate that every release for a Mac is signed with. This is the one place that says which: tools/sign.sh reads it here.
root=

repository=https://github.com/luizomf/sofya-term
from=${SOFYA_FROM:-$repository/releases/latest/download}
file=Sofya-macos-arm64.tar.gz
app=/Applications/Sofya.app
before=/Applications/.Sofya-before.app # the open shells still run from there

fail() {
  echo "Sofya wasn't installed. $*" >&2
  exit 1
}

fetch() {
  curl -fL --proto-redir =https "$@" && return
  [ $? != 22 ] || fail "$from doesn't have the files. See $repository/releases"
  fail "The download didn't get to the end. Is the network there? Then try again."
}

# The copy before the one that stays, which open shells may run from
put_back() {
  [ ! -e "$new/older" ] || mv "$new/older" $before || true
}

# All of it in a function, called in the last line: a script that came cut in half does nothing.
main() {
  [ "$(uname -s)" = Darwin ] || fail "This is for a Mac. For Linux there are packages: $repository/blob/main/docs/install.md#on-linux"
  # `uname -m` says x86_64 in a terminal that runs under Rosetta.
  [ "$(sysctl -n hw.optional.arm64 2> /dev/null)" = 1 ] ||
    fail "There's no download for a Mac with an Intel chip. Building it should work: $repository/blob/main/docs/developing.md#build"
  system=$(sw_vers -productVersion)
  [ "${system%%.*}" -ge 13 ] || fail "It needs macOS 13 or newer, and this is $system."
  [ "$(id -u)" != 0 ] || fail "Run it without sudo, or the app wouldn't be yours to update."
  [ -n "$root" ] || fail "This copy of the script is from before the first release, and knows no signature to look for. See $repository/releases"
  [ -w /Applications ] || fail "You may not write in /Applications. Try from the account of an administrator of this Mac."

  new=$(mktemp -d)
  trap 'rm -rf "$new" || true' EXIT
  fetch -sS -o "$new/SHA256SUMS" "$from/SHA256SUMS"
  echo "Downloading Sofya"
  fetch --progress-bar -o "$new/$file" "$from/$file"
  (cd "$new" && grep " $file\$" SHA256SUMS | shasum -a 256 --check --status) ||
    fail "The file didn't come as it is on GitHub. Try again in a minute: a new version may have come out just now."
  tar -xzf "$new/$file" -C "$new" Sofya.app || fail "The file couldn't be opened. Is the disk full?"
  # Before anything of it runs. `leaf` is the certificate of who signed it, and ours is its own root. The Mac doesn't have to know it.
  signed="identifier \"io.github.luizomf.sofya-term\" and certificate leaf = H\"$root\""
  # A link would be judged, and run, by what it points to.
  { [ ! -L "$new/Sofya.app" ] && codesign --verify --deep --strict -R="$signed" "$new/Sofya.app" 2> /dev/null; } ||
    fail "The app doesn't have Sofya's signature, or somebody changed it since. Nothing of it was run. Please say so: $repository/security"
  version=$("$new/Sofya.app/Contents/MacOS/sofya" --version) || fail "It doesn't run on this Mac. Please say so: $repository/issues"

  # Otherwise the one that the open shells run from would go, for nothing new.
  if cmp -s "$new/Sofya.app/Contents/MacOS/sofya" $app/Contents/MacOS/sofya; then
    echo "Nothing new: you have $version already."
    exit
  fi

  trap '' HUP INT TERM # nothing stops it between the two
  had=
  if [ -e $app ] || [ -L $app ]; then
    had=yes
    # It only goes, with the temporary folder, once the new one is there.
    [ ! -e $before ] || mv $before "$new/older" ||
      fail "An old copy couldn't be moved: $before. Does it belong to another user of this Mac?"
    mv $app $before || {
      put_back
      fail "The one in $app couldn't be moved out of the way, and is still there."
    }
  fi
  mv "$new/Sofya.app" $app || {
    rm -rf $app || true
    [ -n "$had" ] || fail "It couldn't be put in /Applications. Is the disk full?"
    # If a part of the new one is still there, this would move the old one into it.
    if [ -e $app ] || ! mv $before $app; then
      fail "It couldn't be put in /Applications, and the one you had is in $before. To have it back: rm -rf $app && mv $before $app"
    fi
    put_back
    fail "It couldn't be put in /Applications, and the one you had is still there. Is the disk full?"
  }

  if [ -n "$had" ]; then
    echo "Updated: $version. If Sofya is open, quit it, leave everything running, and open it again."
    echo "What changed: $repository/releases"
  else
    echo "Installed: $version. Open Sofya from Applications, or type: open $app"
  fi
}

main
