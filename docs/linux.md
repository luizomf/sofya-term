# Sofya on Linux

The same app, with the same sessions, panel and commands. It takes a desktop on Wayland and a GPU with Vulkan. It was tried on
Fedora with KDE; GNOME and the others should do, and nobody has looked.

## Install

There is no download yet. To build it on Fedora:

```sh
sudo dnf install cairo-gobject-devel gcc glib2-devel pango-devel rpm-build
brew install just zig            # or as https://just.systems and https://ziglang.org say: it takes Zig 0.17
just setup                       # once: the tools, by brew
just rpm                         # target/rpm/sofya-term-VERSION.rpm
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

**A machine with no desktop** needs only the server and the commands, for [a window of another one](using.md#other-machines) to show
its shells: `cargo build --release -p sofya-cli -p sofya-server`, and `sofya-cli` goes in `~/.local/bin` as `sofya`, with `sofya-server` beside it.
Nothing has to run there meanwhile. A shell stays when the ssh that began it is gone, and also when a job of systemd began it.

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
| Control, and Control click | on a link, show where it goes, and open it |

The middle button of the mouse pastes what was selected last, in any program, and what you select here is for it in the others. The clipboard stays
as it is. A program that takes the whole screen, as vim, may have its own use for that button, so there it takes Shift.

A file dragged into the window is typed as its path, and a text as it is. In a tab of another machine that sends
[the file](using.md#in-a-tab-of-another-machine) first, and so does Control Shift V with the file or the picture that you copied. Control V sends a picture
in Claude Code, as there.

The window has the title bar of the desktop. Control Shift Alt D takes it away, as on a Mac: then the edges still pull, and the three dots at the
top move the window.

Three things of a Mac have no key here: closing a window with all its tabs, which the desktop does (Alt F4, or the cross), the list of emoji,
which the desktop has too, and quitting.

Nothing here quits the app: it leaves with its last window, and what runs goes on. Starting it again while it runs opens a tab.

A click on a notification brings the window to the front with the right tab, and so does starting it again. For that the desktop has to give its word
(`xdg-activation`), as KDE does; without it, the right tab is there when you go to the window. The browser comes to the front the same way when you
click on a link here.

## Fonts

Without one in [the settings](settings.md), it's FiraCode Nerd Font or JetBrains Mono if you have them, or else what your desktop has for
`monospace`. Icons, as those of many prompts, need one of the [Nerd Fonts](https://www.nerdfonts.com).

## What is missing

- Where a window was isn't remembered, only its size: Wayland tells nobody.
- Many characters that are all new, as a first screen of Chinese, take a third of a second: here one thread at a time reads the fonts.
- X11, for good.
