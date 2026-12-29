# Sofya on Linux

The same app, with the same sessions, panel and commands. It takes a desktop on Wayland and a GPU with Vulkan. It was tried on
Fedora with KDE. On GNOME nobody has worked in it yet: a drop, the middle button, a notification, a link, a touchpad, quitting and what comes
back after a logout were tried there once. The others should do.

## Install

[Installing Sofya](install.md#on-linux) has the packages to download, for Debian 12, Ubuntu 22.04, Fedora 44 and what is newer. To make both
yourself, for the processor of the machine that builds them, it takes Docker and nothing else, on any system:

```sh
tools/packages.sh                # target/packages, or just packages
sudo apt install ./target/packages/*.deb
```

Only what is committed goes in. `just test-packages` installs them in each of those that are in support, opens a window where nobody sees it, and removes
them. On a desktop only the one for Fedora on ARM was used.

The driver for the GPU, of `mesa-vulkan-drivers` or of who made the GPU, is only recommended, and without one no window opens. `sudo apt remove
sofya-term` ends no shell: end first those that you don't want, since then no command is left to do it.

With no Docker, on Fedora:

```sh
sudo dnf install cairo-gobject-devel gcc glib2-devel pango-devel rpm-build
brew install just zig            # or as https://just.systems and https://ziglang.org say: it takes Zig 0.17
just setup                       # once: the tools, by brew
just rpm                         # target/rpm/sofya-term-VERSION.rpm, for this Fedora and newer ones
sudo dnf install target/rpm/*.rpm
```

Rust comes from [rustup](https://rustup.rs). Elsewhere `cargo build --release -p sofya -p sofya-server` makes `sofya` and
`sofya-server`, which go side by side in a folder of your `PATH`. Copy them there:

```sh
install -m 755 target/release/sofya target/release/sofya-server ~/.local/bin/
```

A link into `target` is still a copy for trying things out, with the sessions of all the others there: the next build that you try could end the
shells that you work in. The entry for the menu and the icon are in `tools/linux`, and both have to be
called `io.github.luizomf.sofya-term`, or the desktop doesn't know whose the windows are.

**A machine with no desktop**, such as a server, needs only the server and the commands, for [a window of another
one](using.md#other-machines) to show its shells. The app puts them there itself: type `sofya` at the end of an ssh, and
say yes. `just kits` makes what it takes along, in `target/kits`: two programs for each kind of processor, linked with all that they need, so
the same ones run on any distribution. Those were tried on Debian 12 and 13, Ubuntu 22.04 and 24.04, Fedora and Alpine, as root and as another user, on ARM and
on an emulated x86-64: `just test-kits`. To build them there instead: `cargo build --release -p sofya-cli -p sofya-server`, and `sofya-cli`
goes in `~/.local/bin` as `sofya`, with `sofya-server` beside it.

Nothing has to run there meanwhile. A shell stays when the ssh that began it is cut or logs out, and also when a job of systemd began it.
Debian, Ubuntu and Fedora come that way. Where an administrator had logind end all that a user leaves behind (`KillUserProcesses=yes` in
`logind.conf`), the shells go with the logout, as those of tmux do, but not root's. There `loginctl enable-linger`, once, as that
user and before the first window, keeps them; where that's refused, `sudo loginctl enable-linger NAME`.

## Keys

Control and Shift together stand for Command: where [the table](using.md#keys-and-mouse) says Command C, it's Control Shift C. With Alt too,
they stand for Shift and Command: `sofya list-keys` says them all as they are here. Control Shift Alt W ends a window for good, and Control Shift Alt T brings back a tab. Control B is the same.

These work too, as in Ghostty:

| | |
| --- | --- |
| Control +, Control -, Control 0 | larger letters, smaller, and back |
| Control Tab, Control Shift → | to the next tab |
| Control Shift Tab, Control Shift ← | to the one before |
| Alt 1 to 8, Alt 9 | to that tab, to the last one |
| Control Enter, F11 | full screen, and back |
| Control Insert, Shift Insert | copy, paste |
| Shift Page Up, Page Down, Home, End | through what scrolled away |
| Control Shift Page Up, Page Down | to where a command began |
| Control Shift , | read the settings again |
| Control Shift Q | quit; the next time the windows are back with their tabs |
| Control, and Control click | on a link, show where it goes, and open it |

The middle button of the mouse pastes what was selected last, in any program, and what you select here is for it in the others. The clipboard stays
as it is. In a program that takes the whole screen, as vim or less, it takes Shift: it may have a use of its own for that button. One that
takes the mouse and not the whole screen, as fzf with a height, gets the click and the text.

A file dragged into the window is typed as its path, and a text as it is. In a tab of another machine that sends
[the file](using.md#in-a-tab-of-another-machine) first, and so does Control Shift V with the file or the picture that you copied. Control V sends a picture
in Claude Code, as there.

The window has the title bar of the desktop, on KDE in the colors of [the theme](settings.md). GNOME draws none: there it
has one like those of GNOME, light or dark as the theme is. Control Shift Alt D takes it away, as on a Mac: then the edges still pull, and the
three dots at the top move the window.

Two things of a Mac have no key here, since the desktop has its own: closing a window with all its tabs (Alt F4, or the cross), and the list of emoji.

Closing the last window ends the app too, and what runs goes on, but only quitting, or logging out, brings those windows back the next time.
Starting it again while it runs opens a tab.

A click on a notification brings the window to the front with the right tab, and so does starting it again. For that the desktop has to give its word
(`xdg-activation`), as KDE and GNOME do; without it, the right tab is there when you go to the window. The browser comes to the front the same way when you
click on a link here.

## Fonts

Without one in [the settings](settings.md), it's FiraCode Nerd Font or JetBrains Mono if you have them, or else what your desktop has for
`monospace`. Icons, as those of many prompts, need one of the [Nerd Fonts](https://www.nerdfonts.com).

## What is missing

- The middle button in vim or less without Shift: only the server knows whether a program has the mouse, and it has no way to tell the window yet.
- Where a window was isn't remembered, only its size. A desktop puts a window back only if it's asked before the window first shows
  (`xdg-session-management`), and the library for windows shows it at once. KDE can do it by itself: More Actions, Configure Special Window Settings in the menu of the
  title bar, and there Position, Remember.
- X11, for good.
