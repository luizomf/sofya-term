#!/bin/bash
# Makes the .deb and the .rpm in Docker, in target/packages, whatever this machine runs: they're for its processor. With `test` it
# tries those that are there, in a container of each release that they're for, or of the ones named after it.
set -euo pipefail
cd "$(dirname "$0")/.."
if [[ ${1:-} == test ]]; then
  shift
  # Those that get security updates for free. The oldest is in packages.dockerfile too.
  [[ $# -gt 0 ]] || set -- ubuntu:22.04 debian:12 ubuntu:24.04 debian:13 ubuntu:26.04 ubuntu:26.10 fedora:44 fedora:45
  for release; do
    echo "$release"
    kind=deb
    [[ $release != fedora:* ]] || kind=rpm
    docker run --rm --init -i "$release" bash -c "$(< tools/linux/installed.sh)" < "$(echo target/packages/*.$kind)"
  done
  exit
fi
[[ -z $(git status --porcelain) ]] || echo "what isn't committed doesn't go in" >&2
# Built on a newer release, they would ask for a C library that the older ones don't have.
tar -c rust-toolchain.toml tools/linux/packages.dockerfile | docker build --quiet --load -t sofya-packages -f tools/linux/packages.dockerfile - >&2
volume=$(tools/linux.sh target)-packages # which linux.sh removes too, by these labels
docker volume create --label sofya.host="$(uname -n)" --label sofya.worktree="$(pwd -P)" "$volume" > /dev/null
rm -rf target/packages
mkdir -p target/packages
nice=$(($(ps -o nice= -p $$))) # Docker wouldn't know how nice this is
# All goes through pipes, so that no file here is of the container's root.
git bundle create --quiet - HEAD |
  docker run --rm --init -i -v "$volume:/root" -e CARGO_BUILD_JOBS sofya-packages nice -n "$nice" bash -euo pipefail -c '
    cat > /tmp/sofya.bundle
    git -c advice.detachedHead=false clone --quiet /tmp/sofya.bundle /src
    cd /src
    mkdir -p /root/target
    ln -s /root/target target
    tools/deb.sh >&2
    tools/rpm.sh >&2
    # The same names in each version, for a link that stays. The version is inside.
    mkdir /packages
    mv target/deb/*.deb "/packages/sofya-term-$(dpkg --print-architecture).deb"
    mv target/rpm/*.rpm "/packages/sofya-term-$(uname -m).rpm"
    tar -c -C /packages .' |
  tar -x -C target/packages
ls "$PWD"/target/packages/*
