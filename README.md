# Sofya Term

A terminal for macOS whose shells outlive their windows. Why another terminal? Uai.

Close the window, or let it crash, and what was running goes on: the next window finds it as it was. Sofya is two
programs, a server that keeps the shell and the screen, and a window that shows them. The emulator inside is
[Ghostty's](https://lib.ghostty.org/vt/), and Metal paints the window.

![Three tabs, and letters, icons, emoji, underlines and boxes in the first one](docs/window.png)

It has tabs, search, links, images (the Kitty protocol), notifications, dead keys and input methods. You choose a font
and a theme, and there's nothing else to set.

**It's new.** This is 0.1, with one user, its author, who uses it every day. It runs on Macs only: macOS 13 is the
oldest that the app accepts, and nobody tried one that old yet. In one way it's
[less safe than Ghostty](docs/permissions.md#less-safe-than-in-ghostty): there is no secure keyboard entry.

## Install

There is no download yet. To build it you need [Rust](https://rustup.rs), [Zig](https://ziglang.org/download/) 0.17
(`brew install zig`), [just](https://just.systems) (`brew install just`) and Xcode's command line tools
(`xcode-select --install`).

```sh
just setup    # once: the tools
just app      # target/Sofya.app
```

Move `target/Sofya.app` to Applications and open it. [Permissions](docs/permissions.md) says what a yes means when
macOS asks for something in the name of Sofya.

## First steps

Closing a tab or a window leaves its shell running, and opening Sofya brings it back. To end a shell, leave it as
always (`exit`), or press Shift Command W.

| | |
| --- | --- |
| Command T, Command N | a new shell in a tab, in a window |
| Command 1 to 9, Control Tab | go to another tab |
| Command W | close the tab; the shell goes on |
| Shift Command W | end the shell, and close its tab |
| Shift Command T | bring back the last tab or window that was closed |
| Command Q | end every shell, and quit; it asks first if something runs |
| Command F | search |
| Command click | open the link under the mouse |
| Shift Command D | show the title bar, or hide it again |
| Command +, Command - | larger letters, smaller |

From a shell in Sofya, `sofya -e ssh somewhere` opens a tab that runs a command, and `sofya --help` shows the
rest.

## More

- [Using Sofya](docs/using.md): sessions, all the keys, search, images, notifications, tmux
- [Settings](docs/settings.md): the font and the theme
- [Permissions, and what is open](docs/permissions.md)
- [How it works](docs/design.md): the server, the window and what they say to each other
- [Building, testing and measuring](docs/developing.md)

Sofya is written with Claude, Anthropic's AI, directed by its author. Every push passes the same checks: strict
lints, tests, licenses and secrets, with `just check`. To change something, start with [CLAUDE.md](CLAUDE.md): it's
for people as much as for agents.

## License

Copyright © 2026 Luiz Otávio Miranda

[GNU Affero General Public License](LICENSE), version 3 or any later one. Code that came
from another project says so where it is, and its notice is in `licenses`: Ghostty, and Nerd Fonts
for the table of icons. The other notices there are for code that the build puts in the programs: what
libghostty-vt brings along, and crates whose own notice is missing or hard to find. The app has them all
inside, with a list of every crate.
