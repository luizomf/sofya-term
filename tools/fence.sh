#!/bin/bash
# Runs a test, for cargo: see .cargo/config.toml. It has an empty home of its own, so the shells that it starts don't run what you have
# for yours. If something is written there, that's a failure: whoever starts that test by hand, to run many copies of it or beside an
# older server, would find it in their own.
#
# On a Mac what opens a file in your Desktop, Documents or Downloads is killed too. Without this macOS would ask you whether the
# program may, in a box that comes back with each build, and whatever else looks in those folders waits until you answer.
#
# By hand there, for a build that you try with your own home: tools/fence.sh PROGRAM ARGUMENTS. Then those folders only refuse.
set -euo pipefail
kill='(with send-signal SIGKILL)'
# What launchd starts is out of any fence, so it takes no request from in here, and Sofya starts the server itself. A few tests
# are about just that, and may ask: what they start is no program of this folder, which may be in the Desktop too.
launchctl='(literal "/bin/launchctl")'
is_test=yes
case $1 in
  */target/*/tabs-*) launchctl= ;; # there a shell may run anything
  */target/*/out/* | */target/*/deps/*) ;;
  *)
    [[ -z ${CARGO-} ]] || exec "$@" # `cargo run`
    is_test='' kill='' launchctl=''
    ;;
esac
fence=()
if [[ $(uname) == Darwin ]]; then
  root=$(cd "$(dirname "$0")/.." && pwd -P)
  yours=
  for name in Desktop Documents Downloads; do yours+=" (subpath \"$HOME/$name\")"; done
  # ps and top belong to root, and those run in no fence. The folder in /tmp stands for yours in the tests of this.
  fence=(/usr/bin/sandbox-exec -p "(version 1)
(allow default)
(allow process-exec* (with no-sandbox) (literal \"/bin/ps\") (literal \"/usr/bin/top\") $launchctl)
(deny file-read-data process-exec* $kill (regex #\"^/private/tmp/sofya-fenced-\") $yours)
(deny file-write* $kill $yours)
(allow file-read-data file-write* process-exec* (subpath \"$root\"))")
fi
[[ -n $is_test ]] || exec "${fence[@]}" "$@"
home=$(mktemp -d /tmp/sofya-home-XXXXXX)
# It's deleted at the end, so it's never anything but the new folder that was asked for, whatever this `mktemp` says.
[[ $home =~ ^/tmp/sofya-home-[[:alnum:]]+$ && -d $home && ! -L $home ]] || { echo "no home for the tests: '$home'" >&2; exit 1; }
trap 'rm -rf "$home" || true' EXIT # what a test left running may write there meanwhile, which says nothing of the test
# Which letter comes from which font is part of what's tested, and on Linux yours may be in your home.
if [[ -d ${HOME-}/.local/share/fonts ]]; then
  mkdir -p "$home/.local/share"
  ln -s "$HOME/.local/share/fonts" "$home/.local/share/fonts"
fi
code=0
env -u XDG_CACHE_HOME -u XDG_CONFIG_HOME -u XDG_DATA_HOME -u XDG_STATE_HOME HOME="$home" ${fence[@]+"${fence[@]}"} "$@" || code=$?
# What libraries keep to go faster is nobody's.
left=$(find "$home" -type f ! -path "$home/.cache/*" 2>/dev/null) || true # a file may go while it looks
if [[ -n $left ]]; then
  echo "these tests wrote in the home of whoever runs them:"
  while IFS= read -r file; do
    echo "${file#"$home/"}"
    head -c 1000 "$file"
  done <<< "$left"
  exit 1
fi >&2
exit "$code"
