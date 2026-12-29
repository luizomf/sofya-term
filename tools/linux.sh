#!/bin/bash
# Tests what works without a window on Linux, in Docker: the servers, the list and the commands.
# With `build` it only builds the programs, for far.sh, and with `target` it says in which volume. Each worktree has its own, or
# one would test what another built meanwhile. What cargo downloads is in one for all of them, sofya-cargo.
set -euo pipefail
cd "$(dirname "$0")/.."
worktree=$(pwd -P)
target=sofya-target-$(printf %s "$worktree" | cksum | cut -d ' ' -f 1)
if [[ ${1:-} == target ]]; then
  echo "$target"
  exit
fi
host=$(uname -n)
docker volume create --label sofya.host="$host" --label sofya.worktree="$worktree" "$target" >/dev/null
# The volumes of worktrees that are gone go too, but only of this machine, which another may lend its Docker to, and only when the
# folder where they were is there, or it may be on a disk that isn't now. macOS asks its user before a look into some folders.
for volume in $(docker volume ls -q --filter label=sofya.host="$host"); do
  of=$(docker volume inspect -f '{{index .Labels "sofya.worktree"}}' "$volume") || continue
  case $of in "$worktree" | "$HOME"/Desktop/* | "$HOME"/Documents/* | "$HOME"/Downloads/*) continue ;; esac
  if [[ $of == /*/* && -r ${of%/*} && -x ${of%/*} && ! -e $of ]]; then
    docker volume rm "$volume" &>/dev/null || true # somebody may still use it
  fi
done
# The files go in through a pipe: of a folder that it shares, Docker on a Mac keeps every file open.
git ls-files -co --exclude-standard -z | while IFS= read -r -d '' file; do [[ ! -e $file ]] || printf '%s\0' "$file"; done |
  tar -c --null -T - |
  docker run --rm --init -i -v "$target:/target" -v sofya-cargo:/usr/local/cargo/registry -e ONLY="${1:-test}" rust:1.100.1-alpine sh -euc '
    zig=0.17.0
    apk add -q --no-cache bash curl fish git imagemagick linux-headers musl-dev procps python3 tmux vim xz zsh
    [ -x /target/zig-$zig/zig ] || {
      # It builds what runs on the machines of others: the archive is the one that its site had when this was written, or none.
      case $(uname -m) in
        x86_64) sum=1cbe9df9f27e6b78d14ccbca43b6703a404ef79ef1c463de901d7f088d4e2026 ;;
        aarch64) sum=9e8d11661d4ae3bd57702a3832781e23ad151dde5798e16a5ccd503f65234ff8 ;;
      esac
      curl -sSfL -o /tmp/zig.tar.xz "https://ziglang.org/download/$zig/zig-$(uname -m)-linux-$zig.tar.xz"
      echo "$sum  /tmp/zig.tar.xz" | sha256sum -c - > /dev/null
      mkdir -p /target/zig-$zig
      tar xJf /tmp/zig.tar.xz --strip-components=1 -C /target/zig-$zig
      rm /tmp/zig.tar.xz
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
