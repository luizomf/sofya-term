#!/bin/bash
# Make target/rpm/sofya-term-VERSION.rpm, for Fedora and what is like it, with what is built on this machine.
set -euo pipefail
cd "$(dirname "$0")/.."
command -v rpmbuild > /dev/null || { echo "rpmbuild isn't here: install rpm-build" >&2; exit 1; }
staged=$PWD/target/rpm/staged
rm -rf target/rpm
tools/staged.sh "$staged" /usr/share/licenses/sofya-term
# By when it was committed: with the same number, or a lower one, dnf keeps what is installed.
when=$(TZ=UTC0 git log -1 --format=%cd --date=format-local:%Y%m%d%H%M%S)
version=$(cargo pkgid -p sofya | sed 's/.*[#@]//')
# It would say the name of this machine too.
rpmbuild -bb --quiet --define "_topdir $PWD/target/rpm" --define "_rpmdir $PWD/target/rpm" --define "_buildhost localhost" \
  --define "version $version" --define "when $when" --define "staged $staged" \
  --define "_rpmfilename %{NAME}-%{VERSION}-%{RELEASE}.%{ARCH}.rpm" tools/linux/sofya.spec
[[ $(rpm -qp --qf '%{BUILDHOST}' target/rpm/*.rpm) == localhost ]] || { echo "the package says which machine made it" >&2; exit 1; }
ls "$PWD"/target/rpm/*.rpm
