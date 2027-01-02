#!/bin/bash
# Makes target/deb/sofya-term_VERSION.deb, for the release of Debian or Ubuntu that this machine has, and newer ones. packages.sh
# runs this on the oldest that is supported.
set -euo pipefail
cd "$(dirname "$0")/.."
folder=$PWD/target/deb
staged=$folder/staged
doc=/usr/share/doc/sofya-term
rm -rf "$folder"
tools/staged.sh "$staged" $doc
mv "$staged$doc/LICENSE" "$staged$doc/copyright" # the name that it has there
# dpkg-shlibdeps finds the libraries that these need, with their versions. It wants a file with the name of the package.
mkdir "$folder/debian"
printf 'Source: sofya-term\n\nPackage: sofya-term\nArchitecture: any\n' > "$folder/debian/control"
linked=$(cd "$folder" && dpkg-shlibdeps -O staged/usr/bin/*)
# When it was committed, so that a newer build has a higher number.
when=$(TZ=UTC0 git log -1 --format=%cd --date=format-local:%Y%m%d%H%M%S)
version=$(cargo pkgid -p sofya | sed 's/.*[#@]//')
mkdir "$staged/DEBIAN"
# Vulkan and Wayland aren't linked but loaded when it runs, so dpkg-shlibdeps doesn't find them.
cat > "$staged/DEBIAN/control" <<END
Package: sofya-term
Version: $version-$when
Architecture: $(dpkg --print-architecture)
Maintainer: Luiz Otávio Miranda <luizomf@gmail.com>
Installed-Size: $(du -ks --apparent-size --exclude=DEBIAN "$staged" | cut -f 1)
Depends: ${linked#shlibs:Depends=}, libvulkan1, libwayland-client0, libxkbcommon0
Recommends: mesa-vulkan-drivers | vulkan-icd, xdg-utils, pipewire-bin, fonts-noto-color-emoji, zenity | kdialog
Section: x11
Priority: optional
Homepage: https://github.com/luizomf/sofya-term
Description: terminal that stays when its window closes
 Sofya keeps each shell in a program of its own, and a window only shows it:
 close the window, and what was running goes on.
END
dpkg-deb --root-owner-group -Zxz --build "$staged" "$folder" >&2
ls "$folder"/*.deb
