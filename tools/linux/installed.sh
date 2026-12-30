#!/bin/bash
# Installs the package that comes in, uses it and removes it. For `packages.sh test`, in a container that goes away with it.
set -euo pipefail
cd /tmp
cat > package
as() { su - someone -c "$1"; } # each time a login of its own, which ends
quietly() { "$@" > quietly.txt 2>&1 || { cat quietly.txt; exit 1; }; }
# Without what a package only recommends, or it would never show that something is missing.
if command -v apt-get > /dev/null; then
  export DEBIAN_FRONTEND=noninteractive
  mv package sofya.deb
  fetch() { quietly apt-get -qq install --no-install-recommends "$@"; }
  remove() { quietly apt-get -qq purge sofya-term; }
  mine=./sofya.deb ps=procps
  apt-get -qq update
else
  mv package sofya.rpm
  fetch() { quietly dnf -yq install --setopt=install_weak_deps=False "$@"; }
  remove() { quietly dnf -yq remove sofya-term; }
  mine=./sofya.rpm ps=procps-ng
  fetch findutils shadow-utils util-linux
fi
until_it() {
  for _ in {1..100}; do
    if "$@"; then return; fi
    sleep 0.1
  done
  echo "it never came to this: $*" >&2
  exit 1
}
fetch $mine
useradd --create-home --shell /bin/bash someone
as 'sofya --version && sofya-server --version'

pane=$(as "sofya new-session -dP -s kept -F '#{pane_id}'")
as "sofya type -t $pane --enter --no-wait 'word=stays'"
as "sofya type -t $pane --enter --no-wait 'echo it-\$word'"
said() { [[ $(as "sofya capture-pane -t $pane") == *it-stays* ]]; }
until_it said
echo "a session stays"
# It says so before it looks for an ssh, which isn't here.
went=$(as 'sofya --host nowhere install' 2>&1) || true
[[ $went != *"came without"* ]] || { echo "$went" >&2; exit 1; }
# And what it would put on another machine runs, on one like this.
mkdir kit
tar -xzf "/usr/share/sofya-term/kits/$(uname -m).tar.gz" -C kit
kit/sofya --version
kit/sofya-server --version

# With no desktop it says what to do, and nothing of who built it.
went=$(as sofya 2>&1) && exit 1
[[ $went == *"sofya a "* && $went != *.rs:* && $went != *$'\n'* ]] || { echo "with no desktop: $went" >&2; exit 1; }

# A desktop that nobody sees, and a driver that needs no GPU. The driver is what the package recommends.
fetch weston mesa-vulkan-drivers $ps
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
remove
left=$(find / -xdev \( -path /proc -o -path /tmp -o -path /home -o -path /var/cache -o -path /var/lib/dnf \) -prune -o -iname '*sofya*' -print)
[[ -z $left ]] || { echo "left behind: $left" >&2; exit 1; }
echo "it's gone, with all its files"
