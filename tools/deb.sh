#!/bin/bash
# Make target/deb/sofya-term_VERSION.deb with what is built on this machine, so for its release of Debian or Ubuntu and newer
# ones. For all that are in support, packages.sh runs it on the oldest.
set -euo pipefail
cd "$(dirname "$0")/.."
folder=$PWD/target/deb
staged=$folder/staged
doc=/usr/share/doc/sofya-term
rm -rf "$folder"
tools/staged.sh "$staged" $doc
mv "$staged$doc/LICENSE" "$staged$doc/copyright" # the name that it has there
# What is linked says by itself which version it takes, as of when these were built. It reads the name in a file of theirs.
mkdir "$folder/debian"
printf 'Source: sofya-term\n\nPackage: sofya-term\nArchitecture: any\n' > "$folder/debian/control"
linked=$(cd "$folder" && dpkg-shlibdeps -O staged/usr/bin/*)
# By when it was committed: a lower number than what is installed would be a step back.
when=$(TZ=UTC0 git log -1 --format=%cd --date=format-local:%Y%m%d%H%M%S)
version=$(cargo pkgid -p sofya | sed 's/.*[#@]//')
mkdir "$staged/DEBIAN"
# Vulkan and Wayland aren't linked: they're looked for when it runs.
cat > "$staged/DEBIAN/control" <<END
Package: sofya-term
Version: $version-$when
Architecture: $(dpkg --print-architecture)
Maintainer: Luiz Otávio Miranda <luizomf@gmail.com>
Installed-Size: $(du -ks --apparent-size --exclude=DEBIAN "$staged" | cut -f 1)
Depends: ${linked#shlibs:Depends=}, libvulkan1, libwayland-client0, libxkbcommon0
Recommends: mesa-vulkan-drivers | vulkan-icd, xdg-utils, pipewire-bin, fonts-noto-color-emoji, kdialog | zenity
Section: x11
Priority: optional
Homepage: https://github.com/luizomf/sofya-term
Description: terminal that stays when its window closes
 Sofya keeps each shell in a program of its own, and a window only shows it:
 close the window, and what was running goes on.
END
dpkg-deb --root-owner-group -Zxz --build "$staged" "$folder" >&2
ls "$folder"/*.deb
