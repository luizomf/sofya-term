#!/bin/bash
# Builds the programs to install or to give to somebody, for bundle.sh and staged.sh too, in target/release: they say their
# commit and no path of who built them. What it's given goes to `cargo build`: tools/build.sh -p sofya -p sofya-server
set -euo pipefail
cd "$(dirname "$0")/.."
# `-dirty` when the files aren't those of the commit. Out of a git repository there's none to say.
commit() { git describe --always --dirty --exclude='*' 2> /dev/null || true; }
SOFYA_COMMIT=$(commit)
export SOFYA_COMMIT
# A panic says in which file it was, and that would be a path of whoever built it. Given this way it adds
# to the flags of a Cargo config, where RUSTFLAGS would take their place.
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
