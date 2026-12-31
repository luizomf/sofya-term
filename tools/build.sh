#!/bin/bash
# Builds the programs in target/release for others to use: they know their commit, and have no path of whoever built them. The
# arguments go to `cargo build`: tools/build.sh -p sofya -p sofya-server
set -euo pipefail
cd "$(dirname "$0")/.."
commit() { git describe --always --dirty --exclude='*' 2> /dev/null || true; }
SOFYA_COMMIT=$(commit)
export SOFYA_COMMIT
# A panic names its source file, with the home of whoever built it. This is added to the flags of a Cargo config, which RUSTFLAGS
# would replace.
cargo build --release --locked --config "build.rustflags = ['--remap-path-prefix=$HOME=~']" "$@"
[[ $(commit) == "$SOFYA_COMMIT" ]] || { echo "it was $SOFYA_COMMIT when the build began, and is $(commit): build again" >&2; exit 1; }
[[ $# -gt 0 ]] || set -- sofya sofya-server
for name; do
  [[ $name == sofya* ]] || continue
  program=${CARGO_TARGET_DIR:-target}/release/$name
  grep -qaF "$SOFYA_COMMIT" "$program" || { echo "$program doesn't say that it's $SOFYA_COMMIT" >&2; exit 1; }
  if grep -qaF "$HOME/" "$program"; then
    echo "the path of your home is in $program: does RUSTFLAGS or a Cargo config replace the flag?" >&2
    exit 1
  fi
done
