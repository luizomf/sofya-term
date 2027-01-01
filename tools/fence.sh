#!/bin/bash
# Runs a test, for cargo: see .cargo/config.toml. The test gets an empty home, so that its shells don't run your startup files. It
# fails if it writes there, since it would write in your own home when you run it without this.
#
# On a Mac, a program that opens a file in your Desktop, Documents or Downloads is killed. Otherwise macOS would ask you about it
# again after each build, and every other program that looks in those folders would wait for your answer.
#
# To try a build there with your own home: tools/fence.sh PROGRAM ARGUMENTS. Then those folders only refuse.
set -euo pipefail
kill='(with send-signal SIGKILL)'
# What launchd starts is outside any sandbox, so it refuses requests from inside one, and Sofya starts the server itself.
# launchctl may leave the sandbox, for a few tests about launchd: what they start isn't in this folder, which may be on the Desktop.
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
  # ps and top are setuid root, and those can't run in a sandbox. The folder in /tmp stands for yours in the test of this script.
  fence=(/usr/bin/sandbox-exec -p "(version 1)
(allow default)
(allow process-exec* (with no-sandbox) (literal \"/bin/ps\") (literal \"/usr/bin/top\") $launchctl)
(deny file-read-data process-exec* $kill (regex #\"^/private/tmp/sofya-fenced-\") $yours)
(deny file-write* $kill $yours)
(allow file-read-data file-write* process-exec* (subpath \"$root\"))")
fi
[[ -n $is_test ]] || exec "${fence[@]}" "$@"
home=$(mktemp -d /tmp/sofya-home-XXXXXX)
# It's deleted at the end, so it has to be the new folder, whatever `mktemp` printed.
[[ $home =~ ^/tmp/sofya-home-[[:alnum:]]+$ && -d $home && ! -L $home ]] || { echo "no home for the tests: '$home'" >&2; exit 1; }
trap 'rm -rf "$home" || true' EXIT # it fails if something that a test left running writes there meanwhile
# The tests need some fonts, which may be in your home on Linux.
if [[ -d ${HOME-}/.local/share/fonts ]]; then
  mkdir -p "$home/.local/share"
  ln -s "$HOME/.local/share/fonts" "$home/.local/share/fonts"
fi
# Some tests use up all the files that they may open, which never ends with the million that some programs give to what they start.
[[ $(ulimit -Sn) != unlimited && $(ulimit -Sn) -le 10240 ]] || ulimit -Sn 10240
code=0
env -u XDG_CACHE_HOME -u XDG_CONFIG_HOME -u XDG_DATA_HOME -u XDG_STATE_HOME HOME="$home" ${fence[@]+"${fence[@]}"} "$@" || code=$?
# Libraries may write in their caches.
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
