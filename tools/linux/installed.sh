#!/bin/bash
# Installs the .deb that comes in, uses it and removes it. For `debian.sh test`, in a container that goes away with it.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
cd /tmp
cat > sofya.deb
as() { su - someone -c "$1"; } # each time a login of its own, which ends
fetch() { apt-get -qq install --no-install-recommends "$@" > fetched.txt 2>&1 || { cat fetched.txt; exit 1; }; }
until_it() {
  for _ in {1..100}; do
    if "$@"; then return; fi
    sleep 0.1
  done
  echo "it never came to this: $*" >&2
  exit 1
}
apt-get -qq update
fetch ./sofya.deb # without what it only recommends, or it would never show that something is missing
useradd --create-home --shell /bin/bash someone
as 'sofya --version && sofya-server --version'

pane=$(as "sofya new-session -dP -s kept -F '#{pane_id}'")
as "sofya type -t $pane --enter --no-wait 'word=stays'"
as "sofya type -t $pane --enter --no-wait 'echo it-\$word'"
said() { [[ $(as "sofya capture-pane -t $pane") == *it-stays* ]]; }
until_it said
echo "a session stays"

# A desktop that nobody sees, and a driver that needs no GPU. The driver is what the package recommends.
fetch weston mesa-vulkan-drivers procps
mkdir -m 700 /tmp/desk
chown someone /tmp/desk
as 'XDG_RUNTIME_DIR=/tmp/desk exec weston --backend=headless-backend.so --socket=desk' > weston.txt 2>&1 &
until_it test -S /tmp/desk/desk
as 'XDG_RUNTIME_DIR=/tmp/desk WAYLAND_DISPLAY=desk exec sofya' > window.txt 2>&1 &
shown() { [[ $(as "sofya ls -F '#{session_attached}'") == *1* ]]; }
until_it shown
sleep 1
pgrep -x sofya > /dev/null || { cat window.txt; exit 1; }
echo "a window opens"

pkill -x sofya
pkill -x sofya-server
apt-get -qq purge sofya-term > /dev/null 2>&1
left=$(find / -xdev \( -path /proc -o -path /tmp -o -path /home \) -prune -o -iname '*sofya*' -print)
[[ -z $left ]] || { echo "left behind: $left" >&2; exit 1; }
echo "it's gone, with all its files"
