#!/bin/bash
# Runs a test, for cargo: see .cargo/config.toml. It has an empty home, so the shells that it starts don't run what you have for
# yours, and what opens a file in your Desktop, Documents or Downloads is killed. Without this macOS would ask you whether the
# program may, in a box that comes back with each build, and whatever else looks in those folders waits until you answer.
#
# By hand, for a build that you try with your own home: tools/fence.sh PROGRAM ARGUMENTS. There those folders only refuse.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd -P)
home=/var/empty
kill='(with send-signal SIGKILL)'
# What launchd starts is out of any fence, so it takes no request from in here, and Sofya starts the server itself. A few tests
# are about just that, and may ask: what they start is no program of this folder, which may be in the Desktop too.
launchctl='(literal "/bin/launchctl")'
case $1 in
  */target/*/tabs-*) launchctl= ;; # there a shell may run anything
  */target/*/out/* | */target/*/deps/*) ;;
  *)
    [[ -z ${CARGO-} ]] || exec "$@" # `cargo run`
    home=$HOME kill='' launchctl=''
    ;;
esac
yours=
for name in Desktop Documents Downloads; do yours+=" (subpath \"$HOME/$name\")"; done
export HOME=$home
# ps and top belong to root, and those run in no fence. The folder in /tmp stands for yours in the tests of this.
exec /usr/bin/sandbox-exec -p "(version 1)
(allow default)
(allow process-exec* (with no-sandbox) (literal \"/bin/ps\") (literal \"/usr/bin/top\") $launchctl)
(deny file-read-data process-exec* $kill (regex #\"^/private/tmp/sofya-fenced-\") $yours)
(deny file-write* $kill $yours)
(allow file-read-data file-write* process-exec* (subpath \"$root\"))" "$@"
