#!/bin/bash
# Tests what works without a window on Linux, in Docker: the servers, the list and the commands.
# With `build` it only builds the programs, for far.sh, and with `target` it prints the volume where they are. Each worktree has its
# own volume, or one would test what another has built. They share sofya-cargo, with what cargo downloads.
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
# Removes the volumes of worktrees that are gone. Those of other machines that use this Docker stay, and so do those whose parent
# folder is gone too, since that may be on a disk that comes back. In the skipped folders macOS would ask the user.
for volume in $(docker volume ls -q --filter label=sofya.host="$host"); do
  of=$(docker volume inspect -f '{{index .Labels "sofya.worktree"}}' "$volume") || continue
  case $of in "$worktree" | "$HOME"/Desktop/* | "$HOME"/Documents/* | "$HOME"/Downloads/*) continue ;; esac
  if [[ $of == /*/* && -r ${of%/*} && -x ${of%/*} && ! -e $of ]]; then
    docker volume rm "$volume" &>/dev/null || true # somebody may still use it
  fi
done
# The files go in through a pipe, since Docker on a Mac keeps every file of a shared folder open.
git ls-files -co --exclude-standard -z | while IFS= read -r -d '' file; do [[ ! -e $file ]] || printf '%s\0' "$file"; done |
  tar -c --null -T - |
  docker run --rm --init -i -v "$target:/target" -v sofya-cargo:/usr/local/cargo/registry -e ONLY="${1:-test}" rust:1.100.1-alpine sh -euc '
    zig=0.17.0
    apk add -q --no-cache bash curl fish git imagemagick linux-headers musl-dev procps python3 tcsh tmux vim xz zsh
    [ -x /target/zig-$zig/zig ] || {
      # Zig builds what runs on the machines of others, so this only takes the archive with the checksum from when it was chosen.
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
    tar -xmf - -C /src # dated now, since cargo goes by dates, and a rebase during a build would leave old programs
    adduser -D -s /bin/zsh me # root is allowed too much, and /bin/sh would look like the default
    chown -R me /src /target /usr/local/cargo
    exec su -s /bin/sh me -c "set -e
      cd /src
      export PATH=/target/zig-$zig:/usr/local/cargo/bin:$PATH CARGO_TARGET_DIR=/target CARGO_HOME=/usr/local/cargo
      export LANG=C.UTF-8
      crates=\"-p sofya-cli -p sofya-kernel -p sofya-panes -p sofya-responsible -p sofya-server -p sofya-wire\"
      [ $ONLY != build ] || exec cargo build --release --locked -p sofya-cli -p sofya-server
      cargo build --locked \$crates
      cargo test --locked --no-fail-fast \$crates
      cargo test --release --locked -p sofya-server -- --ignored"'
