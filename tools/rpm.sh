#!/bin/bash
# Make target/rpm/sofya-term-VERSION.rpm, for Fedora and what is like it, with what is built on this machine.
set -euo pipefail
cd "$(dirname "$0")/.."
for tool in cargo-about rpmbuild; do
  command -v $tool > /dev/null || { echo "$tool isn't here: run just setup" >&2; exit 1; }
done
tools/build.sh -p sofya -p sofya-server
name=io.github.luizomf.sofya-term
staged=$PWD/target/rpm/staged
rm -rf target/rpm
install -D -m 755 -t "$staged/usr/bin" target/release/sofya target/release/sofya-server
strip "$staged"/usr/bin/*
install -D -m 644 tools/linux/sofya.desktop "$staged/usr/share/applications/$name.desktop"
install -D -m 644 tools/linux/sofya.svg "$staged/usr/share/icons/hicolor/scalable/apps/$name.svg"
licenses=$staged/usr/share/licenses/sofya-term
install -D -m 644 -t "$licenses" LICENSE licenses/*
cargo about generate --workspace --locked --fail -o "$licenses/crates.txt" tools/notices.hbs
install -m 644 "$(rustc --print sysroot)/share/doc/rust/COPYRIGHT-library.html" "$licenses/rust.html"
if grep -rqF "$HOME" "$staged"; then
  echo "the path of your home is in there: does RUSTFLAGS or a Cargo config replace the flag in build.sh?" >&2
  exit 1
fi
# By when it was committed: with the same number, or a lower one, dnf keeps what is installed.
when=$(TZ=UTC0 git log -1 --format=%cd --date=format-local:%Y%m%d%H%M%S)
version=$(cargo pkgid -p sofya | sed 's/.*[#@]//')
# It would say the name of this machine too.
rpmbuild -bb --quiet --define "_topdir $PWD/target/rpm" --define "_rpmdir $PWD/target/rpm" --define "_buildhost localhost" \
  --define "version $version" --define "when $when" --define "staged $staged" \
  --define "_rpmfilename %{NAME}-%{VERSION}-%{RELEASE}.%{ARCH}.rpm" tools/linux/sofya.spec
[[ $(rpm -qp --qf '%{BUILDHOST}' target/rpm/*.rpm) == localhost ]] || { echo "the package says which machine made it" >&2; exit 1; }
ls "$PWD"/target/rpm/*.rpm
