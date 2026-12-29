#!/bin/bash
# Tests what works without a window on Linux, in Docker: the servers, the list and the commands.
# What it builds stays in two volumes, sofya-target and sofya-cargo. With `build` it only does that, for far.sh. Two copies of
# the repository that test at once need a SOFYA_TARGET each, the name of the first volume, or one runs what the other built.
set -euo pipefail
cd "$(dirname "$0")/.."
# The files go in through a pipe: of a folder that it shares, Docker on a Mac keeps every file open.
git ls-files -co --exclude-standard -z | while IFS= read -r -d '' file; do [[ ! -e $file ]] || printf '%s\0' "$file"; done |
  tar -c --null -T - |
  docker run --rm --init -i -v "${SOFYA_TARGET:-sofya-target}:/target" -v sofya-cargo:/usr/local/cargo/registry -e ONLY="${1:-test}" rust:1.100.1-alpine sh -euc '
    zig=0.17.0
    apk add -q --no-cache bash curl fish git imagemagick linux-headers musl-dev procps python3 tmux vim xz zsh
    [ -x /target/zig-$zig/zig ] || {
      mkdir -p /target/zig-$zig
      curl -sSfL "https://ziglang.org/download/$zig/zig-$(uname -m)-linux-$zig.tar.xz" |
        tar xJ --strip-components=1 -C /target/zig-$zig
    }
    mkdir /src
    tar -xmf - -C /src # dated now, since cargo goes by dates: a rebase during a build would leave it with what was built before
    adduser -D me # root may do what a user may not
    chown -R me /src /target /usr/local/cargo
    # The library checks itself in a debug build, and a flood of output then takes seconds.
    exec su me -c "set -e
      cd /src
      export PATH=/target/zig-$zig:/usr/local/cargo/bin:$PATH CARGO_TARGET_DIR=/target CARGO_HOME=/usr/local/cargo
      export LANG=C.UTF-8 LIBGHOSTTY_VT_SYS_OPTIMIZE=ReleaseFast
      crates=\"-p sofya-cli -p sofya-kernel -p sofya-panes -p sofya-responsible -p sofya-server -p sofya-wire\"
      [ $ONLY != build ] || exec cargo build --release --locked -p sofya-cli -p sofya-server
      cargo build --locked \$crates
      cargo test --locked --no-fail-fast \$crates
      cargo test --release --locked -p sofya-server -- --ignored"'
