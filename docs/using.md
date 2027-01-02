# Using Sofya

Every day:

- [Open, close, get back](#open-close-get-back): what happens to a shell when you close a tab, quit or restart
- [Sessions and windows](#sessions-and-windows), as in tmux
- [The panel](#the-panel): find any window by a few letters
- [Search, copy, paste, links](#search-copy-paste-links)
- [Keys and mouse](#keys-and-mouse): all of them, on a Mac and on Linux

With agents:

- [Talk to one agent, and it runs the others](talk-to-one.md), each in a window of its own
- [Agents in Sofya](agents.md): it calls you when one needs you, Claude Code and [some others](agents.md#what-each-agent-has) come back where you left them, and an agent or a script works in
  another window and knows how it went

Further:

- [In any other terminal](#in-any-other-terminal): your windows on a phone, or on somebody else's machine
- [Other machines](#other-machines): their windows, files, clipboard and `localhost`
- [What programs see](#what-programs-see): images, notifications, tmux
- [When something looks wrong](#when-something-looks-wrong)

Six words come up all the time:

- A **window** is one shell with its screen, as in tmux.
- A **split** is each part of a window that shows several shells side by side. tmux calls it a pane, and so do the
  commands that come from there, such as `sofya list-panes`.
- A **session** is a name for windows that belong together.
- A **tab** shows one session at a time.
- An **app window** is what macOS calls a window. It holds the tabs.
- A window **sleeps** when its shell has ended and its name and folder are kept. Going there wakes it, with a new shell.

The keys here are those of a Mac. [The table](#keys-and-mouse) has those of Linux beside them, and [Sofya on Linux](linux.md) what
else is different there. Sofya needs Wayland there, and doesn't run on X11.

On a Mac the menus have nearly all that Sofya does, each with its key. `⌃B c` there means `Ctrl+B`, let go, and then `c` (macOS 13
doesn't show those). On Linux, `sofya list-keys` prints them.

The first window that you ever open has one line about what stays when you close it. It goes with your first key, for good. On a Mac
it also has its title bar, with the three lights and three buttons at the right. `Option+Cmd+T` takes the bar away, and brings it
back: the terminal then has the whole window, and every window after that opens as the last one was.

## Open, close, get back

| You | What happens to the shell |
| --- | --- |
| close a tab (`Cmd+W`) or an app window (`Option+Cmd+W`) | what runs goes on, out of sight |
| close a tab that sits at an empty prompt | it ends. `Shift+Cmd+T` opens a new one in the same folder |
| close one split of a window that has several (`Cmd+W`) | it ends at an empty prompt that nothing but you has used, and otherwise goes on as a window of its own, the last in the status line |
| close the tab with all of them (`Ctrl+Cmd+W`, or `Ctrl+B` `X`) | as for any tab. All of them have to be at an empty prompt, or all go on |
| put a window to sleep (`Ctrl+B` `x`) | it ends, and the window keeps its name and folder |
| type `exit`, or press `Shift+Cmd+W` | it ends and leaves the list, for good |
| end the window (`Ctrl+B` `&`) | the same, for all the shells in it |
| [end a window from the panel](#end-a-window-from-the-panel) | it ends, and leaves the list when you leave the panel. Until then you can have it back |
| quit (`Cmd+Q`), with every window in a tab and nothing running | it ends, and every window sleeps |
| quit with something running, or a window with a name and no tab | Sofya asks. Enter leaves all of them running |
| nothing, and the app crashes | it goes on. The shells don't live in the app |
| restart the computer | everything that ran ends. Your tabs and windows come back asleep |

**Closed something by accident?** `Shift+Cmd+T` brings back the last tab, split or app window that was closed, in its place, and
pressed again, the one before. `Cmd+P` lists everything that still runs, with a tab or without one.

**Closing a tab never ends what runs in it.** Only a tab that is a plain shell, waiting at its prompt with nothing in the
background, ends when you close it. Give it a name or a second window and it stays. When Sofya can't tell what a shell is
doing, it keeps it.

**Quitting asks** when something runs, or when a window with a name has no tab. Enter leaves everything as it is, idle shells
included. A shell with no tab and no name that only waits ends with no question: it's what is left of a tab that was closed
while something ran in it, with what that printed. The other button, *Quit and End Them*, puts everything to sleep. The next time your tabs are where they were, and a window
that slept has a new shell in the same folder. A tab from `sofya -e` runs its command again. Logging out or shutting down doesn't ask.

Closing the last app window leaves Sofya in the Dock, and a click there opens it again. On Linux the app ends, and the shells
go on.

From a shell:

```sh
sofya -e ssh somewhere         # a new tab that runs this command
sofya new -s notes             # a session called notes, in this tab
sofya attach -t notes          # go to that session
sofya a                        # to the last one you were in
sofya --help                   # the commands used most, in one screen
sofya help commands            # all of them
sofya list-keys                # all the keys, in groups
sofya list-keys split          # only those for a word
```

What these print has a few colors when it's you who reads it: a title is dim, a command or a key is bold, and in a list an agent that
works, has answered or waits for you has the color that the panel gives it. They are your theme's. Into a pipe or a file there are none,
nor with `NO_COLOR` set.

A tab from `sofya -e` starts in the folder where you typed it, with the same variables. If its command fails, the tab stays with
what it said: Enter runs it again, and `Ctrl+D` closes it. After a sleep it runs without those variables, since they aren't written down.

## Sessions and windows

A new tab is only a terminal, with nothing around it. Open a second window in it with `Ctrl+B` `c`, or name it, and it becomes a
session. The status line, at the bottom, then lists its windows, with the session's name at the right. `Option+Cmd+/` hides it, and shows it again.

All of this comes from [tmux](https://github.com/tmux/tmux), names of the commands included. Press `Ctrl+B`, let go, and then the
other key.

| To | Key | Command |
| --- | --- | --- |
| open a window in this session | `Ctrl+B` `c` | `sofya new-window` |
| open a session | `Cmd+T`, in a new tab | `sofya new-session`, in this one |
| go to a window | `Ctrl+B` `1` to `9`, or click it | `sofya attach -t notes:2` |
| the next, the previous, the last awake one you were in | `Ctrl+B` `n`, `p`, `l` | |
| go back to the last awake window, in any session | `Ctrl` and the key above `Tab`: [back and forth](#back-and-forth) | |
| go back to the last awake session, on any machine | `Ctrl+B` `L` | `sofya attach`, awake or not |
| go through all that are awake, in any session | `Shift+Cmd+J`, `Shift+Cmd+K`, in [the order of the panel](#one-by-one) | |
| see all of them | `Cmd+P`, or `Ctrl+B` `s` | `sofya list-windows -a`, which also says how each one is, or `sofya ls` for the sessions |
| leave the session, for the prompt where this tab began | `Ctrl+B` `d` | |
| name the window, the session | `Ctrl+B` `,` and `$` | `sofya rename-window`, `rename-session` |
| move the window along the status line | `Ctrl+B` `<` `>`, or drag it | `sofya swap-window -s 4 -t 2` |
| hide the status line, show it | `Option+Cmd+/` | `sofya set status off`, `on` |
| put the window to sleep | `Ctrl+B` `x` | `sofya sleep-window` |
| close the tab, with all that shows in it | `Ctrl+B` `X` | |
| end the window | `exit`, `Ctrl+B` `&` | `sofya kill-window` |
| give it a new shell in the same place | | `sofya respawn-window` |

**If your hands know tmux,** some things differ:

- `Ctrl+B` `x` puts a window to sleep, where tmux kills the pane.
- `Ctrl+B` `<` and `>` move the window along the status line, where tmux opens a menu.
- `sofya set status off` is for the app window where you type it, with all its tabs, and `set -g` for all app windows. There's no other option to set.
- `Ctrl+B` `q` and `Space` do nothing among [splits](#splits), which are only numbered from 1, as windows are.
- There's no copy mode: select with the mouse, or [search](#search-copy-paste-links).
- The prefix is always `Ctrl+B`.
- A command that types in a window or ends one takes a single `-t`, where tmux goes by the last. `wait-window` takes [several](agents.md#several-at-once).
- `sofya new-session -d` starts no shell until somebody uses the window, and `sofya ls` says `1 window, 0 awake`.

When a window sleeps or ends, or you close its tab, you go to the last window you were in that is awake, whatever its session or
machine, unless [another terminal](#in-any-other-terminal) shows it. `Ctrl+B` `x` and `&` ask first if something runs there. The commands don't ask.

`Ctrl+B` `l` and `L` wake nothing, and say so when there's nothing awake to go back to. A window wakes when you go to it by its number, `n` or `p`,
a click, the panel or `sofya attach`, and when `sofya type` types in it.

`Ctrl+B` `d` leaves the session running and gives you back the prompt where you typed `sofya`. When the shell of that prompt ends, the tab
closes, as after a tmux that you left. The panel still has the session.

A session shows in one tab at a time: `sofya attach` takes you to the tab that has it, if there is one.

`-t` takes a session (`notes`), a window by number or name (`notes:2`, `notes:draft`), or an id (`%17`), always exact. Without it, a
command is about the window where you type it. You can shorten a command while no other starts the same way, as in `sofya a`. All of
them work with the app closed too.

With tmux, mosh, screen or zellij in front, `Ctrl+B` goes to that program. In an `ssh` it goes to the other side while something there
has the whole screen, since that may be a tmux. [An agent that Sofya knows](agents.md#what-each-agent-has) right there isn't one, so the key stays with Sofya. Anywhere else, press it
twice to send one.

A sign after a window's name says how it is, and a tab has the one of its windows that asks most of you. [The signs](#the-signs) are the
same everywhere. A dim name sleeps.

### Splits

A window can show several shells side by side, each in a split. `Cmd+D` opens one at the right of where you are, and `Shift+Cmd+D` one below, in the same folder and each
with half of the room. On Linux they are `Ctrl+Shift+D` and `Ctrl+Shift+Alt+D`. The keys of tmux do it too. If `"` waits for a
letter on your keyboard, press the space bar after it, as you do to type one:

| To | Key | Command |
| --- | --- | --- |
| open a split at the right, below | `Cmd+D`, `Shift+Cmd+D`, or `Ctrl+B` `%` and `"` | `sofya split-window -h`, `sofya split-window` |
| go to the one at a side | `Option+Cmd` and an arrow, `Ctrl+B` and an arrow, or click it | `sofya select-pane -L`, `-R`, `-U`, `-D` |
| go to the next, the previous | `Cmd+]` or `Ctrl+B` `o`, `Cmd+[` | |
| give it all the room, and back | `Shift+Cmd+Enter`, or `Ctrl+B` `z` | |
| close it | `Cmd+W` | |
| make it a window of its own | `Ctrl+B` `!` | `sofya break-pane` |
| put it at another side, or in the place of another | drag its header | |
| take it to another tab, or to one of its own | drag its header to the tabs | |
| bring a window beside this split, also from another session | drag its tab, or the window in the status line, over this one | `sofya join-pane -h -s notes:3` |
| give it more of the room, or less | `Control+Cmd` and an arrow, or drag the line between two | `sofya resize-pane -R 10`, `-x 30%` |
| give all of them the same | `Control+Cmd+=` | |

The one with the keyboard has its three dots in blue, and a lighter edge.

With the mouse, go to the top of a split, above its first row. A header comes there, under the dots, with what runs in it, how its agent is and since when, what
the agent asks, and the folder if the others here are in another one. At its right are four buttons: a split at the right, one below, all the room or
back, and close. A click anywhere else on the header only goes to that split. It leaves with the mouse, or as soon as you type, and no row moves.
A program with something of its own to click in its first row gets the mouse there when it comes from below.

Drag a split by its header to put it elsewhere in the window: the mouse is an open hand there, and an arrow over the buttons. A bright border,
with a little of its color inside, shows where it lands, over whatever runs there: near a side of another split it takes that half of it, near an
edge of the window that whole side, and in the middle of another the two change places. The edge of the window counts all along it and a little past
it, so a split goes under all the others, or beside them all, from wherever it is. Nothing moves until you let go, and Esc gives up.

The tabs are at the top while you drag, also when there is only one. Let go on a tab and the split goes to the right of what that one shows. Wait
over it for half a second and it opens, so you choose the place in there. Let go between two tabs, or after the last, and the split gets a tab of its
own. Over its own tab it's the same, and the new tab comes after that one. What goes with the mouse says so, and also when there's no room for the split
there. Each tab is a session, so the split is in that one from then on, and a session with none left is gone. A split stays on its machine: the
tabs of others are dim. If that machine refuses what you move, as one with an older Sofya does, it all goes back to where it was and the
window says why.

A window with no split has no header, and goes by its tab: pull that down, out of the row, and what you had before shows below it, with the places
lighting up as above. From the status line it goes the same way, pulled up out of it. Within its row, a tab or a window only changes
its place there, and so does one with splits wherever you pull it.

The line between two splits lights up under the mouse. Drag it, and each side says how many columns or rows it has. Two clicks give both the same, and Esc puts it back.

They are still one window: one name in the status line, one place in the panel, and `Ctrl+B` `n` goes past all of them at once. Going to the window leads
to the split where you were. Each has a number in it, from 1, so `notes:2.1` is the first split of that window for any command.

Each sleeps, wakes and ends by itself. `Ctrl+B` `x` puts only the one with the keyboard to sleep, and its place waits for it. `Ctrl+B` `&` ends the
window, with all of them. The commands that do that, `sleep-window` and `kill-window`, are for one split: `-t notes:2` says which ones there are, and
does nothing. A file that you drop goes to the split under it.

The keys open nothing where a split would have too little room to be of use. For two windows side by side `Cmd+N` opens an app window as large as
this one, a little to the side, or a little smaller where the screen is full.

## The panel

`Cmd+P` opens it. Type a few letters of a session or a window, and press Enter to go there. For a session called `garden`,
`gar` is enough, `gar2` is its second window, and `gar notes` the one called `notes`. With nothing typed, Enter goes back to the
window where you were before.

It also finds:

- a window by the machine it's on. A machine's name and Enter goes to where you last were on that machine;
- an `ssh` by the host where it goes;
- a window by the last part of its folder: `docs` finds one that is in `~/work/docs`;
- a Git repository beside the folders of your sessions. Enter begins a session there.

When it finds nothing, `Cmd+Enter` begins a session with the name you typed.

A session has one tab, so `Cmd+Enter` goes to that tab when it's there already.

What's awake is on top, in a search too, and below the line is what sleeps, which stays asleep until you go there. Enter goes to what
matches best, even if that sleeps: the start of a word counts more than its middle, and of two that match as well, the one that is
awake wins. You can skip letters, `gdn` for `garden`, but not mix two names in one word: put a space between them. What you typed has a line under it. The sessions are by name, and
their windows by number. With [other machines](#other-machines) there, each has a heading, this one first. Whoever needs you comes
first on its machine. At the left is [the sign](#the-signs) of how each window is. Blue is where you are.

| Key | |
| --- | --- |
| Enter, or a click | go there |
| `Cmd+Enter`, `Cmd`+click | go there in a new tab |
| `↑` `↓`, `Ctrl+P` `Ctrl+N`, `Ctrl+K` `Ctrl+J` | up and down |
| `Tab`, `Shift+Tab` | the next window, the previous one |
| `PageUp` `PageDown`, `Home` `End` | a page of rows, the first and the last |
| `←` `→` | along the windows of one line, with nothing typed. Left of the first one is its session |
| `Shift+Cmd+W` | [end it](#end-a-window-from-the-panel) |
| `Cmd+Z` | have back what you ended last |
| `Shift+Cmd+U` | [mark it as not seen](#the-signs), or as seen |
| a click with the right button | what you can do with that window |
| `Ctrl+U`, `Ctrl+W` | delete what you typed, or one word of it |
| `Esc`, `Cmd+P`, `Cmd+W`, a click outside | close it |
| `Shift+Cmd+S`, `Shift+Cmd+P` | pin it, or close it when it's pinned |

**Pinned,** it stays beside the terminal and says more: what each agent asks or does, in its own words, and after a minute for how
long, or what a turn that is over left running. What sleeps is folded into one line at the bottom, blue while you're in one of them. A click opens it, and it stays open, the
next time too, until another click there. While the mouse or the keyboard is in the panel, every window keeps its place. Enter,
`Esc` or a click on the terminal gives the keyboard back, and `Cmd+P` searches again.

On a Mac, a window with its title bar (`Option+Cmd+T`) has a button for this at the right end of the bar: a window with its right
side marked. A click shows the panel beside the terminal and another hides it, as `Shift+Cmd+S` does, and the side is full while the
panel is there. Two more are at its left: a plus opens a tab, as `Cmd+T` does, and a window cut in two opens a split at the right of
where you are, as `Cmd+D` does. Each says its name and its key to a mouse that stays. With no title bar there are no buttons, and on Linux
the bar has none either, since the desktop draws it, and the one that Sofya has under GNOME takes no button: there the keys do it.

### Back and forth

Hold `Ctrl` and tap the key above `Tab`, the one that has a `` ` `` on an American keyboard, and you're in the window that you used
before, in any session and on any machine. The same again brings you back.

Keep `Ctrl` down and a card in the middle of the window lists the awake windows, the last used first. Each tap goes one down, and with
`Shift` one up. The mouse lights the one that it moves over. Let go of `Ctrl` to go to the one that is lit, or click on any of them.
`Esc` or a click beside the card leaves you where you are, and so does going to another app. Until you let go, no window counts as seen
or used.

A window with [splits](#splits) is one of them, and you arrive in the split where you were last. Going from one of its splits
to the one beside it is no change of window, so the window that you used before is still another one.

A quick tap shows no card at all. The panel stays as it is meanwhile, so a pinned one has every window in its own place, also while the
card shows them in another order.

What matters is where the key is, and not what is on it. Where it's an accent, as with *Brazilian - Pro*, it leaves none for your next
letter. In the menus of a Mac, *Window*, *Last Used Window* shows the key as your keyboard has it. Keyboards differ:

- **On a European keyboard of Apple** the key beside the left `Shift` does it too. It's the one with the `` ` `` on many of them.
- **On a Japanese one** there's no key above `Tab` on a Mac. Use the menu. On Linux it's the one that turns Japanese input on
  (`半角/全角`), which your desktop may take first.
- **Rime**, an input method for Chinese, opens its own menu with the same keys, and gets them first while it's on. Its settings can change that.

### One by one

`Shift+Cmd+J` goes to the next window down the panel, and `Shift+Cmd+K` to the one above, whether the panel is open or not. They go
through every window that is awake, in all sessions and on all machines, and round at the ends. What sleeps is left asleep.

A window with [splits](#splits) is one stop, in the split where you were last. If one of them sleeps, the whole window is
left out here, in [the card](#back-and-forth) and by `Ctrl+B` `l` and `L`, since going there wakes it. The panel, a click on its tab and `Cmd+J`
still take you there.

While you go from one to the next, every window keeps its place, even if an agent begins to need you. Once you type or click, or stay in
one for ten seconds, the panel is in order again.

To [go back](#back-and-forth) after that leads to where you began, and not to one that you went through.

A window that you only go through keeps its green check, and its mark as not seen. Stay there for two seconds, or type something, and you
have seen it.

### End a window from the panel

`Shift+Cmd+W` ends the window that is lit, without going there. On Linux it's `Ctrl+Shift+Alt+W`. The right button of the mouse has
it too, in a menu, with one line to put the window to sleep and one to end its whole session.

A window that sleeps, or whose shell waits at an empty prompt, goes at once. If anything runs there, Sofya says what it is and asks.
It looks when you press the key, so it also asks about something that began after you opened the panel. It makes no difference if the
window is open somewhere else too, in another app window or in `sofya attach`: it ends there as well.

**`Cmd+Z` brings it back,** and pressed again, the one before. On Linux it's `Ctrl+Shift+Z`, and *Undo* at the foot of the panel does the
same. What you ended stays in its place, crossed out, until you leave the panel. So it comes back with its name, its folder and the
[conversation](agents.md#what-each-agent-has) it had, but asleep: what ran there has ended. Once you leave the panel it's gone, unless
somebody woke it meanwhile.

**For a whole session,** press `←` on its first window until all of it is lit. `Shift+Cmd+W` then ends all its windows, and one `Cmd+Z`
brings them all back. If something runs in any of them, Sofya asks once, and says in how many. A window where something begins
while you read the question isn't ended.

A window of [another machine](#other-machines) can't be ended from here: go there, and press `Shift+Cmd+W` in its tab. If that machine is off,
[close its tabs](#when-something-looks-wrong).

### The signs

They say how a window is, the same in the panel, on a tab and in the status line. Of two, you see the one that's higher here. A tab that shows
splits has a small picture for each after its name, of the agent in it or of a prompt, and a number for
those that have no room.

| | |
| --- | --- |
| a yellow dot | its [agent needs you](agents.md#when-an-agent-needs-you) |
| a green check | its agent ended a turn, and you haven't been there yet, or you marked it as not seen. Something of it may still run, which the panel beside the terminal says |
| a bell | it rang |
| a blue ring that turns | its agent works, and the turn isn't yours yet |
| a cross | it printed something since you were there |
| a moon | it sleeps. Only in the panel, and said once over all that sleep |

With the status line hidden and a single tab, the three dots at the top of the app window go yellow when another window of the session needs you
or rang.

**Small and dim, they're of an agent that works for another one,** or for a script: it waits for an answer, it's done, or it works.
Those never call you, and don't move the window up in the panel. `Cmd+J` doesn't go there, and when nobody needs you, it says whether one of
them waits for an answer. So what is large is yours. On a tab the signs of your agents go before the small ones, except that a small dot goes before a
ring.

A window at rest has none. The colors are those of your theme. The rings stand still on a Mac with *Reduce motion* on, in System Settings,
Accessibility.

**Seen it, but not read it?** One look at a window takes its check away, unless you only [went through it](#one-by-one). `Shift+Cmd+U`, on Linux `Ctrl+Shift+Alt+U`, brings it back,
and then it stays until you come there from another window, or press Enter there. `Cmd+J` goes there too. Pressed again, it marks the window
as seen. In the panel the key is for the window that is lit, and the right button of the mouse has it too. Only this app knows of the mark.
Of the splits of a window it marks one: the one with the keyboard, and in the panel the one whose line is lit. The line of their window marks the
one whose sign it shows.

## Search, copy, paste, links

**Search** with `Cmd+F`. Enter goes up to the previous match and `Shift+Enter` down. Capitals don't matter. It goes through all
the scrollback, and a window keeps the last 30,000 lines. In vim, less or tmux, which keep their own scrollback, it finds only what's on the
screen.

**Copy what the last command printed** with `Shift+Cmd+C`, all of it, however long. `sofya capture-pane --output` prints the same, for a
file or another program. It works in zsh, fish 4 and bash 5.1, and in [an older bash with two lines](agents.md#bash).

**Pasting many lines into a program that would run each one** makes Sofya ask first. Inside tmux it can't ask, so look at what you
paste there.

**A file** dragged or pasted becomes its path, quoted for the shell. In a tab of another machine
[the file goes there first](#in-a-tab-of-another-machine).

**Links** open with `Cmd`+click, and show where they go while you hold `Cmd`. Sites open with or without `https://`: `example.com/page`
does, and `docs.rs/x` doesn't, since it looks like a file.

**The path of a file** is a link too, if the file is there: `/tmp/plot.png`, `~/notes.md`, `src/main.rs:12`. One without a folder in front is
looked for where the program in front is, and then where the shell is. A name with spaces works in quotes, or after a `/`, `~/` or `./`.

**The click opens the file beside your shell,** on the machine of that tab, and `q` closes it. A picture is drawn: PNG, JPEG, GIF or WebP. A text
opens at that line in your editor, the one in `VISUAL` or `EDITOR`, or in `less` if you have none there. Of anything else you read what it is, and
in which folder. The next file takes the place of a picture, and never that of an editor, which may have something you didn't save. `sofya look FILE`
does the same where you type it.

At the end of an `ssh` that you typed, paths are no links, since the files are on the other machine. Sofya can't tell that in a tmux, in a
`docker exec`, or with an `ssh` that runs a command or is in a script. There a path of the other side is a link if this machine has it too, and
it leads to the file of this one.

**A program can write to your clipboard** (OSC 52), and never read it.

## Keys and mouse

`sofya list-keys` prints the keys of the machine where you type it, under the titles of this table, and
`sofya list-keys split` only those that answer to a word: a title, or what a key does. On Linux, `Ctrl+Shift` takes the place of `Cmd`, and
`Ctrl+Shift+Alt` that of `Shift+Cmd`. Where the table has two keys for Linux, both work.

| | Mac | Linux |
| --- | --- | --- |
| **Tabs** | | |
| new tab, new app window | `Cmd+T`, `Cmd+N` | `Ctrl+Shift+T`, `Ctrl+Shift+N` |
| close the tab, or one split of several in it; what runs goes on | `Cmd+W` | `Ctrl+Shift+W` |
| close the tab with all its splits | `Ctrl+Cmd+W`, `Ctrl+B` `X` | `Ctrl+B` `X` |
| close the app window; what runs goes on | `Option+Cmd+W` | as your desktop does (`Alt+F4`) |
| bring back what was closed | `Shift+Cmd+T` | `Ctrl+Shift+Alt+T` |
| end the shell, or in the panel [the window that is lit](#end-a-window-from-the-panel) | `Shift+Cmd+W` | `Ctrl+Shift+Alt+W` |
| in the panel, have it back | `Cmd+Z` | `Ctrl+Shift+Z` |
| go to tab 1 to 8, to the last | `Cmd+1` to `8`, `Cmd+9` | `Alt+1` to `8`, `Alt+9` |
| next tab | `Ctrl+Tab`, `Shift+Cmd+]`, `Shift+Cmd+L` | `Ctrl+Tab`, `Ctrl+Shift+→` |
| previous tab | `Ctrl+Shift+Tab`, `Shift+Cmd+[`, `Shift+Cmd+H` | `Ctrl+Shift+Tab`, `Ctrl+Shift+←` |
| **Splits** | | |
| one more at the right, below | `Cmd+D`, `Shift+Cmd+D` | `Ctrl+Shift+D`, `Ctrl+Shift+Alt+D` |
| to the one at a side; the program's when there's only one | `Option+Cmd` and an arrow | `Ctrl+Alt` and an arrow |
| to the next one, to the one before; the program's when there's only one | `Cmd+]`, `Cmd+[` | `Ctrl+Shift+]`, `Ctrl+Shift+[` |
| move the line beside it; the program's when there's only one | `Control+Cmd` and an arrow | `Ctrl+Shift+Super` and an arrow |
| give all of them the same room | `Control+Cmd+=` | `Ctrl+Shift+Super+=` |
| all the room for this one, and back; the program's when there's only one | `Shift+Cmd+Enter` | `Ctrl+Shift+Alt+Enter` |
| **Get around** | | |
| the panel | `Cmd+P` | `Ctrl+Shift+P` |
| the panel, pinned | `Shift+Cmd+S`, `Shift+Cmd+P` | `Ctrl+Shift+Alt+S`, `Ctrl+Shift+Alt+P` |
| the next window that needs you | `Cmd+J` | `Ctrl+Shift+J` |
| [back to the window used before](#back-and-forth); hold `Ctrl` for the list, and `Shift` goes up | `Ctrl` and the key above `Tab` | the same |
| the next awake window, [down the panel](#one-by-one), and the one above | `Shift+Cmd+J`, `Shift+Cmd+K` | `Ctrl+Shift+Alt+J`, `Ctrl+Shift+Alt+K` |
| mark the window as not seen, or as seen | `Shift+Cmd+U` | `Ctrl+Shift+Alt+U` |
| a page up, down | `Cmd+PageUp`, `Cmd+PageDown` | `Shift+PageUp`, `Shift+PageDown` |
| to the top, to the end | `Cmd+Home`, `Cmd+End` | `Shift+Home`, `Shift+End` |
| to the previous, next command | `Cmd+↑`, `Cmd+↓` | `Ctrl+Shift+PageUp`, `Ctrl+Shift+PageDown` |
| **Search and copy** | | |
| search | `Cmd+F` | `Ctrl+Shift+F` |
| the match above, below | `Cmd+G`, `Shift+Cmd+G` | `Ctrl+Shift+G`, `Ctrl+Shift+Alt+G` |
| search for what is selected | `Cmd+E` | `Ctrl+Shift+E` |
| close the search | `Esc`, `Shift+Cmd+F` | `Esc`, `Ctrl+Shift+Alt+F` |
| copy | `Cmd+C` | `Ctrl+Shift+C`, `Ctrl+Insert` |
| paste | `Cmd+V` | `Ctrl+Shift+V`, `Shift+Insert`, the middle button |
| copy what the last command printed | `Shift+Cmd+C` | `Ctrl+Shift+Alt+C` |
| select all | `Cmd+A` | `Ctrl+Shift+A` |
| clear the screen and the scrollback | `Cmd+K` | `Ctrl+Shift+K` |
| **Edit the line** | | |
| to its start, its end | `Cmd+←`, `Cmd+→` | your shell's own (`Ctrl+A`, `Ctrl+E`) |
| a word back, forward | `Option+←`, `Option+→` | your shell's own (`Alt+B`, `Alt+F`) |
| delete to its start | `Cmd+Backspace` | `Ctrl+Shift+Backspace` |
| pick an emoji | `Ctrl+Cmd+Space` | as your desktop does |
| **The app** | | |
| larger letters, smaller, normal | `Cmd++`, `Cmd+-`, `Cmd+0` | `Ctrl++`, `Ctrl+-`, `Ctrl+0` |
| full screen | `Cmd+Enter`, `Ctrl+Cmd+F` | `Ctrl+Enter`, `F11` |
| show or hide the title bar; new windows open as the last one was, also the next time | `Option+Cmd+T` | `Ctrl+Shift+F11` |
| show or hide the tabs | `Option+Cmd+B` | `Ctrl+Shift+Alt+B` |
| show or hide the status line; new windows open as the last one was, also the next time | `Option+Cmd+/` | `Ctrl+Shift+/` |
| minimize | `Cmd+M` | `Ctrl+Shift+M` |
| open [the settings](settings.md) | `Cmd+,` | `Ctrl+,` |
| read them again | `Shift+Cmd+,` | `Ctrl+Shift+,` |
| quit; asks first if something runs | `Cmd+Q` | `Ctrl+Shift+Q` |

A key with `Cmd` that does nothing here goes to the program, if it speaks the Kitty keyboard protocol, as Neovim does.

With the mouse:

| | |
| --- | --- |
| `Cmd`+click (`Ctrl`+click on Linux) | open the link |
| `Option`+drag | select a block |
| `Shift`+click, or `Shift` and an arrow | stretch or shrink the selection |
| `Shift`+drag | select in a program that has the mouse |
| drag the three dots at the top | move the app window |

On a Mac the left `Option` is Alt for programs, and the right one types characters. A blue mark at the right edge means that you
scrolled up, and what's new is out of sight below. Any key that types takes you back to the end.

## In any other terminal

From a phone, somebody else's machine, Terminal.app or a Linux with no desktop, `ssh` home if you aren't there, and type:

```sh
sofya                    # after an ssh: the last window you were in, or a new one
sofya a -t notes         # that session, a window (notes:2) or an id (%17)
sofya new -s notes       # a new session
```

The window fills that terminal, with no status line. Of [the splits of a window](#splits) it shows one at a time, and says which in the corner. `Ctrl+B` `d` leaves it, and what runs goes on. It goes on too if the network drops.

| After `Ctrl+B` | |
| --- | --- |
| `c` | a new window in this session |
| `n`, `p`, `l`, `1` to `9` | the next, the previous, the last awake one you were in, that one |
| `w`, `s` | list the windows of this session, or all the sessions. A window whose agent `works`, `answered` or `needs you` says so |
| `L` | the last awake session |
| `<`, `>` | move the window along its session |
| `%`, `"` | a split beside this one, or below it, and go there |
| an arrow, `o` | the next split of this window; `←` and `↑` go to the one before |
| `!` | make this split a window of its own |
| `x`, `&` | put it to sleep, end it. `y` says yes |
| `X` | leave, and close it as a tab: it ends if it only waits at a prompt, unless it has a name or a command used it before |
| `PageUp` | look at what scrolled away. `q`, `Esc` or typing goes back to the end |
| `Ctrl+B` | send one to the program |
| `?` | these keys |

**A window shows in one place at a time,** since it has one size. The last to come has it. The other says *open in another window*, and Enter
there brings it back. Where a window of the app has splits, a click on that one does too. It also comes back by itself when you leave
it in the other terminal, or when that terminal doesn't answer for a minute, as on a phone that sleeps: Enter there has it again. When a window ends or sleeps, you go to the
last one you were in that is awake and shows nowhere else, or else back to your shell.

**What you select with the mouse** goes to the clipboard of the machine where you sit, if the terminal takes it (OSC 52). Ghostty, kitty,
WezTerm and Windows Terminal do, and iTerm2 once its settings allow it. Terminal.app doesn't: hold `Fn` there, and select as if nothing had
taken the mouse. In iTerm2 it's `Option`, and elsewhere `Shift`.

Images don't show. In an `ssh` in a tab of Sofya, the tab becomes [one of that machine](#other-machines) instead. An agent that types
`sofya attach` sees nothing, since nobody typed it.

## Other machines

Go there as you always do, and type `sofya`:

```sh
ssh studio
sofya
```

The tab now belongs to `studio`. New windows and tabs that you open from it begin there, and what runs there stays when the network
drops, when you quit, and when your laptop sleeps. Its windows are in your panel, under `studio`. `Ctrl+B` `d` goes back to the
prompt of that `ssh`, which its tab and the panel call `ssh studio`. If you go on from `studio` to `box` and type `sofya` there, that
one is `box via studio`.

The name of such a tab always ends in `· studio`, and when it doesn't fit, what comes before is cut. A tmux, a screen or an `ssh` in a
tab puts its title there: after the title of an `ssh` comes `· ssh studio`, and after any other the name of the computer. What is before
that last part is [whatever a program said](permissions.md#a-tab-of-another-machine).

It has to be an `ssh` that you log in by, with the usual options for how to get there, such as a port, a user, a key or a machine
to jump through. One that runs a command there, or that a script, a pipe or an `rsync` started, is a job of this computer, and its
tab stays here. So does one with an option after the host, with one that Sofya doesn't know for a login, or that something else
started and waits for, as
`sudo ssh` or `gcloud compute ssh`: there `sofya` says after a while that the window didn't come, and nothing offers to install it.

`sofya --host studio` opens such a tab from here. Both ways use your own `ssh` and `~/.ssh/config`. They need an
ssh key, since nobody would see the question for a password, and Sofya opens no port on that machine.

**A Linux machine without Sofya:** the app asks whether to put it there. A yes copies two programs, 5 MB, to `~/.local/bin`,
for x86-64 or ARM. It takes no root, no package and no desktop. `sofya --host studio install` does the same from a script, or where
`ssh` still asks for a password. A newer app updates them when it goes there. Another Mac needs the app itself.
[What that yes means](permissions.md#sofya-on-another-machine).

If the shell there answers `command not found` for `sofya ls`, `~/.local/bin` isn't in its `PATH`: write
`~/.local/bin/sofya ls`. `sofya` alone still works, since the app finds it.

To remove it, end its windows and then, there:

```sh
rm -rf ~/.local/bin/sofya ~/.local/bin/sofya-server ~/.local/share/sofya ~/.local/state/sofya
```

**The first time, type the word `sofya` by hand.** A paste or a line from the history doesn't count, since that machine could print the
same by itself. If it isn't enough, `sofya` tells you what to do. [Why](permissions.md#a-tab-of-another-machine).

**When the network drops,** the tab dims and says that it's reconnecting, and comes back by itself. What you type meanwhile is lost.
A tab that you close meanwhile ends its idle shell there if the network is back within ten minutes. After that the shell stays, and
`sofya --host studio ls` shows it.

If `ssh` was refused, Sofya tries again after 5 minutes and then less often, or you'd be banned. It does the same when `ssh` gets in and
finds no Sofya that works, after a few quick tries, since each one is a login there. Enter tries at once.

**When that machine restarts,** the tab waits for it too. What ran there ended, so Enter begins a new shell in the same folder, with
[the line of your agent](agents.md#claude-code-where-you-left-it), if you were in a conversation.

**When you go on from `studio` to a third machine,** and the tab goes along, the window on `studio` where you typed that `ssh` is in no list:
`Ctrl+B` `d` takes you back to it. If the app is away for more than half a minute, as when your laptop sleeps, `sofya ls` on `studio`
shows that window until it's back. If somebody goes to it there meanwhile, it stays in the list, and doesn't end with your tab. Nor does it
end if something besides that `ssh` runs there, such as a job in the background, or a script that the `ssh` is a part of.

**A window of `studio` can be open on two Macs.** The last one to go there has it, and Enter brings it back to the other.

### Commands on another machine

```sh
sofya --host studio ls
sofya --host studio new-window -dP 'just test'
sofya --host studio wait-window -t %17
```

They print and exit as they would here. 127 means that there's no Sofya there. 255 is `ssh`'s: the network failed, and nobody knows
whether the command ran. Look with `ls` before you repeat it.

If your `~/.ssh/config` shares connections (`ControlMaster`), add `ServerAliveInterval 5` there, or a command waits for as long as the network is
gone. On a Mac, macOS may ask for permissions on the screen of that Mac.

### In a tab of another machine

Drop a file on the tab, or paste one with `Cmd+V`, and Sofya copies it there and types its path. A picture in your clipboard goes as a PNG. In
Claude Code `Ctrl+V` does it too, for a picture. So an agent on another machine sees your screenshot.

What you type meanwhile waits for the file. `Esc` gives up on the file, and what you had typed comes as text and runs nothing.
`Ctrl+C` gives up on both. Folders don't go, nor more than 1 GB at once. The files stay in
`~/.local/state/sofya/files` there for a week.

In an `ssh` where you didn't type `sofya`, a file is only its path here.

### What you copy in a tab of another machine

What you select there, and what a program there copies through the terminal (OSC 52) while its tab is the one that shows, is in the
clipboard of the machine where you sit. Of [the splits of a window](#splits), that is the one with the keyboard.
Claude Code's `/copy` does that, and tmux unless its `set-clipboard` is `off`. `pbcopy` and `wl-copy` don't: they use the clipboard of the machine where they run. For a file, at a
prompt there:

```sh
printf '\033]52;c;%s\007' "$(base64 < notes.txt | tr -d '\n')"
```

### A page that another machine has for itself

`Cmd`+click on `http://localhost:5173` in a tab of `studio`, and that page opens in your browser here. There's no `ssh -L` to type. The port
is the same, or another if yours is taken, and it closes with the last tab of that machine. For a machine that you reach through another, put
a `ProxyJump` in `~/.ssh/config` and go by `sofya --host`.

Only the port you click comes along. If the page needs an API on `localhost:3000`, click an address with that port too. If nothing
opens, the tab says why. *Nothing answers there* may also mean that the `ssh` server has `AllowTcpForwarding no`. [What this lets that machine do](permissions.md#pages-of-another-machine).

## What programs see

### Images

`kitten icat`, `timg`, yazi and snacks.nvim show images, by the Kitty protocol. There's no sixel. [What that lets a program
do](permissions.md#images).

A screen keeps up to 320 MB of them, as in Ghostty, and then the oldest go. An animation counts whole, each of its pictures with four
bytes for every pixel: one that's longer than that plays only its start. `clear` gives the memory back.

### Notifications and progress

A program that rings gets a bell on its tab until you're back. One that notifies (OSC 9 or 777) shows a notification, and a click
goes to its tab. One that reports progress (OSC 9;4) gets a line along the top: blue, red when it failed, yellow when it waits.

### tmux

tmux works in here as in any terminal. If `sofya` isn't found inside it, that tmux began outside Sofya: when nothing runs in
it, `tmux kill-server`, and start it here. For images and notifications to get out of it, set `allow-passthrough on`. `timg` needs
`-pk`, and snacks.nvim needs `SNACKS_GHOSTTY=1` when tmux has `extended-keys on`.

### The name

Asked for its name (XTVERSION), Sofya answers `ghostty 1.4.0 (sofya …)`, because the engine is Ghostty's and programs know what that one
can do. `TERM_PROGRAM` is `sofya`.

## When something looks wrong

- **A window says *not answering*.** Its server hangs, and the others go on. What you type gets there once it answers. `Ctrl+B` `&` gives
  up on it.
- **A window lacks something new after an update.** It keeps the server it began with. `sofya respawn-window -t %17` gives it a new shell in the
  same place, and what it showed is gone.
- **`Ctrl+C` does nothing after a program was killed.** `stty sane` fixes it. Sofya cleans up what it can when a program is killed, in
  its own windows. Inside tmux or an `ssh` that's for what runs there.
- **What an editor or an `ssh` showed is gone after it was killed or cut.** The window goes back to what it had before, as when they end
  by themselves, and keeps only their last words, such as `Connection to host closed by remote host.`
- **Sofya says that there are no more files to open.** Nothing ended, and what's missing shows once there's room.
- **`sofya list-windows -a` says `damaged`.** The file of that window makes no sense, and `kill-window` is all there is to do.
  `unread` only means that Sofya couldn't look right now.
- **Your tabs aren't as you left them,** and there's a `~/.local/state/sofya/windows.unread`. The file that says which tabs you had made no
  sense, so Sofya began with what runs, and that's the old file.
- **Splits are each a window now,** and a command with `-t notes:2` says that `panes/splits` can't be read. Nothing
  ended: that file made no sense to this version, as when a later one wrote it. Split a window or drag one beside another, and Sofya begins
  the file again. The old one is `~/.local/state/sofya/panes/splits.unread`. Until then, a command finds each by its number, as in
  `-t %17`.
- **To report a bug,** put what `sofya --version --verbose` prints in the [report](https://github.com/luizomf/sofya-term/issues/new/choose).
  It says which build you have and which the servers that run are, which may be older, and your system, with no path, user or machine name.
- **The panel still lists a machine that's gone.** It does while a tab has it. Go to one of its windows, close the tab with `Cmd+W`, or
  `Ctrl+Cmd+W` if it has splits, also while it's reconnecting, and do the same with its others. What runs there goes on, and `sofya --host` goes there again. Its name stays
  in `~/.local/state/sofya/machines.json`, with those of all the others: to have them off the disk, quit Sofya and delete it.

## What Sofya keeps

On disk, in `~/.local/state/sofya`, where only your user can enter: the name and folder of each window, the command it began with, its exit code for
a day, the id of its conversation with an agent, and which tabs you had. **What you type at a prompt and what programs print is only in memory,**
passwords included, and is gone when the shell ends. A password in a command that you give to `sofya -e`, `new-window` or `new-session` is
written down with it. Give it as `new-window -e NAME=VALUE` instead, which isn't. Your shell's history is your shell's.

A tab closed at its empty prompt leaves nothing behind but its folder, for `Shift+Cmd+T`. [Permissions](permissions.md#what-stays-on-the-disk) has the
rest.
