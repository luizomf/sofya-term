#!/bin/bash
# Builds the programs to give to somebody, for bundle.sh and rpm.sh, in target/release: they say their commit and no path of
# who built them. What it's given goes to `cargo build`.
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
for program in sofya sofya-server; do
  grep -qaF "$SOFYA_COMMIT" "target/release/$program" || { echo "$program doesn't say that it's $SOFYA_COMMIT" >&2; exit 1; }
done
