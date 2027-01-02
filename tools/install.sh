#!/bin/sh
# Installs Sofya on a Mac or on Linux, or updates it. Each release has this file, and docs/install.md the same steps by hand.
# On a Mac it writes in /Applications and in a temporary folder, and asks for no password. On Linux it gets the package for this system,
# and runs one command with sudo, which it shows before: apt-get or dnf, to install that file and what it needs.
# SOFYA_FROM is another address for the files, such as https://github.com/luizomf/sofya-term/releases/download/v0.1.0-alpha.1, or file:///FOLDER
set -eu
PATH=/usr/bin:/bin:/usr/sbin:/sbin # another tar could break the signature of the app

# The certificate that every release for a Mac is signed with. This is the one place that says which: tools/sign.sh reads it here.
root=577073cf4e5affa2429741c3421df2624b239dad

repository=https://github.com/luizomf/sofya-term
from=${SOFYA_FROM:-$repository/releases/latest/download}
page=$repository/blob/main/docs/install.md
app=/Applications/Sofya.app
before=/Applications/.Sofya-before.app # the open shells still run from there

fail() {
  echo "Sofya wasn't installed or updated. $*" >&2
  exit 1
}

fetch() {
  curl -fL --proto =https,file --proto-redir =https "$@" && return
  [ $? != 22 ] ||
    fail "The address answered with the error above. If it's 404, the files aren't there: see $repository/releases. If not, try again later."
  fail "The download didn't get to the end, and why is above. Is the network there? Then try again."
}

# Brings $file to a new temporary folder. The argument is this system's command for sums.
get() {
  new=$(mktemp -d)
  trap 'rm -rf "$new" || true' EXIT
  trap 'exit 1' HUP INT TERM # some shells leave without the line above
  fetch -sS -o "$new/SHA256SUMS" "$from/SHA256SUMS"
  echo "Downloading Sofya"
  fetch --progress-bar -o "$new/$file" "$from/$file"
  (cd "$new" && grep " $file\$" SHA256SUMS | $1 --check --status) ||
    fail "The file didn't come as it is on GitHub. Try again in a minute: a new version may have come out just now."
}

# The copy before the one that stays, which open shells may run from
put_back() {
  [ ! -e "$new/older" ] || mv "$new/older" $before || true
}

on_a_mac() {
  # `uname -m` says x86_64 in a terminal that runs under Rosetta.
  [ "$(sysctl -n hw.optional.arm64 2> /dev/null)" = 1 ] ||
    fail "There's no download for a Mac with an Intel chip. Building it should work: $repository/blob/main/docs/developing.md#build"
  system=$(sw_vers -productVersion)
  [ "${system%%.*}" -ge 13 ] || fail "It needs macOS 13 or newer, and this is $system."
  [ "$(id -u)" != 0 ] || fail "Run it without sudo, or the app wouldn't be yours to update."
  [ -n "$root" ] || fail "This copy of the script is from before the first release, and knows no signature to look for. See $repository/releases"
  [ -w /Applications ] || fail "You may not write in /Applications. Try from the account of an administrator of this Mac."

  file=Sofya-macos-arm64.tar.gz
  get "shasum -a 256"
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

on_linux() {
  umask 022 # or another user of this machine could change the package after the check, and root would install that
  # Debian's testing and unstable have no number, and are newer than any.
  # shellcheck source=/dev/null
  system=$(. /etc/os-release 2> /dev/null && echo "${ID:-} ${VERSION_ID:-99}") || system="unknown 0"
  case ${system% *} in
    debian) oldest=12 ;;
    ubuntu) oldest=22 ;;
    fedora) oldest=44 ;;
    *) fail "The packages are for Debian, Ubuntu and Fedora. If your system is made from one of these, that one may work: $page#on-linux" ;;
  esac
  major=${system#* }
  major=${major%%.*}
  [ "$major" -ge $oldest ] 2> /dev/null || fail "It needs Debian 12, Ubuntu 22.04 or Fedora 44, or a newer one, and this is $system."
  if [ "${system% *}" = fedora ]; then
    file=sofya-term-$(uname -m).rpm
    set -- dnf install
    [ ! -e /run/ostree-booted ] || fail "This Fedora doesn't use dnf. Get $file from $repository/releases, and then: rpm-ostree install ./$file"
  else
    file=sofya-term-$(dpkg --print-architecture).deb
    set -- apt-get install
  fi
  case $file in
    *-x86_64.* | *-aarch64.* | *-amd64.* | *-arm64.*) ;;
    *) fail "There's no package for this processor, only for Intel, AMD and ARM of 64 bits." ;;
  esac
  if [ "$(id -u)" != 0 ]; then
    command -v sudo > /dev/null || fail "It takes the administrator, and sudo isn't here. Type su - and then the same line again."
    set -- sudo "$@"
  fi
  # The input of this script may be the script itself, so what it runs asks in the terminal.
  (: < /dev/tty) 2> /dev/null || fail "It has something to ask you, so run it in a terminal."
  [ "${XDG_SESSION_TYPE:-}" != x11 ] ||
    echo "You are on X11 now, and Sofya only opens on Wayland. Your desktop may have that as a choice where you log in."

  command -v curl > /dev/null || fail "It needs the curl of your system, and not one from a snap. Install the package curl, and try again."
  TMPDIR=/tmp # a folder that others may write in could get another file after the check
  get sha256sum
  chmod 755 "$new" # apt reads the file as another user
  echo "The package came whole. Your system installs it, and may ask for your password and for a yes. This is what runs:"
  echo "  $* $new/$file"
  "$@" "$new/$file" < /dev/tty || fail "What went wrong is above. If it's about other packages, update your system first and try again."
  version=Sofya
  # Nothing of ours runs as root.
  [ "$(id -u)" = 0 ] || version=$(sofya --version) || {
    echo "Sofya is installed, but doesn't run here. Please say so: $repository/issues" >&2
    exit 1
  }
  echo "You have $version. Open Sofya from the menu of your desktop. If it was open, quit it, leave everything running, and open it again."
}

# Called in the last line: a script that came cut in half does nothing.
main() {
  case $(uname -s) in
    Darwin) on_a_mac ;;
    Linux) on_linux ;;
    *) fail "There's only a Sofya for a Mac and for Linux: $page" ;;
  esac
}

main
