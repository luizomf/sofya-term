#!/bin/bash
# Makes target/deb/sofya-term_VERSION.deb in Docker, whatever this machine runs. With `test` it tries the one that is there, in a
# container of each release that it's for.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1:-} == test ]]; then
  # Those that get security updates from Debian or Ubuntu for free. The oldest is in debian.dockerfile too.
  for release in ${2:-ubuntu:22.04 debian:12 ubuntu:24.04 debian:13 ubuntu:26.04 ubuntu:26.10}; do
    echo "$release"
    docker run --rm --init -i "$release" bash -c "$(< tools/linux/installed.sh)" < target/deb/*.deb
  done
  exit
fi
[[ -z $(git status --porcelain) ]] || echo "what isn't committed doesn't go in" >&2
# Built on a newer release, it would ask for a C library that the older ones don't have.
tar -c rust-toolchain.toml tools/linux/debian.dockerfile | docker build --quiet --load -t sofya-deb -f tools/linux/debian.dockerfile - >&2
volume=$(tools/linux.sh target)-deb # which linux.sh removes too, by these labels
docker volume create --label sofya.host="$(uname -n)" --label sofya.worktree="$(pwd -P)" "$volume" > /dev/null
rm -rf target/deb
mkdir -p target/deb
nice=$(($(ps -o nice= -p $$))) # Docker wouldn't know how nice this is
# All goes through pipes, so that no file here is of the container's root.
git bundle create --quiet - HEAD |
  docker run --rm --init -i -v "$volume:/root" -e CARGO_BUILD_JOBS sofya-deb nice -n "$nice" bash -euo pipefail -c '
    cat > /tmp/sofya.bundle
    git -c advice.detachedHead=false clone --quiet /tmp/sofya.bundle /src
    cd /src
    mkdir -p /root/target
    ln -s /root/target target
    tools/deb.sh >&2
    cd target/deb
    tar -c -- *.deb' |
  tar -x -C target/deb
ls "$PWD"/target/deb/*.deb
