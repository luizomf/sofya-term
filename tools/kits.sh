#!/bin/bash
# Makes target/kits: the server and the commands for Linux, for each kind of processor, which an app takes along to put on machines
# that have none. They are linked with all that they need, so one runs on any distribution. `about` says of which commit they
# are, by its date, and the sum of each file. The same commit makes the same files on the same system.
set -euo pipefail
cd "$(dirname "$0")/.."
command -v zig > /dev/null || { echo "zig isn't here: the README says which one" >&2; exit 1; }
command -v cargo-about > /dev/null || { echo "cargo-about isn't here: brew install cargo-about, or see docs/linux.md" >&2; exit 1; }
commit() { git describe --always --dirty --exclude='*' 2> /dev/null || true; }
SOFYA_COMMIT=$(commit)
export SOFYA_COMMIT
# What isn't of a commit is newer than any.
date=$(git log -1 --format=%ct 2> /dev/null || date +%s)
[[ $SOFYA_COMMIT != *-dirty ]] || date=$(date +%s)
new=target/new-kits
rm -rf $new
mkdir -p $new/licenses
echo "$date" > $new/about
# Of nobody: for root tar would give them to whoever has the number of who made this.
if [[ $(tar --version) == *GNU* ]]; then owner=(--owner=0 --group=0); else owner=(--uid 0 --gid 0); fi
targets=()
for kind in x86_64 aarch64; do
  target=$kind-unknown-linux-musl
  targets+=(--target "$target")
  rustup target add $target 2> /dev/null
  # Rust has a linker of its own for these, and all that they link with.
  cargo build --release --locked --target $target -p sofya-cli -p sofya-server --config 'profile.release.strip = true' \
    --config "build.rustflags = ['--remap-path-prefix=$HOME=~']" --config "target.$target.linker = 'rust-lld'"
  mkdir $new/$kind
  install -m 755 target/$target/release/sofya-cli $new/$kind/sofya
  install -m 755 target/$target/release/sofya-server $new/$kind/
  for program in "$new/$kind"/*; do
    if grep -qaF "$HOME" "$program"; then
      echo "the path of your home is in $program: does RUSTFLAGS or a Cargo config replace the flag?" >&2
      exit 1
    fi
    grep -qaF "$SOFYA_COMMIT" "$program" || { echo "$program doesn't say that it's $SOFYA_COMMIT" >&2; exit 1; }
  done
  TZ=UTC0 touch -t 202601010000 $new/$kind/*
  # Nor what only a Mac knows of a file.
  COPYFILE_DISABLE=1 tar -c --format ustar --numeric-owner "${owner[@]}" -C $new/$kind sofya sofya-server | gzip -9n > $new/$kind.tar.gz
  rm -r ${new:?}/$kind
  # Fedora has only the first of these, and a Mac may have only the second. By itself on its line, or `echo` would hide that it failed.
  if command -v sha256sum > /dev/null; then sum=$(sha256sum $new/$kind.tar.gz); else sum=$(shasum -a 256 $new/$kind.tar.gz); fi
  echo "$kind ${sum%% *}" >> $new/about
done
[[ $(commit) == "$SOFYA_COMMIT" ]] || { echo "it was $SOFYA_COMMIT when the build began, and is $(commit): build again" >&2; exit 1; }
# Those of the app are for what a Mac has. What isn't a crate is in the folder `licenses`, for both.
for crate in cli server; do
  cargo about generate tools/notices.hbs -m $crate/Cargo.toml -c about.toml "${targets[@]}" --locked --fail -o $new/licenses/$crate.txt
done
rm -rf target/kits
mv $new target/kits
