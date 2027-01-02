# How it works

Sofya is two programs. `sofya-server` keeps a shell, its terminal and its screen. `sofya` is the window, which shows them and
sends keys. There is one server for each shell, it outlives its window, and no program is in charge of the others.

- [Why it's made this way](#why-its-made-this-way), and what each choice costs
- [The crates](#the-crates)
- [The list of windows](#the-list-of-windows)
- [From the shell to the screen](#from-the-shell-to-the-screen)
- [When a window is done](#when-a-window-is-done), and whom to call
- [Another machine](#another-machine)
- [In any other terminal](#in-any-other-terminal)
- [Each system](#each-system)

## Why it's made this way

**One emulator, in the server, and a window that only paints.** There's no terminal inside a terminal. A program that floods the
screen makes the window skip frames, and the flood never crosses the network. What a hostile machine prints is never parsed here. The
price: scrolling up asks the server, so a tab of another machine gets some rows [before you go there](#another-machine). The other way would
be to send the raw output to every client, with an emulator in each: that scrolls at once, and takes the whole flood.

**A server for each shell.** One that crashes takes one shell with it, and an update ends none: each shell keeps the server it was
born with. The price is a process for each window, and a list on disk that all of them have to agree on.

**What was printed is never written to disk.** It has passwords in it. The price: a restart of the computer loses it.

**Agents say how they're doing, and nobody reads their screen.** A program reports by OSC 7501 that it works, asks or is done, so a new
version of its interface breaks nothing. The price: a program that says nothing is unknown to Sofya. The one exception is the input box of
Claude Code, which Sofya does look at, so that a command never types over your draft.

**Messages between the two programs are added, and the old ones stay as they are.** Both sides take the newest version that both know, so a
new app shows the shells of an older one. The price is code that stays for old servers. That's how we work and no promise: an alpha may drop
the oldest versions, and its notes then say to end your open shells first.

**Splits are only a shape.** Each shell has a server of its own, and none knows that it shows beside another. One file says which ones show
together and how they share the room. So a build that doesn't know it still shows each shell, as a window. The price: what is done to a window, such as
to end it, is done to each of its shells, and can stop halfway.

## The crates

| Crate | What it does |
| --- | --- |
| `wire` | what the two programs say to each other: requests in, frames out |
| `panes` | the list of windows, awake or asleep, and how one starts and ends |
| `cli` | the commands, such as `sofya ls`, and the window that `sofya attach` draws in any terminal |
| `server` | `sofya-server`: the PTY, the emulator, and how keys are written for the program |
| `window` | `sofya`: fonts, theme, keyboard and GPU |
| `responsible` | makes the server the one that macOS asks about |
| `notify` | shows notifications |
| `kernel` | which folder a shell is in and what runs in it, changes in a folder, and signals |
| `app` | what macOS asks and tells an app, such as whether it may quit |
| `canvas` | shows in the window what the GPU painted |
| `insert` | text that no key typed: an emoji from a list, a dropped file |
| `wayland` | the clipboard, the selection, dragging, and which window is in front, on Linux |

The compiler keeps them apart: the server can't draw and the window can't parse.

## The list of windows

In the code a **pane** is a shell with its server: `%17`, a number that is never used again. A **window** is one pane, or several that show
together, and a **session** is only a name that panes share. Whoever uses it reads three other words. A **split** is each part of a window
that shows several panes: tmux's pane and Ghostty's split. Only the commands with tmux's names, such as `list-panes`, say pane to them, which is too
near to the **panel**, the list of every session at the side. A **shell** is the bash or the zsh itself, which ends and sleeps. Everything is in `~/.local/state/sofya`, which only its user can enter:

| | |
| --- | --- |
| `panes/17.json` | what's known of a pane: session, name, order, folder, command. It's in the list while this file exists |
| `panes/17.sock`, `.lock`, `.log` | its server's: the socket, a lock that keeps a second one from starting, and what went wrong |
| `panes/splits` | which panes show together, and how they share the room. It isn't there when each one is alone |
| `panes/renaming` | a session that is getting another name, until all its panes have it |
| `list.lock` | held by the program that changes the list, one at a time |
| `next` | the number for the next pane |
| `ended/17` | the exit code of a pane that is gone, for a day |
| `between/` | what a window knows of another that it works with: `agent-18-20` names the agent of `%20` that `%18` wrote to, `owed-18-20` says that `%18` has to hear how that one stopped, `told-18-20` how often one of them did, and `begun-18-20` that `%18` typed a message there with no Enter yet. `waits-18-20-4711` and `watch-18-20` are locks of a process that waits and of one that watches, and `lock` is for who changes these files |
| `panes/splits.unread` | the last `panes/splits` that made no sense, once a person split a window again |
| `windows.json` | the app's windows, their tabs, and those that were closed |
| `windows.unread` | the last `windows.json` that made no sense |
| `tabs/` | which panes have a tab, a file for each app |
| `machines.json`, `machine` | the other machines, and a random number that says which one this is |
| `ssh/`, `keys/` | the connections to other machines, and the key that `ssh` took from each |
| `zsh/.zshenv`, `bash/env` | the files that have zsh and bash mark their commands |
| `door` | the app's socket, where `sofya -e` and `sofya attach` ask it to show something |

A copy outside an Applications folder uses `sofya-dev` instead, and `SOFYA_STATE_DIR` says another place, for tests.

**Asleep** is a pane whose server isn't there. Nothing has to write that down, so a crash, a restart and `Ctrl+B` `x` all end in the
same place. Each change is a whole new file in the place of the old one, and a power cut leaves one of the two.

**Whoever gave an agent work hears how it stopped, and no agent has to remember that.** The message itself starts a small process, which watches the
other window and types one line where the message came from (`cli/src/owed.rs`). It's no part of a server, so it works with the servers of
older windows. The price: it's gone after a restart of the computer, and so are the agents. What it types means nothing to a shell, since a server from
before this may still take one for the agent that was there.

**Not being able to look is no answer.** A pane is gone when its file is gone, and asleep when nobody holds its lock. Any other failure,
such as no files left to open, leaves it as it was, and Sofya tries again. A file that makes no sense is *damaged*, and stays until
somebody ends it.

**Three things take a pane off the list:** its shell ended by itself, somebody asked, or the app closed the last tab of a *plain* one.
Plain means that nobody would miss it: Sofya chose its name, it's alone in its session, no command used it, and its shell waits at the
prompt with nothing in the background. Whatever can't be found out keeps it.

A shell waits when it's alone on its terminal and reads each key as it comes, as zsh, bash and fish do at a prompt. The marks of the
shell can only keep a pane, and never end it.

**A window where an `ssh` went on to another machine is covered:** its tab is of that machine now, so no list has it. Its file says who
covered it, by the number of a process: the app, or the `sofya relay` that listens to an app elsewhere. Whoever reads the list looks if
that process still runs, and shows the window if it doesn't, so one that crashed hides nothing (`panes/src/covered.rs`). While nobody was
in the window since, it ends with the tab even though its `ssh` runs, and by itself once that `ssh` is over. Anything else that runs there,
as a job in the background or the `make` of `ssh box; make`, keeps it. Once somebody was in it, or gave it a name or another window, it's like
any other, also for the app that comes back: that one only covers again what nobody used. Nor does a tab whose shell ended go by itself to
one that nobody used.

**A shell may end because its machine goes down,** and zsh, for one, then says that it ended well. So its server waits 3 seconds before it
deletes the file. If the machine goes down it's ended meanwhile, and the pane is there after the restart, asleep. After an `exit` or a `Ctrl+D`
the tab closes at once, and after something like `make; exit` it closes when the 3 seconds are over.

## From the shell to the screen

All that goes to a program leaves by one queue, `outgoing.rs`, each text whole. That's why two that type at once never mix, and why
the server knows whose Enter it was.

A frame carries only the rows that changed, and one is made only after the window took the last. A slow window skips frames, and
never holds the shell. An image goes once, before the first frame that shows it.

A server starts its shell when the window says its size, and leaves if none does in 5 seconds.

[libghostty-vt](https://lib.ghostty.org/vt/) is the emulator, through [libghostty-rs](https://github.com/Uzaaft/libghostty-rs). Letters
are measured, fitted and drawn as in Ghostty, with three exceptions. A sign from another font, such as ⏺, never leaves its cell. An
emoji comes from the font for emoji even when the text font has it. And when no known font has a character, macOS picks one, where Ghostty
takes the font with the most glyphs.

Memory on a Mac depends mostly on *when* it draws: Metal's driver keeps over 200 MB ready for an app that keeps drawing, and lets go
about a second after it stops. Hence a cursor that stops blinking 10 seconds after the last key, and no GPU copies in an ordinary
frame.

## When a window is done

Only its server decides, in `turn.rs`, which knows no clock and no terminal. It's told of each Enter, each mark of the shell and each
report of a program, and says whether that Enter was answered.

The hard case is an Enter that comes while something else still runs: the first end isn't its own. So only an end that comes after
the Enter counts, never a prompt by itself. If something ran when it was typed, the stop has to last a second. A program that says it's done
before it paints its last answer is waited for until it stops painting. Being late by that much is the price of never being early.

If somebody else pressed Enter there meanwhile, the answer says that it may not be theirs.

**Whom to call** is for the app to decide, in `window/src/calls.rs`. A server says what its program does, and the app follows every window
that is awake. Whether the work was for the user of this app is something that only the app knows, since the Enter was pressed in it. So the
servers have nothing to agree on, and no two apps call for the same thing.

**How a program is comes with since when,** by the clock of its server. A turn may begin and end between two tellings, or while a link is
cut, and then the same end is told twice: only its time says that it's another. By that time an app also knows that an answer is older than
the Enter it has just taken, as in a tab that has just gone to another machine, where the first news is of how things were. The clocks of
two machines are never compared: the other one says what its own clock shows as it writes, and the app keeps the difference. Another
machine goes on while this one sleeps, so how long ago an Enter was is told here by two clocks, the one that stands still in a sleep and
the one on the wall, whichever says more: an answer that began there meanwhile is the answer. A server that already said since when a
program does something says this too, less the same end told again for its time alone; with a relay that says no time all is as before.

## Another machine

It's an `ssh` away, and nothing else: no port, and no program that waits there. `sofya --host` becomes the system's `ssh`, with one line
for the shell there. The app uses the same with one more command, which only programs call:

| | |
| --- | --- |
| `sofya relay %17` | carries bytes to and from the server of a pane, so the window talks to it as to one here |
| `sofya relay` | prints the list as JSON, and each change as it happens |
| `sofya relay --orders` | does what comes in: begin a window, name one, close it |
| `sofya relay --files` | takes files, and says where each one is |

One connection serves all the tabs of a machine (`window/src/far.rs`), with an `ssh` over it for each shell (`far/pipe.rs`). Its windows go into the same
list as those of here, so the rest of the app has no other case for them. Every `ssh` has `BatchMode`, or a question that nobody sees would hold
a tab forever.

**A cut link says nothing,** and the `sshd` there goes on for a long time. So a window says something every ten seconds, and a relay that
hears nothing for thirty leaves.

**What another machine says is limited.** It's taken at a pace and within a size, and passes by a guard: it gets no more here than a
program that prints in a plain `ssh`. Text for the clipboard, for instance, is taken only from a shell that shows.

**`sofya` at the end of an `ssh`** asks the app to come, by a word in an escape sequence, which any file may have in it too. So the app goes
only when the keys pressed in that window typed the command (`typed.rs`), or when a tab went that way before. Then it asks the machine at
the other end of that `ssh` for whom the word is.

**A machine is the one that has its number,** so that all its names are one machine. But any other may say that number. So a machine
that Sofya knows is reached by its own way, and a new name is believed only with the key that `ssh` took from it (`far/key.rs`).
[What that means for you](permissions.md#a-tab-of-another-machine).

**It scrolls before the other machine has heard of it.** While nothing else goes on, the server sends the rows around the screen, six
screens up and two down, one at a time (`server/src/ahead.rs`). The window shows them as soon as the wheel turns, and the server still
decides where the screen is: each one that comes says how many of the window's moves it has behind it (`window/src/ahead.rs`). Beyond those
rows, with a picture on the screen and with a search, it waits for the answer as before. Only rows that have scrolled away go ahead, since
nothing changes them any more. What does, such as another size, makes all of them useless, and they come again.

Its `ssh` compresses, which makes some four kilobytes of a screen's hundred. A network takes only a little at once after each pause, so a
whole screen would need several round trips.

**A page of its `localhost`** comes by `ssh -W`, one for each connection of the browser, with the port held by Sofya (`far/page.rs`). `ssh -O
forward` would do it with one command, but that port outlives the tab, and Sofya if it crashes.

On a Mac, what an `ssh` starts belongs to that login, where the keychain is closed. So a command that came by one has `launchd` start the server in
the login on the screen. If macOS holds it for 2 seconds with a question, the command starts another by itself.

## In any other terminal

For the server `sofya attach` is one more window, by the same messages (`cli/src/attach.rs`). It gets frames, so no byte that a program wrote
reaches that terminal: `draw.rs` keeps what the terminal shows, cell by cell, and writes only what changes. Terminals don't agree on how wide
some characters are. After one of those it says where it is again and writes the rest of the row, so that a mistake stays in its cell.

- One thread sleeps in `poll`, and never waits for the terminal. After every 2 kB it asks the terminal to say when it got there, and the third
  frame waits for that. So a flood leaves little on its way, and `Ctrl+C` is seen soon on a slow link.
- It asks what the terminal is and can do, and believes that before `TERM`.
- However it ends, the terminal gets back what it had (`terminal.rs`). For `kill -9` a small shell script waits at the other end of a pipe.
  zsh still needs a `stty sane` then, as after any program killed so: it takes the settings that it finds for its own.
- Its tests put a terminal made of the same emulator at the other end of a PTY, and compare each cell with what the server sends to a
  window. One does the same steps with `tmux attach`.

## Each system

What the window asks of macOS is in `system.rs` and `typeface.rs`, and `linux/` has the same names for a desktop on Wayland. The rest
doesn't know which one it's on, but for the keys. On Linux:

- Pango finds the fonts and Cairo draws them, by the same rules. Only one thread draws: Cairo hands the outlines of one thread to another when both
  read the same font, and some letters came out as others.
- A frame goes to the compositor without waiting for the one before (`Mailbox`), or one minimized window would hold them all.
- A question is a program of the desktop's, and its answer comes as an event. An app that stops for a question looks hung there.
- systemd ends what a service started when the service ends. So a server that starts under the user's systemd gets a scope of its own
  (`panes/src/scope.rs`).

The app and the servers ask for more files than a program usually has, and the shell gets as many as there were before.
