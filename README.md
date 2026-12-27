# Sofya Term

A terminal that stays. Why another terminal? Uai.

It's two programs. A server keeps the shell and the screen; a window shows them. Close
the window, or let it crash, and what was running goes on: the next window finds it as it was.

It has colors, styles, wide characters, icons, emoji, scrollback (the wheel), resizing, dead
keys and input methods, and Option as Alt on the left. The mouse selects, or goes to the program
that asks for it. The font and the theme are all there is to choose.

Sofya is written with Claude, Anthropic's AI, directed by its author, who uses it every day. Every push
passes the same checks: strict lints, tests, licenses and secrets, with `just check`.

## Run

It takes a Mac: macOS 13 is the oldest that the app accepts, and nobody tried one that old yet. To
build it:

- Rust, by [rustup](https://rustup.rs), which gets the version in `rust-toolchain.toml` by itself.
- [Zig](https://ziglang.org/download/) 0.17, which `brew install zig` has today.
- Xcode's command line tools (`xcode-select --install`).

The first build downloads the source of libghostty-vt from ghostty.org, checks its hash and compiles it.

```sh
cargo build --release                              # both programs, which stay side by side
target/release/sofya                               # the shells you left, or a new one
target/release/sofya -e ssh somewhere              # something else than your shell
target/release/sofya --session notes -e vim        # in a session with a name
target/release/sofya --font-size 24
target/release/sofya --shot window.ppm             # no window: a picture of it after two seconds
target/release/sofya --help                        # the other options
```

`just app` makes `target/Sofya.app`, with both programs in it, to open from the Dock. It takes
`brew install just`, and `just setup` once.

A session ends when its shell does, and goes on when its window is closed or crashes.
Opening Sofya brings back every session that has no window, in the tabs and windows they were in.
With its last window closed the app stays in the Dock, as others do on a Mac, and a click there is the
same as opening it, or the new build if the app was replaced meanwhile. Command T, Command N and Shift
Command T work there too. Started by hand from a terminal, it leaves with its last window.
Shift Command W ends one, and Command Q ends them all. Both ask first when something is running, and Command
Q also when some shell has no window. It can leave them all running too, and that's what Enter does then.
The Quit of the Dock's menu is the same. Logging out or turning the Mac off asks nothing.
What runs inside tmux goes on even then, since tmux keeps it.

When the Mac is turned off the shells end too. The next time that you open Sofya the tabs are there,
each with a new shell in the folder where the old one was. What ran in it is gone, unless the tab was
opened with a command (`-e`): that one runs again.

`sofya -e` typed while the app runs opens a tab in the window that you used last: the one where you
typed it, if it was in Sofya, tmux included. The tab starts in the same folder and with the same
variables, and the terminal doesn't wait for it. An app that's busy, with a question for you perhaps, has
half a minute to take the command. With another option before `-e` it's a window of its
own, as when no app runs. Shells in Sofya find `sofya` by themselves, at the end of the `PATH`. Those of a
tmux that was already running don't.

A command that fails keeps its tab open, with what it said: Enter runs it again, and Control D closes
the tab. An ssh from before the network was up is one Enter away.

The window needs a Mac, because Core Text draws its letters. The server is meant to run on
Linux too, and nobody tried yet.

## Settings

There are two, the theme and the font, in `~/.config/sofya/settings.json` (or in `$XDG_CONFIG_HOME`). With
no file, or without one of them, Sofya has its own.

```json
{
  "theme": "~/themes/nord.json",
  "font": { "family": "FiraCode Nerd Font", "size": 13 }
}
```

A theme is a file with 21 colors, and its path starts at home, or in the folder of the settings:

```json
{
  "colors": {
    "background": "#000000", "foreground": "#f0f0ff", "cursor": "#f0f0ff",
    "selectionBackground": "#505064", "selectionForeground": "#f0f0ff",
    "black": "#000000", "red": "#ff80aa", "green": "#00ffbf", "yellow": "#ffd480",
    "blue": "#80aaff", "magenta": "#e2a1f7", "cyan": "#80d4ff", "white": "#f0f0ff",
    "brightBlack": "#505068", "brightRed": "#ff99bb", "brightGreen": "#66ffd9", "brightYellow": "#fee59a",
    "brightBlue": "#99bbff", "brightMagenta": "#ebb4fd", "brightCyan": "#99ddff", "brightWhite": "#ffffff"
  }
}
```

Shift Command , reads them again, for the shells that are open too. Sofya never writes in these files. It
says which field is wrong, and goes on without that one.

## Keys and mouse

| | |
| --- | --- |
| Command C, Command V | copy, paste |
| Command A | select everything, with what scrolled away |
| Command K | empty the screen, and forget what scrolled away |
| Command F | look for something, on the screen and in what scrolled away |
| Enter or Command G, Shift Enter or Shift Command G | to the match above, to the one below |
| Command E | look for what's selected |
| Escape | close the search; a click on the terminal leaves it open and types there again |
| Command Home, Command End | to the beginning of what scrolled away, back to the end |
| Command Page Up, Command Page Down | a page at a time |
| Command ↑ ↓ | to where a command began, if the shell marks it (OSC 133) |
| Control Command Space, or the Globe key | pick an emoji |
| Command +, Command -, Command 0 | larger letters, smaller, and back to the size in the settings; remembered |
| Shift Command , | read the settings again |
| Command Enter, Control Command F | full screen, and back |
| Shift Command D | show the title bar, or hide it again |
| Shift Command B | hide the row of tabs, or show it again |
| Command T | a new shell in the same folder, in a tab, or in a window if there's none |
| Command N | a new shell in the same folder, in a window |
| Command 1 to 8, Command 9 | to that tab, to the last one |
| Control Tab, Shift Command ], Shift Command L | to the next tab |
| Shift Control Tab, Shift Command [, Shift Command H | to the one before |
| Command M | minimize the window |
| Command W | close the tab, and the window with its last one; the shell goes on |
| Option Command W | close the window with all its tabs, as its red button does; the shells go on |
| Shift Command W | end the shell of the tab, and close it |
| Shift Command T | bring back the last tab or window that was closed |
| Command Q | end every shell, and quit; it asks if something runs or has no window |
| Command ← →, Option ← → | to the ends of the line, a word at a time |
| Command Backspace | delete to the start of the line |
| Command | on a link, show where it goes, at the bottom |
| Command click | open the address under the mouse; a file is only shown in its folder |
| Shift | select in a program that has the mouse |
| click on a tab, or drag it | show it, move it along the row |
| Shift click | bring the nearer end of what is selected here; the other stays |
| Option, dragging | select a block |
| Shift ← → ↑ ↓, Page Up, Page Down, Home, End | move the end of what is selected |

A file dragged into the window, or copied in the Finder, is pasted as its path, the way a shell wants
it written. Text and addresses are pasted as they are.

The search takes capitals for small letters, and an É only for an É. A program that has the whole screen
keeps what scrolled away for itself, so in tmux it finds what's on the screen, and the rest is for tmux's
own search. Shells older than the search don't have it.

With two tabs or more there's a row of them above the terminal, each with the title that its program
gives. The window opens without a title bar. To move it, take the mouse to the top and drag the three
dots that show up in the middle; a click there is still for the tab below them. Shift
Command D shows the title bar, with its buttons.

Shift Command B hides the row and gives its room to the terminal, until you press it again. The window
keeps its size, the tabs stay, and the keys that change tabs work as before. When a tab rings meanwhile,
the three dots stay there in yellow until you've been to it. Each new window opens with the row.

A program can call you while you look elsewhere. When one rings, its tab gets a 🔔 until you're back,
and the icon in the Dock jumps once. When one has something to say (OSC 9 and 777), macOS shows it as
a notification, and a click goes to its tab. The first time macOS asks whether Sofya may, and it
needs the app: `target/release/sofya` alone can't. However loud a program is, it's heard once a
second, and every five seconds if it only repeats itself. Nothing calls you from the tab that you're
looking at, nor while no window shows it.

One that says how far it is (OSC 9;4) gets a line along the top: blue, red when it failed, yellow
when it waits, and darker when it doesn't know how long it will take.

A tab opened from tmux starts in the folder of the pane that shows, if tmux is on this Mac and at its
usual socket.

In tmux, a program has to send notifications past it (`allow-passthrough on`), and tmux tells of the
progress of the pane in front.

Programs can show images (the Kitty protocol, as in Ghostty: no sixel), still or moving, and keep 128
MB of them in each of the terminal's two screens; the oldest go first. The window has its own copies of
those in view. One that would take more than that by itself doesn't show. `kitten icat`, `timg`, yazi and
snacks.nvim do. In tmux they need `allow-passthrough on`, `timg` needs `-pk`, and snacks.nvim, when
tmux has `extended-keys on`, needs `SNACKS_GHOSTTY=1` in its variables.

A key with Command that does nothing here goes to the program, if it speaks the Kitty keyboard protocol
as Neovim does. Not through tmux, which would make an Alt of it, and spoil the line at a prompt.

Asked for its name (XTVERSION), Sofya says `ghostty 1.4.0 (sofya …)`: programs that know what a
terminal can do by its name know that one, and what answers inside is Ghostty's. tmux is one of them,
and lets links, progress and whole frames through. `TERM_PROGRAM` is `sofya`.

A program can write to the clipboard (OSC 52), as tmux does, and never read it.

Links whose text isn't their address (OSC 8) open too. So do sites written without `https://`, when
they start with `www.` or have a path (`example.com/page`) and end as few files do: `docs.rs/x` doesn't.

## Permissions

A program in Sofya that wants the microphone, the camera, your calendar, contacts, photos or a
folder such as the Desktop makes macOS ask you, in the name of Sofya, as in other terminals. It
helps to know what a yes means:

- It's for Sofya, so **every program you run in it has it from then on**, whichever one asked. Take
  it back in System Settings, Privacy & Security.
- **Any other program that runs as you can use it too**, by starting `sofya-server` with a command
  or by typing into a session. No terminal can fully prevent this, but here it takes no window, so
  nothing would show. Before you give Sofya a lot, such as Full Disk Access, consider that.
- `sofya-server` is the one macOS holds responsible, or a shell would lose its permissions when its
  window closed. macOS has no public way to arrange that: Sofya uses the private one that iTerm2,
  Chromium and LLDB use, and goes on without it if it's ever gone.
- In tmux, the one that answers is whoever started its server. From a shell in Sofya that's Sofya,
  until that shell ends; from login, tmux itself.
- Keep the app in Applications. In the Desktop, Documents or Downloads, macOS asks whether Sofya may
  read its own folder, and no shell starts until you answer.
- `just app` signs without a certificate, and macOS takes each new build for another app: it asks
  again.

Text with a line break, pasted or dropped into a program that can't tell a paste from typing, would
run at once: Sofya shows it and asks first. Most shells and editors do tell (bracketed paste), and
there it waits for you. **Inside tmux the question never comes**, in Sofya or any other terminal:
tmux says that it tells pastes apart, and then types them into whatever is in the pane. Read what
you paste into `sh` or an old ssh there.

A program may ask for an image by the name of its file, or of a piece of shared memory, as in Ghostty,
and one far away, over ssh, may too. It hears whether that worked, which tells it that the file is
there and how large it is, never what's in there. And it can have two things deleted, whether or not
they turn out to be images:

- a piece of shared memory that you can read, whatever it's called;
- a regular file in a temporary folder (`/tmp` or your own), if it says that the file is temporary and
  its path has `tty-graphics-protocol` anywhere, the names of its folders included.

## Less safe than in Ghostty

- **There is no secure keyboard entry.** Ghostty turns it on at a password prompt, so that no other
  app can read the keys. Here, an app that you allowed to monitor the keyboard (System Settings,
  Privacy & Security, Input Monitoring or Accessibility) reads what you type, passwords included.

## How it works

| Crate | What it does |
| --- | --- |
| `wire` | What the two say to each other: requests in, frames out, and where the socket is |
| `server` | `sofya-server`: the PTY, the emulator, and the way keys are written for the program |
| `window` | `sofya`: fonts, theme, keyboard and GPU |
| `responsible` | makes the server the one that macOS asks about |
| `notify` | shows notifications |
| `kernel` | knows in which folder a shell is, and one start of the Mac from another; hears signals again |
| `app` | what macOS asks and tells an app: whether it may quit, that it was opened again |
| `canvas` | shows in the window what the GPU painted |
| `insert` | lets in text that no key typed: an emoji picked from a list, a file dragged into the window |

The compiler keeps them apart: the server can't draw and the window can't parse. The socket is
in a directory that only its user can enter (`$XDG_RUNTIME_DIR/sofya`, or
`~/.local/state/sofya`), with the log of the server and a note of its tab beside it: which window
and folder it was in, and the command it was opened with, arguments included. A copy of the app
outside an Applications folder uses `sofya-dev` instead, and leaves your sessions alone. A frame
carries only the rows that changed, and one is made only when the window took the last: a slow
window skips frames, and never holds the shell. An image is sent once, before the first frame that
shows it, and forgotten by the window with the first that doesn't. The window sends its colors when it attaches, since
programs ask for them.

A shell keeps the server it was born with, so a new build has to go on with the servers of older
ones, and the other way around. Each writes down which versions of the messages it speaks, and the
window takes the newest that both know. A message never changes: what's new goes after the others,
and a shell from before does without it until it ends.

[libghostty-vt](https://lib.ghostty.org/vt/) is the emulator, through
[libghostty-rs](https://github.com/Uzaaft/libghostty-rs). The way letters are measured, fitted
and drawn follows Ghostty step by step, with two exceptions. A sign that comes from another font,
such as ⏺, never leaves its cell. And when none of the first fonts has a character, macOS picks
one, where Ghostty takes the font with the most glyphs: they differ in Japanese kana, Korean, and
signs such as ① and ℃.

Memory on a Mac depends mostly on *when* it draws. Metal's driver keeps over 200 MB ready for
an app that keeps drawing, and lets go about a second after it stops. Hence a cursor that
stops blinking 10 seconds after the last key, and no GPU copies in an ordinary frame.

## Test

To change something, start with [CLAUDE.md](CLAUDE.md): it's for people as much as for agents.

```sh
just setup                      # once: the tools, and the hook that checks before each push
just check                      # format, lints, tests, licenses, spelling and secrets
just test-slow                  # with the tmux and vim that are installed, and 300 MB of output
bench/letters.zsh               # in this terminal and in another, side by side
python3 bench/widths.py FILE    # where the cursor ends after each character: diff two terminals
```

## Measure

```sh
FILM="film --loop" TERMBENCH=path/to/termbench just bench sofya sofya-tabs ghostty
```

It opens each terminal with a window of the same size, runs the same things in it, and reads the
memory and the CPU time of its processes from outside: still, with a blinking cursor, printing
1 GB, with a full scrollback, with a program that draws 30 times a second, with the scenes of
a benchmark, and one minute later. Those two programs are yours, and optional. The numbers go to
`bench/results.jsonl`, and what got worse since the last run is marked. The window must stay
visible, and the machine quiet. `sofya-tabs` does it in one of ten tabs, with a shell in each of
the others.

`bench/replay.py` replays recorded output frame by frame and times how the terminal keeps
up. `--pace FILE` logs when sofya drew each frame, and what parsing and painting took.

## License

Copyright © 2026 Luiz Otávio Miranda

[GNU Affero General Public License](LICENSE), version 3 or any later one. Code that came
from another project says so where it is, and its notice is in `licenses`: Ghostty, and Nerd Fonts
for the table of icons. The other notices there are for code that the build puts in the programs: what
libghostty-vt brings along, and crates whose own notice is missing or hard to find. The app has them all
inside, with a list of every crate.
