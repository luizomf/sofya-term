#!/bin/bash
# Builds both programs and puts all that a package has in its place, for rpm.sh and deb.sh: staged.sh FOLDER LICENSES, where
# LICENSES is the folder where that system has those of a package.
set -euo pipefail
cd "$(dirname "$0")/.."
command -v cargo-about > /dev/null || { echo "cargo-about isn't here: brew install cargo-about, or see docs/linux.md" >&2; exit 1; }
tools/build.sh -p sofya -p sofya-server
tools/kits.sh
name=io.github.luizomf.sofya-term
staged=$1
licenses=$staged$2
install -D -m 755 -t "$staged/usr/bin" target/release/sofya target/release/sofya-server
strip "$staged"/usr/bin/*
install -D -m 644 -t "$staged/usr/share/sofya-term/kits" target/kits/about target/kits/*.tar.gz # for other machines: see cli/src/bring.rs
install -D -m 644 -t "$staged/usr/share/sofya-term/kits/licenses" target/kits/licenses/*
install -D -m 644 tools/linux/sofya.desktop "$staged/usr/share/applications/$name.desktop"
install -D -m 644 tools/linux/sofya.svg "$staged/usr/share/icons/hicolor/scalable/apps/$name.svg"
install -D -m 644 -t "$licenses" LICENSE licenses/*
cargo about generate --workspace --locked --fail -o "$licenses/crates.txt" tools/notices.hbs
install -m 644 "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$licenses/rust.html"
if grep -rqF "$HOME" "$staged"; then
  echo "the path of your home is in there: does RUSTFLAGS or a Cargo config replace the flag in build.sh?" >&2
  exit 1
fi
