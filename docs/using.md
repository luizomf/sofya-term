# Using Sofya

- [Starting it](#starting-it) from a terminal, with a command or a session of its own
- [Sessions and windows](#sessions-and-windows): open, sleep and end them, and what quitting does
- [The panel](#the-panel): find any window by some letters of its name, and go there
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
sofya attach -t notes                  # the session with this name
sofya a                                # the last session you were in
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

## Sessions and windows

A window is one shell with its screen. A session is a name for windows that belong together, and each tab shows
one session at a time. macOS calls a window what holds the tabs, and here that's a window of the app.

A new tab is a terminal with nothing around it. It becomes a session with the second window, or as soon as you give a
name to it or to its window. From then on a row at the bottom lists the windows, `code:1 zsh:2`, and has the name of the
session at the right: with `docs` there, the second one is `docs:2` for every command. A window without a name says what
runs in it. Without the second window, or with an empty name in the place of the one you gave, it's only a terminal again.
Until then `sofya ls` calls it by its folder, `docs-2` if there's a `docs`, since a command has to call it something,
and it takes another when you want that one for a session. A
session that `sofya new` begins has the row from the start.

All of this, the keys and the names of the commands come from [tmux](https://github.com/tmux/tmux), whose authors deserve
the credit.

Where the key begins with Control B, let go of it and then press the other.

| To | Key | Command |
| --- | --- | --- |
| open a window in this session | Control B `c` | `sofya new-window` |
| open a session in a tab, in a window of the app | Command T, Command N | `sofya new-session` |
| see every session, and go to any window | Command P, or Control B `s` | `sofya ls`, `sofya list-windows -a` |
| go to a window | Control B and `1` to `9`, or a click | `sofya attach -t notes:2` |
| go to the next, the one before, the last one you were in | Control B `n`, `p`, `l` | |
| go to another session in this tab | | `sofya attach -t notes` |
| go back to the session that this tab had before | Control B `L` | `sofya attach`, to the last you were in, and to a tab that is only a terminal if there is no other |
| leave a session, for the terminal that this tab was | Control B `d` | |
| move a window along the row | Control B `<` and `>`, or drag it | `sofya swap-window -s 4 -t 2` |
| name a window, the session | Control B `,` and `$` | `sofya rename-window`, `rename-session` |
| put a window to sleep, and wake it by going there | Control B `x` | `sofya sleep-window` |
| end a window for good | `exit`, Control B `&` or Shift Command W | `sofya kill-window` |
| close a tab, or a window of the app and its tabs | Command W, Option Command W | |
| bring back the last that was closed | Shift Command T | `sofya attach -t notes` |
| quit | Command Q | |

Closing a tab ends nothing that runs: its windows go on, out of sight, and the panel has them. Only a tab that is still
just a terminal, with its shell at the prompt, ends with it, and leaves no window behind; Shift Command T brings it back
with a new shell in the same folder. The same happens to the terminal that a tab was before it showed a session, once the
tab is closed, and not before. Something in the background keeps it too, whoever runs it (`sudo`), and so does a shell that is
busy with a loop or a `read` of its own. If Sofya can't tell what a shell is doing, it goes on. Sleeping ends the shell and keeps the window in its place, with
its name and folder, and going there opens a new shell. Ending takes the window off the list, and nothing brings
it back. The last two ask first if something runs, but not when they're typed as commands.

`sofya new` and `sofya attach` change the tab where you type them, and the session that was there goes on without one. A
session that has a tab is shown there. Only Command T adds one, and so does a command from elsewhere: another
terminal, a tmux, a script.

Control B `d` leaves the session for the prompt where you typed that, however many sessions the tab went through since. A
tab that never was a terminal, or whose terminal ended, gets a new one in the same folder. The session goes on.

`sofya attach -t %17` shows a tab that is only a terminal in another, and gives it no name: it goes on being one.

A window that you put to sleep takes you to the last one you were in that is awake, whatever its session, in the same
tab. If there's none, it takes you to one of this session where you never were, such as those of `new-window -d`, and
then to what another tab shows. With nothing awake you stay. When the last window of a session ends, its tab goes back
the same way. One that never had another session closes instead, unless it's the only tab.

Going to a session, by its name or back to it, shows the last window you were in that is awake. One that you put to
sleep wakes when you go to that window, or when the whole session sleeps.

In the row, ✚ is a window that printed something since you were there, 🔔 one that rang, and a dim one sleeps.

With tmux, mosh, screen or zellij in front, Control B goes to that program. With ssh it goes to the other side while
something there has the whole screen, as a tmux does, and an editor too; at a prompt it's for the windows here. For any
other program, and for a tmux at the other side that was told not to take the whole screen, press it twice to send one.

Quitting puts every window to sleep, and asks first if something runs or a session has no tab; Enter there leaves them
all running. The tabs that are only terminals come back too, and so does the one that Control B `d` goes back to. One whose tab
was closed while something ran in it, and that only waits by now, ends without a question, unless you leave the others running.
Turning the Mac off or logging out does it without asking. The next time that you open Sofya, the tabs are
where they were, and each window opens a new shell when you go there. One that began with `sofya -e` runs its command again.

The commands work with the app closed too, and `sofya --help` has their options. The beginning of one is enough when no
other has it: `sofya a -t notes`. One that ends a shell wants `-t` then, since `sl` is a slip away from `ls`. `-t` takes
a session, `session:2`, `session:name` or the number that `list-windows` shows (`%17`), always exact, and only `2` for a
window of the session where you type, where a session called `2` is `2:`; without it, it's the window where you type.
`swap-window` takes `+1` and `-1` too, and leaves you in the window where you are, `-d` or not. `new-window -d` opens
one without showing it: with no command it sleeps, and a command there gets few variables, none of them from your shell.

With its last window closed the app stays in the Dock. A click there is the same as opening it, or the new build
if the app was replaced meanwhile. The keys that open a tab or a window of the app work there too. Started by hand from a
terminal, it leaves with its last window.

A command that fails keeps its window open, with what it said: Enter runs it again, and Control D ends
the window. An ssh from before the network was up is one Enter away.

## The panel

Command P opens it at the right, over the terminal. Type some letters of a session, a window or a title, and Enter goes
there: for a session called `garden`, `gar`, or `gar2` for its second window, or `gar notes` for the one with that name.
The letters have to be in that order, with anything between them, and words in any order. With nothing typed, Enter goes back to the window where you were before. The name of a session alone goes to the
window of it that you used last and that is awake, other than the one where you are.

| | |
| --- | --- |
| Command P, or Control B and then `s`, `w` or Control L | open it |
| the same again, Escape, Control C, G or `[`, or a click outside | close it |
| Enter, or a click | go there, in this tab, or in the one that already has that session |
| Command Enter, Command click | go there in a new tab |
| Tab, Shift Tab | to the window that you used before this one, and back |
| ↑ ↓, Control P and N, or K and J | to the row above, below |
| ← → | along the windows of a session that sleeps, with nothing typed |
| Control U, Control W | delete what was typed, or a word of it |
| Shift Command S (as in sidebar), or Shift Command P | open it pinned, so that it stays beside the terminal, or pin it if it's open; again closes it |

The sessions that you used last come first, with a row for each window, and those that sleep are below, by name. A tab that
is only a terminal is there by what runs in it, with its folder. Blue is
the window where you are, 🔔 one that rang, ✚ one that printed something since you were there, and `Z` one that sleeps.
Looking wakes nothing, and only the window where you go wakes.

A search also finds folders: the Git repositories that are beside the folders of your sessions and have no session yet. Enter there
begins one.

Pinned or not, the panel that you open has the keyboard, and an edge around it while it does: no key that you press there
reaches the shell. Enter, Escape and a click on the terminal give the keyboard back, and a pinned panel stays there: Command P
searches in it again, and Shift Command S closes it. Its rows stay where they are while you work, and get in order again when
you search. In a window that's too narrow for both, it only shows while you search, and either key brings it back. It's still
there the next time that you open Sofya, with the keyboard in the terminal.

## Keys and mouse

| | |
| --- | --- |
| Command C, Command V | copy, paste |
| Command A | select everything, with what scrolled away |
| Command K | empty the screen, and forget what scrolled away |
| Command F | look for something, on the screen and in what scrolled away |
| Enter or Command G, Shift Enter or Shift Command G | to the match above, to the one below |
| Command P, Shift Command S | [the panel](#the-panel): open or close it, the same with it pinned |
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
| Command 1 to 8, Command 9 | to that tab, to the last one |
| Control Tab, Shift Command ], Shift Command L | to the next tab |
| Shift Control Tab, Shift Command [, Shift Command H | to the one before |
| Command M | minimize the window |
| Command ← →, Option ← → | to the ends of the line, a word at a time |
| Command Backspace | delete to the start of the line |
| Command | on a link, show where it goes, at the bottom |
| Command click | open the address under the mouse; a file is only shown in its folder |
| Shift | select in a program that has the mouse |
| click on a tab or on a window in its row, or drag it | show it, move it along the row |
| Shift click | bring the nearer end of what is selected here; the other stays |
| Option, dragging | select a block |
| Shift ← → ↑ ↓, Page Up, Page Down, Home, End | move the end of what is selected |

The mouse selects, or goes to the program that asks for it, and the wheel goes through what scrolled away.
The Option key on the left is Alt for programs.

A key with Command that does nothing here goes to the program, if it speaks the Kitty keyboard protocol
as Neovim does. Not through tmux, which would make an Alt of it, and spoil the line at a prompt. Command P,
Shift Command P and Shift Command S never get there: they're the panel's.

## Tabs and the title bar

With two tabs or more there's a row of them above the terminal, each with its session and the name of the Mac, or with
what runs in it and its folder, `zsh · docs`, while it's only a terminal. The window opens without a title bar. To move it, take the mouse to the top and drag the three
dots that show up in the middle; a click there is still for the tab below them. Shift
Command D shows the title bar, with its buttons.

With tmux, ssh, mosh, screen or zellij in front, a tab has the title that comes from there, if one does. A title that a
program gave while it had the whole screen, as tmux and Vim do, ends when it leaves, and the one from before is back.

Shift Command B hides the row and gives its room to the terminal, until you press it again. The window
keeps its size, the tabs stay, and the keys that change tabs work as before. When a tab rings meanwhile,
the three dots stay there in yellow until you've been to it. Each new window opens with the row.

## Search

The search takes capitals for small letters, and an É only for an É. A program that has the whole screen
keeps what scrolled away for itself, so in tmux it finds what's on the screen, and the rest is for tmux's
own search.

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
