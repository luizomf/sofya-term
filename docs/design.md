# How it works

Sofya is two programs. `sofya-server` keeps a shell, its terminal and its screen; `sofya` is the window, which
shows them and sends keys. There is one server for each shell, and it outlives its window.

| Crate | What it does |
| --- | --- |
| `wire` | What the two say to each other: requests in, frames out |
| `panes` | The list of panes, awake or asleep: who's there, and how one is started and ended |
| `cli` | The commands, as `sofya ls` |
| `server` | `sofya-server`: the PTY, the emulator, and the way keys are written for the program |
| `window` | `sofya`: fonts, theme, keyboard and GPU |
| `responsible` | makes the server the one that macOS asks about |
| `notify` | shows notifications |
| `kernel` | knows in which folder a shell is and what runs in it; tells when a folder changes; hears signals again |
| `app` | what macOS asks and tells an app: whether it may quit, that it was opened again |
| `canvas` | shows in the window what the GPU painted |
| `insert` | lets in text that no key typed: an emoji picked from a list, a file dragged into the window |

The compiler keeps them apart: the server can't draw and the window can't parse.

In the code a **pane** is a shell with its server, and what people call a window: `%17`, a number that is never
used again. A **session** is only a name that panes share, and a tab shows one of them. There's no program in charge. Everything is in
`~/.local/state/sofya`, a directory that only its user can enter:

| | |
| --- | --- |
| `panes/17.json` | what's known of a pane: session, name, order, folder, command. It's in the list for as long as this is there |
| `panes/17.sock`, `.lock`, `.log` | its server's: the socket, a lock that keeps a second one from starting, and what went wrong |
| `list.lock` | held by whoever changes the list, one at a time |
| `next` | the number for the next pane |
| `windows.json` | the app's: its windows, their tabs, and those that were closed |
| `door` | the app's socket, where `sofya -e` and `sofya attach` ask it to show something |

A pane whose server isn't there is **asleep**, and nothing has to say so: a crash, a restart of the Mac and
Control B `x` all end in the same place. Only two things delete a file from the list: a shell that ended by itself, and someone who
asked for it. One that can't be read stays, and is reported. Each change is a whole new file in the place of the
old one, written in an order that a power cut can't undo by half.

A copy of the app outside an Applications folder uses `sofya-dev` instead, and leaves your sessions alone; `SOFYA_STATE_DIR`
says another place, for tests.

A frame carries only the rows that changed, and one is made only when the window took the last: a slow
window skips frames, and never holds the shell. An image is sent once, before the first frame that
shows it, and forgotten by the window with the first that doesn't. The window sends its colors when it attaches, since
programs ask for them.

A shell keeps the server it was born with, so a new build has to go on with the servers of older
ones, and the other way around. Each writes down which versions of the messages it speaks, and the
window takes the newest that both know. A message never changes: what's new goes after the others,
and a shell from before does without it until it ends.

[libghostty-vt](https://lib.ghostty.org/vt/) is the emulator, through
[libghostty-rs](https://github.com/Uzaaft/libghostty-rs). The way letters are measured, fitted
and drawn follows Ghostty step by step, with three exceptions. A sign that comes from another font,
such as ⏺, never leaves its cell. An emoji comes from the font for emoji even when one for text has
it too, as Fira Code has 🌐 and ⚡, where Ghostty takes the one for text. And when none of the first
fonts has a character, macOS picks one, where Ghostty takes the font with the most glyphs: they differ
in Japanese kana, Korean, and signs such as ① and ℃.

Memory on a Mac depends mostly on *when* it draws. Metal's driver keeps over 200 MB ready for
an app that keeps drawing, and lets go about a second after it stops. Hence a cursor that
stops blinking 10 seconds after the last key, and no GPU copies in an ordinary frame.
