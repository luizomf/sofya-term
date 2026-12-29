# For tools/rpm.sh, which builds both programs and gives the folder where everything is already in its place.
Name: sofya-term
Version: %{version}
Release: %{when}%{?dist}
Summary: A terminal that stays when its window closes
License: MIT
URL: https://github.com/luizomf/sofya-term
# Vulkan has no name that rpm would find in the program: it's looked for when it runs, as Wayland's is.
Requires: vulkan-loader, libwayland-client, libxkbcommon, fontconfig
Recommends: mesa-vulkan-drivers, xdg-utils, pipewire-utils, google-noto-color-emoji-fonts, (kdialog or zenity)

%global debug_package %{nil}
%global __brp_check_rpaths %{nil}

%description
Sofya keeps each shell in a program of its own, and a window only shows it: close the window, and what was running
goes on.

%install
cp -a %{staged}/. %{buildroot}/

%files
%license /usr/share/licenses/sofya-term
/usr/bin/sofya
/usr/bin/sofya-server
/usr/share/applications/io.github.luizomf.sofya-term.desktop
/usr/share/icons/hicolor/scalable/apps/io.github.luizomf.sofya-term.svg
/usr/share/sofya-term
