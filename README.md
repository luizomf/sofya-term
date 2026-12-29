# Sofya Term

A terminal for macOS and Linux whose shells outlive their windows. Why another terminal? Uai.

Close the window, or let it crash, and what was running goes on: the next window finds it as it was. Sofya is two
programs, a server that keeps the shell and the screen, and a window that shows them. The emulator inside is
[Ghostty's](https://lib.ghostty.org/vt/), and Metal or Vulkan paints the window.

![Three tabs, and letters, icons, emoji, underlines and boxes in the first one](docs/window.png)

It has tabs, search, links, images (the Kitty protocol), notifications, dead keys and input methods. You choose a font
and a theme, and there's nothing else to set.

**It's new.** This is 0.1, with one user, its author, who uses it every day, on a Mac: macOS 13 is the
oldest that the app accepts, and nobody tried one that old yet. The window on Linux is newer still: it takes a desktop on
Wayland, was only tried in KDE's, and [some things are missing](docs/linux.md#what-is-missing). In one way it's
[less safe than Ghostty](docs/permissions.md#less-safe-than-in-ghostty): there is no secure keyboard entry.

## Install

There is no download yet. To build it you need [Rust](https://rustup.rs), [Zig](https://ziglang.org/download/) 0.17
(`brew install zig`), [just](https://just.systems) (`brew install just`) and Xcode's command line tools
(`xcode-select --install`).

```sh
just setup    # once: the tools
just app      # target/Sofya.app
```

On Linux see [Sofya on Linux](docs/linux.md#install), which has other keys too: Control and Shift where these say Command.

Move `target/Sofya.app` to Applications and open it. [Permissions](docs/permissions.md) says what a yes means when
macOS asks for something in the name of Sofya.

## First steps

Closing a tab or a window leaves what runs in it running, and opening Sofya brings it back. A tab with nothing but a
prompt just closes, unless you gave it a name or a second window. To end a shell, leave it as
always (`exit`), or press Shift Command W. A tab can hold many windows, as in tmux:
[sessions and windows](docs/using.md#sessions-and-windows) says how to open them, find them and put them to sleep.

| | |
| --- | --- |
| Command T, Command N | a new terminal in a tab, in a window of the app |
| Command P | the panel: some letters and Enter go to any window of any session |
| Control B, then `c` | another window in this session |
| Control B, then `L` | back to the session where you were before, on any machine |
| Control B, then `d` | leave the session, for the prompt where this tab began |
| Control B, then `<` or `>` | move this window along the row; dragging it does too |
| Control B, then `x` | put this window to sleep and go back to the last one; going to it wakes it |
| Command 1 to 9, Control Tab | go to another tab |
| Command W | close the tab; what runs in it goes on |
| Shift Command W | end the window that shows, for good |
| Shift Command T | bring back the last tab or window that was closed |
| Command Q | put every window to sleep, and quit; if something runs, or a session that you made has no tab, it asks first, and Enter leaves them running |
| Command F | search |
| Command click | open the link under the mouse |
| Shift Command D | show the title bar, or hide it again |
| Command +, Command - | larger letters, smaller |

From a shell in Sofya, `sofya -e ssh somewhere` opens a tab that runs a command, and `sofya --help` shows the
rest.

## More

- [Using Sofya](docs/using.md): sessions, all the keys, search, images, notifications, tmux
- [Sofya on Linux](docs/linux.md): how to build it, its keys, and what is missing
- [Settings](docs/settings.md): the font and the theme
- [Permissions, and what is open](docs/permissions.md)
- [How it works](docs/design.md): the server, the window and what they say to each other
- [Building, testing and measuring](docs/developing.md)

Sofya is written with Claude, Anthropic's AI, directed by its author. A hook runs `just check` before each
push: strict lints, tests, licenses and secrets. To change something, start with [CLAUDE.md](CLAUDE.md): it's for
people as much as for agents.

## Thank you, tmux

Sessions, windows, Control B and the names of the commands are [tmux](https://github.com/tmux/tmux)'s, and so is all the
credit for them. Sofya's author lived in tmux for years and still loves it. The only wish was to have that in the terminal
itself, with nothing in between.

The ideas are theirs. The code was written from nothing, so the bugs are ours. And tmux does a lot that Sofya
doesn't, such as splits: it runs in here as well as anywhere.

## License

Copyright © 2026 Luiz Otávio Miranda

[MIT License](LICENSE). Code that came from another project says so where it is, and its notice is in
`licenses`: Ghostty, and Nerd Fonts for the table of icons. The other notices there are for code that the
build puts in the programs: what libghostty-vt brings along, and crates whose own notice is missing or hard to
find. The app has them all inside, with a list of every crate.
