# Using Sofya

- [Starting it](#starting-it) from a terminal, with a command or a session of its own
- [Sessions](#sessions): what closing, quitting and restarting do to your shells
- [Keys and mouse](#keys-and-mouse)
- [Tabs and the title bar](#tabs-and-the-title-bar)
- [Search](#search)
- [Paste and drop](#paste-and-drop)
- [Links](#links)
- [Notifications and progress](#notifications-and-progress)
- [Images](#images)
- [tmux](#tmux)
- [What programs see](#what-programs-see)

## Starting it

The app opens from Applications or the Dock. From a shell in Sofya, or with the path of the program:

```sh
sofya                                  # the shells you left, or a new one
sofya -e ssh somewhere                 # something else than your shell
sofya --session notes -e vim           # in a session with a name
sofya --font-size 24
sofya --shot window.ppm                # no window: a picture of it after two seconds
sofya --help                           # the other options
```

`sofya -e` typed while the app runs opens a tab in the window that you used last: the one where you
typed it, if it was in Sofya, tmux included. The tab starts in the same folder and with the same
variables, and the terminal doesn't wait for it. An app that's busy, with a question for you perhaps, has
half a minute to take the command. With another option before `-e` it's a window of its own, as when no app
runs. Shells in Sofya find `sofya` by themselves, at the end of the `PATH`. Those of a tmux that was already
running don't.

## Sessions

A session is a shell, its screen and the server that keeps them. It ends when its shell does, and goes on
when its window is closed or crashes.

| You | Your shells |
| --- | --- |
| close a tab or a window (Command W) | go on, with no window |
| open Sofya again | come back, in the tabs and windows they were in |
| end one (Shift Command W) | that one ends; Sofya asks first if something runs in it |
| quit (Command Q, or Quit in the Dock) | all end; Sofya asks first if something runs, or if some have no window |
| quit, and answer with Enter | go on, and are there when you open Sofya again |
| turn the Mac off | all end; nothing asks, and nothing does when you log out either |

After the Mac was turned off, the tabs are there the next time that you open Sofya, each with a new shell in
the folder where the old one was. What ran in it is gone, unless the tab was opened with a command (`-e`): that
one runs again. What runs inside tmux goes on when you quit Sofya, since tmux keeps it.

With its last window closed the app stays in the Dock. A click there is the same as opening it, or the new build
if the app was replaced meanwhile. Command T, Command N and Shift Command T work there too. Started by hand from a
terminal, it leaves with its last window.

A command that fails keeps its tab open, with what it said: Enter runs it again, and Control D closes
the tab. An ssh from before the network was up is one Enter away.

## Keys and mouse

| | |
| --- | --- |
| Command C, Command V | copy, paste |
| Command A | select everything, with what scrolled away |
| Command K | empty the screen, and forget what scrolled away |
| Command F | look for something, on the screen and in what scrolled away |
| Enter or Command G, Shift Enter or Shift Command G | to the match above, to the one below |
| Command E | look for what's selected |
| Escape, Shift Command F | close the search; a click on the terminal leaves it open and types there again, and then only the second closes it |
| Command Home, Command End | to the beginning of what scrolled away, back to the end |
| Command Page Up, Command Page Down | a page at a time |
| Command ↑ ↓ | to where a command began, if the shell marks it (OSC 133) |
| Control Command Space, or the Globe key | pick an emoji |
| Command +, Command -, Command 0 | larger letters, smaller (from 4 to 100), and back to the size in the settings; remembered |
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

The mouse selects, or goes to the program that asks for it, and the wheel goes through what scrolled away.
The Option key on the left is Alt for programs.

A key with Command that does nothing here goes to the program, if it speaks the Kitty keyboard protocol
as Neovim does. Not through tmux, which would make an Alt of it, and spoil the line at a prompt.

## Tabs and the title bar

With two tabs or more there's a row of them above the terminal, each with the title that its program
gives. The window opens without a title bar. To move it, take the mouse to the top and drag the three
dots that show up in the middle; a click there is still for the tab below them. Shift
Command D shows the title bar, with its buttons.

Shift Command B hides the row and gives its room to the terminal, until you press it again. The window
keeps its size, the tabs stay, and the keys that change tabs work as before. When a tab rings meanwhile,
the three dots stay there in yellow until you've been to it. Each new window opens with the row.

## Search

The search takes capitals for small letters, and an É only for an É. A program that has the whole screen
keeps what scrolled away for itself, so in tmux it finds what's on the screen, and the rest is for tmux's
own search. Shells older than the search don't have it.

## Paste and drop

A file dragged into the window, or copied in the Finder, is pasted as its path, the way a shell wants
it written. Text and addresses are pasted as they are.

Text with a line break, pasted or dropped into a program that can't tell a paste from typing, would
run at once: Sofya shows it and asks first. Most shells and editors do tell (bracketed paste), and
there it waits for you. **Inside tmux the question never comes**, in Sofya or any other terminal:
tmux says that it tells pastes apart, and then types them into whatever is in the pane. Read what
you paste into `sh` or an old ssh there.

A program can write to the clipboard (OSC 52), as tmux does, and never read it.

## Links

With Command down, a link shows where it goes, and a click opens it. Links whose text isn't their address
(OSC 8) open too, and so do sites written without `https://`, when they start with `www.` or have a path
(`example.com/page`) and end as few files do: `docs.rs/x` doesn't. Only sites (`http`, `https`), email
addresses (`mailto`) and files open, and a file is only shown in its folder. A link of any other kind does
nothing.

## Notifications and progress

A program can call you while you look elsewhere. When one rings, its tab gets a 🔔 until you're back,
and the icon in the Dock jumps once. When one has something to say (OSC 9 and 777), macOS shows it as
a notification, and a click goes to its tab. The first time macOS asks whether Sofya may, and it
needs the app: `target/release/sofya` alone can't. However loud a program is, it's heard once a
second, and every five seconds if it only repeats itself. Nothing calls you from the tab that you're
looking at, nor while no window shows it.

One that says how far it is (OSC 9;4) gets a line along the top: blue, red when it failed, yellow
when it waits, and darker when it doesn't know how long it will take.

## Images

Programs can show images (the Kitty protocol, as in Ghostty: no sixel), still or moving, and keep 128
MB of them in each of the terminal's two screens; the oldest go first. The window has its own copies of
those in view. One that would take more than that by itself doesn't show. `kitten icat`, `timg`, yazi and
snacks.nvim do. In tmux they need `allow-passthrough on`, `timg` needs `-pk`, and snacks.nvim, when
tmux has `extended-keys on`, needs `SNACKS_GHOSTTY=1` in its variables.

What that lets a program do is in [Permissions](permissions.md#images).

## tmux

- A tab opened from tmux starts in the folder of the pane that shows, if tmux is on this Mac and at its
usual socket.
- In tmux, a program has to send notifications past it (`allow-passthrough on`), and tmux tells of the
progress of the pane in front.
- Images take `allow-passthrough on` too.
- [The question before a dangerous paste](#paste-and-drop) never comes there.

## What programs see

Asked for its name (XTVERSION), Sofya says `ghostty 1.4.0 (sofya …)`: programs that know what a
terminal can do by its name know that one, and what answers inside is Ghostty's. tmux is one of them,
and lets links, progress and whole frames through. `TERM_PROGRAM` is `sofya`.
