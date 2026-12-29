# Sofya on Linux

The same app, with the same sessions, panel and commands. It needs a desktop on Wayland and a GPU with Vulkan. It was tried on
Fedora with KDE. On GNOME only a few things were tried, once: nobody has worked in it yet.

## Install

[Installing Sofya](install.md#on-linux) has the packages, for Debian 12, Ubuntu 22.04, Fedora 44 and what is newer. Until the first release
is out, or to make your own, there are two ways.

**With Docker,** on any distribution, and nothing else:

```sh
tools/packages.sh                                  # a .deb and an .rpm for the processor of this machine
sudo apt install ./target/packages/*.deb           # or: sudo dnf install target/packages/*.rpm
```

It packs what is committed. The `.deb` recommends `mesa-vulkan-drivers`: without a driver for your GPU no window opens.

**Without Docker,** on Fedora. The first build takes about ten minutes:

```sh
sudo dnf install cairo-gobject-devel gcc glib2-devel just pango-devel rpm-build
curl -sSf https://sh.rustup.rs | sh                # Rust
. ~/.cargo/env
curl -L "https://ziglang.org/download/0.17.0/zig-$(uname -m)-linux-0.17.0.tar.xz" | tar -xJ -C ~
export PATH=~/zig-$(uname -m)-linux-0.17.0:$PATH   # Fedora's own Zig is older
cargo install --locked --features cli cargo-about  # lists the licenses that go in the package
just rpm
sudo dnf install target/rpm/*.rpm
```

**Only the programs,** elsewhere. On Ubuntu the libraries are `build-essential libpango1.0-dev`, and it takes Rust and Zig as above:

```sh
cargo build --release -p sofya -p sofya-server
mkdir -p ~/.local/bin
install -m 755 target/release/sofya target/release/sofya-server ~/.local/bin/
```

Copy them, and don't link: what is in `target` is a copy for trying things out, with sessions of its own. For the menu and the icon, take the
two files in `tools/linux`, and name both `io.github.luizomf.sofya-term`.

`sudo apt remove sofya-term` ends no shell. End those that you don't want first, since then no command is left to do it.

### A machine with no desktop

A server needs no package. Type `sofya` at the end of an `ssh`, and [the app puts it there](using.md#other-machines). It was tried on Debian 12 and
13, Ubuntu 22.04 and 24.04, Fedora and Alpine, on ARM and on an emulated x86-64. To build it there instead: `cargo build --release -p sofya-cli -p
sofya-server`, and `sofya-cli` goes in `~/.local/bin` with the name `sofya`, beside `sofya-server`.
Those two also show your windows [in any terminal](using.md#in-any-other-terminal), by `ssh` or at the console.

Its shells stay when you log out. If an administrator had the system end them (`KillUserProcesses=yes` in `logind.conf`), run
`loginctl enable-linger` once, before the first window.

## Keys

`Ctrl+Shift` takes the place of `Cmd`, and `Ctrl+Shift+Alt` that of `Shift+Cmd`. `Ctrl+B` is the same. [The table](using.md#keys-and-mouse) has them all,
and `sofya list-keys` prints them.

- **The middle button** pastes what was selected last, in any program. In vim or less hold `Shift` too, since they may have a use of
  their own for it.
- **`Ctrl`+click** opens a link, and `Ctrl` shows where it goes.
- **Quit with `Ctrl+Shift+Q`** to have your app windows back the next time. If you only close the last one, the app ends and what runs goes on,
  but only the shells come back: they're in the panel.

The app window has the title bar of the desktop. GNOME draws none, so there Sofya has its own. `Ctrl+Shift+Alt+D` takes it away: then the edges still
resize, and the three dots at the top move the window.

## Fonts

Without one in [the settings](settings.md), Sofya takes FiraCode Nerd Font or JetBrains Mono if you have them, or else your
desktop's `monospace`. The icons of many prompts need one of the [Nerd Fonts](https://www.nerdfonts.com).

## What is missing

- The middle button in vim or less without `Shift`: only the server knows whether a program has the mouse, and it can't tell the window yet.
- Where a window was isn't remembered, only its size. KDE can do it by itself: right-click the title bar, More Actions, Configure Special Window
  Settings, Position, Remember.
- X11, for good.
