# How it works

Sofya is two programs. `sofya-server` keeps a shell, its terminal and its screen; `sofya` is the window, which
shows them and sends keys. There is one server for each shell, and it outlives its window.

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
`~/.local/state/sofya`), and each session has five files there with its name: the socket (`.sock`), the log of
the server (`.log`), a lock that keeps a second one from starting (`.lock`), a note of its tab (`.tab`), with the
window and folder it was in and the command it was opened with, arguments included, and where its window was
(`.window`). Beside them, `door` is the socket of the app, where `sofya -e` asks it for a tab. A copy of the app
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
and drawn follows Ghostty step by step, with three exceptions. A sign that comes from another font,
such as ⏺, never leaves its cell. An emoji comes from the font for emoji even when one for text has
it too, as Fira Code has 🌐 and ⚡, where Ghostty takes the one for text. And when none of the first
fonts has a character, macOS picks one, where Ghostty takes the font with the most glyphs: they differ
in Japanese kana, Korean, and signs such as ① and ℃.

Memory on a Mac depends mostly on *when* it draws. Metal's driver keeps over 200 MB ready for
an app that keeps drawing, and lets go about a second after it stops. Hence a cursor that
stops blinking 10 seconds after the last key, and no GPU copies in an ordinary frame.
