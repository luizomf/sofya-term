# Using Sofya

- [Starting it](#starting-it) from a terminal, with a command or a session of its own
- [Sessions and windows](#sessions-and-windows): open, sleep and end them, and what quitting does
- [Scripts and agents](#scripts-and-agents): run something in another window, and know when it's done and how it went
- [The panel](#the-panel): find any window by some letters of its name, and go there
- [Keys and mouse](#keys-and-mouse)
- [Tabs and the title bar](#tabs-and-the-title-bar)
- [Search](#search)
- [Paste and drop](#paste-and-drop)
- [Links](#links)
- [Claude Code, where you left it](#claude-code-where-you-left-it) after a sleep, a crash or a restart
- [When an agent needs you](#when-an-agent-needs-you), or ended its turn, in a window that you aren't looking at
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
session at the right, all in the letters of the terminal: with `docs` there, the second one is `docs:2` for every
command. A window without a name says what runs in it. Without the second window, or with an empty name in the place of
the one you gave, it's only a terminal again.
Until then `sofya ls` calls it by its folder, `docs-2` if there's a `docs`, since a command has to call it something,
and it takes another when you want that one for a session: for `sofya has-session` there's no session called so yet. A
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
| go back to the session where you were before, in whichever tab or machine | Control B `L` | `sofya attach`, to the last you were in, and to a tab that is only a terminal if there is no other |
| leave a session, for the terminal that this tab was | Control B `d` | |
| move a window along the row | Control B `<` and `>`, or drag it | `sofya swap-window -s 4 -t 2` |
| name a window, the session | Control B `,` and `$` | `sofya rename-window`, `rename-session` |
| put a window to sleep, and wake it by going there | Control B `x` | `sofya sleep-window` |
| have another shell in the same window | | `sofya respawn-window` |
| end a window for good | `exit`, Control B `&` or Shift Command W | `sofya kill-window` |
| close a tab, or a window of the app and its tabs | Command W, Option Command W | |
| bring back the last that was closed | Shift Command T | `sofya attach -t notes` |
| quit | Command Q | |

There are no splits yet, which in tmux are Control B `%` and `"`: Command N opens another window of the app, to put
beside this one.

Closing a tab ends nothing that runs: its windows go on, out of sight, and the panel has them. Only a tab that is still
just a terminal, with its shell at the prompt, ends with it, and leaves no window behind; Shift Command T brings it back
with a new shell in the same folder. The same happens to the terminal that a tab was before it showed a session, once the
tab is closed, and not before. Something in the background keeps it too, whoever runs it (`sudo`), and so does a shell that is
busy with a loop or a `read` of its own, one that an `exec zsh` began, one where [a command](#scripts-and-agents) typed something or waited, and
one with a line that it has yet to read. If Sofya can't tell what a shell is doing, it goes on. A tab that is closed in its first 3 seconds
ends once its shell gets to the prompt in that time, since nobody can tell what it runs first from what you typed: a command typed
there that ends by then goes with the tab, and what it printed too. Sleeping ends the shell and keeps the window in its place, with
its name and folder, and going there opens a new shell, with the line that [brings Claude Code back](#claude-code-where-you-left-it)
if you were talking with it. Ending takes the window off the list, and nothing brings
it back. The last two ask first if something runs, but not when they're typed as commands.

`sofya new` and `sofya attach` change the tab where you type them, and the session that was there goes on without one. A
session that has a tab is shown there. Only Command T adds one, and so does a command from elsewhere: another
terminal, a tmux, a script.

What you type stays where you are. A window that takes its time to come, from [another machine](#other-machines) or from a script, comes to the
front only if you still wait for it: you typed nothing since, and are in the tab where you asked for it. If you went on with something else, it
takes its place among the tabs with a 🔔, and shows when you go there. One that you wanted in a window of its own is a tab then too. If it
never comes, a notification says why. While Sofya asks you something, such as whether to quit, nothing that comes takes the keyboard from the question.

Control B `d` leaves the session for the prompt where you typed that, however many sessions the tab went through since. A
tab that never was a terminal, or whose terminal ended, gets a new one in the same folder. The session goes on, and when the shell
at that prompt ends it doesn't come back by itself: the tab closes, as after a tmux that you left. A terminal of another machine that you never named
goes on there too, and the panel has it.

`sofya attach -t %17` shows a tab that is only a terminal in another, and gives it no name: it goes on being one.

A window that you put to sleep takes you to the last one you were in that is awake, whatever its session, tab or
machine. If there's none, it takes you to one of this machine where you never were, such as those of `new-window -d`, and
of this session first. With nothing awake you stay. When the last window of a session ends, its tab goes back to the last
one of the same machine that no other tab shows. One that never had another session closes instead, unless it's the only tab.
You go to the last one that is awake then too, if a tab of this window of the app has it, and so you do when you close a tab.
For the windows of [another machine](#other-machines) that's where you were in this app: what you did there from somewhere else only
picks the window to begin with when you go to that machine.

Going to a session by its name shows the last window you were in that is awake, and `L` goes to the last of any other
session. One that you put to sleep wakes when you go to that window, or when there's no other to go to.

In the row, a yellow dot is before the name of a window whose [agent needs you](#when-an-agent-needs-you), 🔔 before one that rang or whose
agent answered, and ✚ after one that printed something since you were there. A dim one sleeps.

*Not answering*, over a window, says that the server that keeps its shell hangs. Nothing else waits for it: the other windows
and tabs go on. What you type there gets to the shell once it answers, or goes nowhere if the window is only to show then,
which it does by itself. Control B `&` gives up on it, as it ends any other.

With tmux, mosh, screen or zellij in front, Control B goes to that program. With ssh it goes to the other side while
something there has the whole screen, as a tmux does, and an editor too; at a prompt it's for the windows here. For any
other program, and for a tmux at the other side that was told not to take the whole screen, press it twice to send one.

Quitting puts every window to sleep, and asks first if something runs or a session has no tab; Enter there leaves them
all running. The tabs that are only terminals come back too, and so does the one that Control B `d` goes back to. One whose tab
was closed while something ran in it, and that only waits by now, ends without a question, unless you leave the others running.
Turning the Mac off or logging out does it without asking. The next time that you open Sofya, the tabs are
where they were, and each window opens a new shell when you go there. One that began with `sofya -e` runs its command again.

The commands work with the app closed too, and `sofya --help` has their options; `sofya swap-window --help` says those of that one. The beginning of one is enough when no
other has it: `sofya a -t notes`. One that ends a shell wants `-t` then, since `sl` is a slip away from `ls`. `-t` takes
a session, `session:2`, `session:name` or the number that `list-windows` shows (`%17`), always exact, and only `2` for a
window of the session where you type, where a session called `2` is `2:`; without it, it's the window where you type.
`swap-window` takes `+1` and `-1` too, and leaves you in the window where you are, `-d` or not. `new-window -d` opens
one without showing it: with no command it sleeps, and a command there gets few variables, none of them from your shell.
A program that opens one from a window here, with no terminal to type in, shows none either: your next keys would go there.

`sofya respawn-window` ends the shell of a window and begins another there: the window keeps its number, its name, its folder and its
tab. A shell that no longer does what it should is one reason, and a new version of Sofya is the other: what keeps a shell and its
screen is a program that began with it, so a window that was open when you updated goes on with the old one until then. It refuses when
something runs there, in the background too, and `-k` ends that. What the window showed is gone, what scrolled away with it, and a line that you typed and didn't send.

With its last window closed the app stays in the Dock. A click there is the same as opening it, or the new build
if the app was replaced meanwhile. The keys that open a tab or a window of the app work there too. Started by hand from a
terminal, it leaves with its last window.

Hundreds of windows may be awake at once. Each takes a few of the files that a program may have open, so Sofya asks the system for up to
10240, and what runs in a window has as many as it would have in any other terminal: `ulimit -n` says how many.

When there are no more files that Sofya may open, or no more memory, a line over the terminal says so, and what can't be shown yet shows as
soon as it can. Nothing ends or closes for that. `sofya list-windows -a` says `unread` of a window that it can't look at now, which may be as good
as ever, and `damaged` of one whose file makes no sense: all there is to do with that one is `kill-window`.

A command that fails keeps its window open, with what it said: Enter runs it again, and Control D ends
the window. An ssh from before the network was up is one Enter away.

## Scripts and agents

A script, or an agent such as Claude Code, can work in another window: type there, wait until that's done, and read what
came out. Nothing comes to the front, and you can go and look at any time.

```sh
pane=$(sofya new-window -dP -F '#{pane_id}')     # %17
sofya type -t $pane --enter 'just test'          # waits, and prints: ended 1
sofya capture-pane -t $pane --output             # what that printed
sofya type -t $pane --enter --no-wait 'npm start'
sofya wait-window -t $pane --text 'Listening' --timeout 60
sofya send-keys -t $pane C-c
sofya kill-window -t $pane                       # or it stays, with its shell
```

`new-window` adds a window to the session where you type it, or to the one that `-t` names. On a machine where `sofya ls`
shows nothing yet, begin with `sofya new-session`, which takes the same `-dP -F` and a command too.

An agent that knows tmux needs only this in its instructions, `CLAUDE.md` or `AGENTS.md`:

> In Sofya (`$SOFYA_PANE` is set), `sofya` does what `tmux` does: `sofya --help`.

`%17` is safe to keep: no other window ever gets that number, while `notes:2` is another one when the row changes. A window that
was opened with `-d`, or where one of these commands typed or waited, stays in the list until its shell ends or somebody ends
it, even if it was in a tab that is closed: `sofya kill-window -t $pane` when there is nothing more to do with it.

**Waiting** ends when the other window stops, and prints how:

| | |
| --- | --- |
| `ended 1` | the command ended with this code |
| `idle` | nothing runs, and nothing was asked of it |
| `done` | an agent there finished its turn, and what it left in the background |
| `blocked permission approve …` | a program there asks something: a permission, a question, or for you to sign in |
| `error …` | a program there says that it failed |
| `found` | what `--text` waited for |

`sofya` itself leaves with 0 for any of these: `ended 1` is a wait that went well. It leaves with 1 when it couldn't do it, when
the window stopped without the `--text`, and when it can't be sure that this is the answer: somebody else gave the window
something to do meanwhile, even an answer to the command that runs, or the shell ran nothing of what was typed, as when a quote
is never closed (`send-keys C-c` lets go of that line, and nothing else is typed there before). It leaves with 2 for a
wrong usage, 3 when somebody was typing there or in a menu, and 124 when the `--timeout` is over, or when the program there didn't read
all of what was typed in a minute. Without a `--timeout` it waits for as long as the work takes.

None of this is a guess. zsh says when each command begins and ends, with its code, since
[Sofya asks it to](permissions.md#a-file-for-zsh), and fish does it by itself. A window that began with a command of
its own, as `new-window -d 'just test'`, ends with it, and even when it's gone `wait-window -t %17` says how, for a day. An
agent says how it is with OSC 7501, as Claude Code does. bash, which is what most servers have, says it too, from
its version 4.4 on, with this at the end of its `~/.bashrc`:

```sh
PS0='\e]133;C\a'
PS1='\[\e]133;D;$?\a\e]133;A\a\]'$PS1'\[\e]133;B\a\]'
```

For a program that says nothing, such as bash without that, Python or an
ssh, `type --enter` types nothing and says so, and there's `--text`, for something that it will print, and
`--no-wait`.

- `--text` looks only at what came after the last Enter. Where what's typed takes a while to show up, as in an ssh, that may be
  the line itself: with `--text ready 'make && echo ready'` it would find that one. Wait for something else, or write `rea''dy`.
- `type --enter` doesn't type while a command runs, which would get it: `wait-window` first.
- An agent that leaves a server running in the background never says that it's done. A `--timeout` is the way out.
- An `exec zsh` starts one that marks nothing, and the window is silent from then on. Opening another is the way back.
- `sofya capture-pane -S - > FILE` saves all that a window has, on its screen and in what scrolled away. `-e` keeps the colors, and `-J`
  has each line whole.
- Typed in the window that it's about, `sofya capture-pane --output` gives what the command before it printed.
- What `--output` gives has each line whole, however narrow the window. When its beginning is lost, since a window keeps the last
  30,000 lines, it says so in its errors. It ends with a `%` when the command printed no line break at its end: that's zsh's.

**Nobody's line is mixed with yours.** While you have a line begun in a window, what a command would type there waits until you
send it or let go of it with Control C or Control U. In a terminal it says so after half a second, and Control C there gives up, with nothing typed.
After 10 seconds it gives up by itself, with 3: a `--timeout` is for the work, and only makes this shorter. Texts from many at once arrive whole, one
after the other. In a program that reads each key by itself, such as `less`, Sofya can't tell a line begun from a key pressed,
and there it lasts until the program leaves. `--anyway` waits for nobody. An Enter by itself, as in `send-keys Enter`, doesn't wait: where it would send a line that you
began in a shell, or your draft in Claude Code, nothing is typed and it leaves with 3. It answers a menu or a question as ever.

So an agent that works while you sleep never hangs on a line that you left, and what it hears says how to go on without losing it. In a shell that's
in another window (`new-window`). In Claude Code it's `sofya send-keys -t %17 C-s`, which sets your draft aside: the agent's message goes,
and your draft is back in the box.

Sofya doesn't look at what the keys did: at a prompt any of them begins a line, an Escape too, and one that you erased is still
there. An Escape in a program, as to stop an agent, begins nothing, and an Enter after a `\` in one, or a Control J in an agent, only
breaks the line, which is still yours.

**In Claude Code what counts is its input box,** as it shows, and not the keys. A draft holds what a command would type until it's
sent or erased, however you broke its lines or completed it, and so does one that came back, by an
Escape or after you set it aside with Control S. The text goes in when the
box is empty and nobody pressed a key for a second. While something else has the place of the box, such as the menu of `/model`, or
you're in the view of a subagent, `type` waits too, and `send-keys` is how a command answers it. What a command left in the box,
with no Enter, is for the next one to go on with. If a new version draws its box in another way, Sofya goes by the keys there, as
in any other program.

`type` pastes, so a text of many lines is one thing for a program that can tell (bracketed paste), and runs line by line in
one that can't. Without words it takes its input: `sofya type -t %17 < notes.txt`. `send-keys` presses keys, by tmux's names.
A text goes as it is or not at all: `type` takes no control characters, which are keys for `send-keys`, and the line breaks of
Windows become plain ones. In zsh a `!` is only that, though typed by hand it brings back an older command: Sofya begins such
a line with `!"`, which is how zsh is told so, and which it takes away. That needs a prompt that waits:
what's typed ahead, while something runs, goes as it is, as it may be for that. `send-keys` presses what you say, `!` included.
`type` won't give an Enter to a program that asks something, since that would be an answer: look first, and answer with
`send-keys`. A window that sleeps wakes when something is typed there.

What's typed for a shell goes to its history like anything else, and to yours if your shells share one. A space before the
command keeps it out, if yours has `HIST_IGNORE_SPACE`.

`display-message -p -t %17 '#{pane_status}'` prints how the window is now, `working` or one of the above, and `-F` does the same in
the commands that list and open. The names are tmux's: `session_name`, `session_windows`, `session_attached`, `window_id`,
`window_index`, `window_name`, `window_active`, `window_activity`, `pane_id`, `pane_index`, `pane_active`, `pane_pid`, `pane_tty`, `pane_current_command`,
`pane_current_path`, `pane_title`, and two of ours, `pane_status` and `window_asleep`. A window that nobody named has the name of
what runs there, which changes: `-t` takes its `%17`. `pane_tty` tells in which window a
process is: it's what `ps -o tty=` says of it, after `/dev/`. The short `#S`, `#I`, `#W`, `#T`, `#D` and `#P` work too, and conditions don't.

`window_activity` is when something was last printed there, in seconds since 1970, so `$(($(date +%s) - $(sofya display -p -t %17 '#{window_activity}')))`
says for how long a worker has been silent. It's only to look at: silence may be a pause, and no wait goes by it. It's empty for a window that
sleeps, and for one from before Sofya had it.

A window opened by a Sofya from before these commands doesn't know them until it has another shell: `sofya respawn-window -t %17`. What all of this lets a
program do is in [Permissions](permissions.md#typing-in-other-windows).

## Other machines

Go there as you always do, and type `sofya`:

```sh
ssh studio
sofya
```

The tab goes on with that machine, as if you sat at it, and what you run there stays when the network goes, when you quit, and when your
laptop sleeps.

**If it's a Linux machine that has no Sofya**, the app asks whether to put it there. It says which machine that is, who you are
there and what goes where, and with a yes you're in, some seconds later. A small server is enough: it takes no desktop, no root and
no package, and nothing runs there before you open a window. What goes there are two programs, in `~/.local/bin`, 5 MB in all, for x86-64
or ARM. They came with the app, and a newer app brings newer ones once it goes there, without asking again. What runs keeps the one that
it began with. [What that yes means](permissions.md#sofya-on-another-machine).

- If you went on with something else before the app could ask, it doesn't: a notification says that there's no Sofya there, and you go there again
  for the question. It may still come just as you type, so Enter is a no, as Escape is, and no key is a yes: that takes a click. On Linux keys go from
  one button to the next, so there you write `install` in the box, and whatever else is in it is a no.
- It comes when you typed `sofya` alone in an ssh of a tab of here, letter by letter, and the shell there knows of none. A paste or a line of the
  history doesn't count, as [below](#where-you-typed-it).
- The app goes there by itself, by the same ssh, to look and to put it there. That takes a key, as nobody would see a question for a password. Where
  ssh wants a password, `sofya --host studio install` puts it there with no question from the app, and asks for the password in your terminal. It's also what a
  script takes.
- The app goes where your ssh goes, as the user of that ssh. At the prompt of a container there, of another user (`su`, `sudo -i`) or one ssh further
  it says so, asks nothing, and the tab stays. It goes by a prompt such as `me@studio:~$`. One with no user and machine can't tell, so read who and
  where the question says.
- After your yes the window says that Sofya is on its way. If it doesn't get there, the window says why until you type, and the tab stays in its ssh.
  If you're somewhere else by then, a notification says it too.
- If you close the tab after your yes, Sofya still goes there, and no window opens for it.
- To take it out again, end its windows first, as with `sofya kill-session -t NAME`. Then, there:
  `rm -rf ~/.local/bin/sofya ~/.local/bin/sofya-server ~/.local/share/sofya ~/.local/state/sofya`
- One that came another way, as with a package, or that somebody changed, stays as it is: update it as you installed it. On a Mac it's the app that
  has to be there.
- What you left there is in `sofya --host studio ls`, typed here, or in `sofya ls`, typed there. As root on some systems, such as Debian and Alpine, or in
  a shell that was open before, such as that of the ssh where you said yes, `~/.local/bin` isn't in the `PATH`. There `sofya` alone, or `sofya a`, takes
  you back all the same, since the app finds it. Any other line ends at the shell's own "command not found", and does nothing: write `~/.local/bin/sofya ls`.

`--host` runs a command on another machine, which has its own sessions:

```sh
sofya --host studio ls
sofya --host studio new-window -dP 'just test'        # goes on there when this ssh ends
sofya --host studio type -t %17 < notes.txt
sofya --host studio wait-window -t %17                # Control C gives it up there too
```

It goes by the `ssh` that you have, with the names, the keys and the rest of your `~/.ssh/config`, and opens no port, unless you
[click on a page of that machine](#a-page-that-another-machine-has-for-itself). What
you type arrives as you typed it, quotes and line breaks included, and it prints and leaves there as it would here. 127
says that there's no `sofya` on that machine, and `sofya --host studio install` puts it there. 255 is ssh's own code, for when it doesn't get there or the network is gone for 15
seconds: nobody knows then whether the command ran, and trying again may do it twice. Look first, with `ls` or `capture-pane`.

Alone, `sofya --host studio` opens a tab that shows that machine: the window where you were last there, or a new one. From
then on that tab is of that machine, as if you sat at it. Its new windows and the tabs that you open from it begin there, in the
same folder, and get what you type before that machine answers. If that takes a moment, the tab where you are says that a new window is on
its way. Go to another tab, or click, and what you type from then on is for what you see. What you had typed for the new one still gets there, and
runs if the window comes within 10 seconds. After that it waits at the prompt without its Enter, and a notification says so: you may have given up on
it. If the window never comes, what you typed for it is gone, and that is said too. Names and everything else work as they do here, and it says at the end which machine it is: `garden · studio`. It's still of
that machine when you open the app again. What runs there goes on when you quit: only the tab was here.

With `ssh studio`, and `sofya` typed at that prompt, the tab goes on with that machine, by the way that this ssh took, options and
all, and a new window begins in the folder where you typed it. `Control B`, `d` brings you back to the prompt of the ssh, which was
out of sight and in no list meanwhile. It ends with its ssh, or with the tab. From a tab of `studio` an `ssh` to a third machine does the
same, one step further, and one back to where you are makes the tab one of here again. In an ssh, `sofya attach -t NAME` and
`sofya new -s NAME` say which session you want there. In another terminal it tells you to use `--host`.

<a id="where-you-typed-it"></a>The first time that a tab goes to a machine this way, type `sofya` out, at the keyboard: Sofya goes by the keys that you pressed, since that machine
could print the same by itself. If it came from the history, a completion, an alias or a paste, `sofya` says so after 3 seconds, and goes on once you
type it there and press Enter. So it does when the line began with a key that a program took by itself, as the `q` that leaves a pager, or
after an Escape. Any of those does it from then on, by the same ssh, and `sofya --host` always does.
[Why](permissions.md#a-tab-of-another-machine).

A machine that already has tabs here by a name of its own keeps that way. Type `sofya` in an ssh that got to it through another machine, and
the tab goes on with it by its own name, typed out each time. If there's no way to it from here but through the other, give it a name in
`~/.ssh/config` with a `ProxyJump`, and go by `sofya --host` and that name.

When the network goes, the tab keeps what it showed, dimmed, and says that it's reconnecting. What you type meanwhile is lost, and it
comes back by itself, with everything still running there. A tab that you go to while its machine doesn't answer says that it's waiting for that
machine, and what you type there may be lost too.

When that machine restarts the tab waits too, however it went there. A restart ends what runs, so once the machine is back the window is
asleep: Enter begins a shell in the same folder, with the line that brings Claude Code back if you were talking with it. Sofya can't tell the first moment of
that from a shell that ends by itself, so after something like `make; exit` a tab closes 3 seconds later. After `exit` or Control D it closes at once.

- It takes a key, as nobody would see a question for a password. What `ssh` says when it can't get in is what `sofya` says.
- A machine that refuses the key, or that is another one by now, is asked again after 5 minutes and then less often, up to an hour: one that
  counts refused logins would ban your address. The tab says what `ssh` said, and Enter there asks at once.
- One connection serves all the tabs of a machine, and ends when the last of them is closed.
- A tab that is closed while there's no way to its machine ends there once there's one again, if that's within ten minutes
  of the last tab of that machine and Sofya is still open. After that its shell stays there, and `sofya --host` finds it.
- Shift Command T keeps a tab that can't come back, as its machine is away, and says why. Pressed again right then it brings the one
  that was closed before it, and from ten seconds later on it tries that one again.
- A window may have a tab in the app of each of two Macs. Whoever goes there has it, and Enter brings it back to the other. A terminal
  that nobody named ends when the last of these tabs is closed.
- `sofya --host` with a name of the machine where you are does nothing, whichever name that is.
- A name that led to one machine and now leads to another that Sofya knows gets you to that other one by the name that it had, and says so
  if there's no way by that one. To have Sofya forget the machines, quit it and delete `machines.json` in `~/.local/state/sofya`: their
  tabs go, and what runs there stays.

There it has to be in the `PATH` that an ssh has, in `~/.local/bin` or, on a Mac, in an app in one of the Applications folders. Nobody
sees that screen from here, so a window that `--host` and a command open there doesn't come to the front, and `attach` says so instead.

- If your `~/.ssh/config` shares connections (`ControlMaster`), put `ServerAliveInterval 5` there too: a connection that was already
  open goes by its own settings, and without that one a command waits for as long as the network is gone.
- A text that is typed there from a file goes whole or not at all, if the network drops on the way.
- On a Mac the shell belongs to whoever is logged in on its screen, as in one that the app opens, and so finds the keychain
  open. If nobody is, it begins all the same, and the keychain stays closed to it until the window sleeps and wakes. The same goes for
  a `sofya` that is in no app, as one that you built, in Desktop, Documents or Downloads: macOS may ask on that screen whether it can be
  there, and the window begins 2 seconds later without the answer.
- The first time that a program there wants your Documents, for instance, macOS asks on the screen of that Mac.
- On a Linux where `KillUserProcesses=yes` (see `logind.conf`), logging out ends every window that began by ssh. Few come that way.
  With `loginctl enable-linger` they [stay](linux.md#install).

## The panel

Command P opens it at the right, over the terminal. Type some letters of a session or of a window, and Enter goes
there: for a session called `garden`, `gar`, or `gar2` for its second window, or `gar notes` for the one with that name.
The letters have to be in that order, with anything between them, and words in any order. With nothing typed, Enter goes
back to the window where you were before. The name of a session alone goes to the window of it that you used last and
that is awake, other than the one where you are.

The windows of each machine that has a tab are in it too, as `garden:1 · studio`: letters of the machine's name find them, and going to one goes to
the tab of that machine. A notification calls them the same, and a command takes the two parts apart: `sofya --host studio capture-pane -t garden:1`. While there's no way there they're dim, as they were the last time, and nothing waits for them.

An `ssh` window is found by the host where it goes too. A window that isn't found by those is found by its folder, by
the last part of it: `docs` finds a window that is in `~/work/docs`, and shows the folder where its title goes. There
the letters have nothing between them, and those found this way come last among the windows. Other titles are only to
read: a search doesn't look at them. A path that doesn't fit loses its start, not its end.

| | |
| --- | --- |
| Command P, or Control B and then `s`, `w` or Control L | open it |
| the same again, Escape (which clears a search that found nothing first), Control C, G or `[`, or a click outside | close it |
| Enter, or a click | go there, in this tab, or in the one that already has that session |
| Command Enter, when nothing was found | begin a session with that name |
| Command Enter, Command click | go there in a new tab |
| Tab, Shift Tab | to the next window as the list reads, along a row and then down, and round; back the other way |
| ↑ ↓, Control P and N, or K and J | to the row above, below |
| ← → | along the windows of a line, below, with nothing typed |
| Control U, Control W | delete what was typed, or a word of it |
| Shift Command S (as in sidebar), or Shift Command P | open it pinned, so that it stays beside the terminal, or pin it if it's open; again closes it |

With nothing typed, on top are the windows that are awake, one in each row, the one that you used last first: its
session and number, its name and its title, each in a column of its own. Below a line is what sleeps, by session and by
name, with the windows of each side by side. A session with windows of both kinds is in both places, and no window is in
the list twice. A search shows a row for each window that it finds.

A tab that is only a terminal is there by what runs in it, with its folder. Blue is the window where you are. The marks
are in a column at the left: 🔔 a window that rang, ✚ one that printed something since you were there, and `Z` what
sleeps. Those of [an agent](#when-an-agent-needs-you) that you gave something to are ● it needs you, ✓ it answered and you
haven't been there since, and … it works. A window has one mark, that of what you have most to do about. Below the line it's said once, before the name of the session; a click on it goes to the window there that you
used last. Looking wakes nothing, and only the window where you go wakes.

A search also finds folders: the Git repositories that are beside the folders of your sessions and have no session yet.
Enter there begins one. They come after every window that was found.

Pinned beside the terminal, the panel is as high as the window, and the terminal has a border as the panel does, with the tabs over it
and the windows of its session under it. The lighter border, or the darker one in a light theme, is around the one that has the keyboard,
and while another app has it neither is lit. Alone in its window the terminal has no border and fills it.

There's less room there, and it says what goes on:

- Each window that is awake has two lines. The first is its session and number, the machine if it's another one, and its name, after a
  picture of what runs there: that of Claude Code, or `>_` for anything else. The second is what [an agent](#when-an-agent-needs-you) asks or does, in its own
  words, or else the title of the window, or its folder.
- At the end of the first is how long it's been so: since it asked, answered, or began what you gave it. Yellow is one that needs you, and those are on top
  when you open the panel or search in it.
- What sleeps is behind a line at the bottom that says how many they are. A click on it shows them, or End and Enter, and the same again puts them away. A
  search goes through them all, open or not.

A window whose shell began before Sofya knew of this has neither those words nor the time while an agent works, until it sleeps and wakes, and another machine
needs a Sofya that knows of it too.

When a search finds nothing, the panel says on which machines it looked, and Command Enter begins a session with that name: in this tab, in the folder of the
window where you are and on its machine. A click on that line does the same, and Escape clears the search. Enter alone begins nothing, since the name may be a typo.

Pinned or not, the panel that you open has the keyboard: no key that you press there reaches the shell. Enter, Escape and a click on the terminal give the keyboard back, and a pinned panel stays there: Command P
searches in it again, and Shift Command S closes it. Its rows stay where they are while you work, one that begins or wakes goes after them, and they get in order again when
you search. In a window that's too narrow for both, it only shows while you search, and either key brings it back. It's still
there the next time that you open Sofya, with the keyboard in the terminal.

## Keys and mouse

These are the keys of a Mac. [On Linux](linux.md#keys) Control and Shift stand for Command. `sofya list-keys` prints those of the app and
those after Control B, as they are on the machine where you type it; so says the window too, when a key after Control B does nothing.

| | |
| --- | --- |
| Command C, Command V | copy, paste |
| Shift Command C | copy [what the last command printed](#what-the-last-command-printed) |
| Command A | select everything, with what scrolled away, or what you typed in a search or a name |
| Command K | empty the screen, and forget what scrolled away |
| Command F | look for something, on the screen and in what scrolled away |
| Enter or Command G, Shift Enter or Shift Command G | to the match above, to the one below |
| Command P, Shift Command S | [the panel](#the-panel): open or close it, the same with it pinned |
| Command J | to the next window [that needs you](#when-an-agent-needs-you), or that answered |
| Command E | look for what's selected |
| Escape, Shift Command F | close the search; a click on the terminal leaves it open and types there again, and then only the second closes it |
| Command Home, Command End | to the beginning of what scrolled away, back to the end |
| Command Page Up, Command Page Down | a page at a time |
| Command ↑ ↓ | to where a command began, in zsh and in any shell that marks it (OSC 133) |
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
| Command click | open the address under the mouse, `localhost` being [the machine of the tab](#a-page-that-another-machine-has-for-itself); a file is only shown in its folder |
| Shift | select in a program that has the mouse |
| click on a tab or on a window in its row, or drag it | show it, move it along the row |
| Shift click | bring the nearer end of what is selected here; the other stays |
| Option, dragging | select a block |
| Shift ← → ↑ ↓, Page Up, Page Down, Home, End | move the end of what is selected |

The mouse selects, or goes to the program that asks for it, and the wheel goes through what scrolled away. Away from the end
there's a short blue mark at the right edge, which also tells how far you are: what comes next shows below, out of sight. It covers no
letter, takes no click, and goes when you're at the end again, by any key that types or by Command End. A window from before Sofya had it
shows none until it sleeps and wakes.
The Option key on the left is Alt for programs.

A key with Command that does nothing here goes to the program, if it speaks the Kitty keyboard protocol
as Neovim does. Not through tmux, which would make an Alt of it, and spoil the line at a prompt. Command P,
Shift Command P and Shift Command S never get there: they're the panel's.

### What the last command printed

Shift Command C copies all of it, with nothing selected and however far it scrolled away, and the window says for a moment how many
lines that is. While the command still runs it's what it printed so far. The clipboard stays as it was when there's nothing to copy, and
the window says why: the command printed nothing, a program has the whole screen, or nothing marks where a command begins, as in
bash and in an ssh. zsh and fish do. `sofya capture-pane --output` prints the same, for a file or another program.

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
run at once: Sofya shows it and asks first. If you typed something else before it could ask, as on a slow way to another machine, it
pastes nothing, and a notification says so. Most shells and editors do tell (bracketed paste), and there it waits for you. **Inside tmux the question never comes**, in Sofya or any other terminal:
tmux says that it tells pastes apart, and then types them into whatever is in the pane. Read what
you paste into `sh` or an old ssh there.

A program can write to the clipboard (OSC 52), as tmux does, and never read it. In a tab of another machine
that's [the clipboard of the one where you sit](#what-you-copy-in-a-tab-of-another-machine).

### In a tab of another machine

Paste a screenshot, or drop a file, as you would here. In [a tab of another machine](#other-machines) the file goes there
first, by the ssh that the tab has, and what's typed is its path over there. So an agent that takes a picture by its path, as
Claude Code does, gets the one that you see.

- `Command V` and a drop send any file, and `Command V` also the picture that you copied, as a PNG. That works in whatever runs there: at a
  prompt you get the path.
- `Control V` in Claude Code sends a picture, or the pictures that you copied in the Finder. By itself it would look in the clipboard of
  the other machine. With anything else in yours, in any other program and in the editor that Claude Code opens with `Control G`, the key goes there
  as always. If it does so where you wanted the picture, as in a tmux over there, `Command V` works.
- What you type before the file is there waits for it, so a line never goes without its picture. When it takes long, the
  tab says how much has gone. Escape gives up on it at any moment, and so does the tab after 15 seconds in which nothing moves. What you typed then
  comes all the same, and runs nothing: from the first Enter on it's pasted as text, for you to look at. Arrows and the like, after that Enter, are left out. In a
  program that can't tell a paste from typing, Sofya asks before it pastes those lines.
- `Control C` gives up on it too, and on what you typed after it, as in any terminal, and then does there what it always does.
- If the network drops on the way, the tab says that the file didn't go, and what you had typed before waits for the way to be there again. It's
  only lost if the window there ended meanwhile, which the tab says, or if you close the tab. What you type while the tab says that it's reconnecting is lost, as always.
- Of several files that go together, all are pasted or none is. When something goes wrong at the second, the first is already there, and stays
  for its week.
- What goes at once has at most 1 GB, and leaves a twentieth of the disk there free, or 5 GB of a large one. A folder stays here, and so does all that was
  dropped with it.
- The files are in `~/.local/state/sofya/files` on that machine, where only you can enter, each by its own name in a folder of its own. They go
  after a week, when a tab next comes there, unless you changed one or put something beside it: then all that is in that folder stays.
- That machine needs a Sofya that knows how to take them. With an older one the tab says so, and nothing is pasted. The windows that
  you had open there are fine as they are.

An `ssh` that you typed in a tab of here is none of this: there a file is still its path on this machine. Type `sofya` at its prompt first.

### What you copy in a tab of another machine

It's in the clipboard of the machine where you sit, ready for Command V: what you select there, with Command C, and what a program
there copies by the terminal (OSC 52) while its tab is the one that shows. Claude Code does that by itself, both for what you select in it and for
`/copy`. So does tmux with what you copy in it, unless `set-clipboard` is `off`; for what a program inside of tmux copies it has to be `on`.

A command that copies, such as `pbcopy` or `wl-copy`, has the clipboard of the machine where it runs, as in any ssh. So does an agent
that copies something with one. To have that here:

- Ask the agent for the text in its answer, and copy it from there.
- At a prompt, `printf '\033]52;c;%s\007' "$(base64 < notes.txt | tr -d '\n')"` gives the terminal a file.
- Neovim copies with such a command if it finds one, unless it's [told to use OSC 52](https://neovim.io/doc/user/provider.html#clipboard-osc52).
  That's right in the tabs of here too. Tell it so only for copying: no program hears from Sofya what's in the clipboard.

## Links

With Command down, a link shows where it goes, and a click opens it. Links whose text isn't their address
(OSC 8) open too, and so do sites written without `https://`, when they start with `www.` or have a path
(`example.com/page`) and end as few files do: `docs.rs/x` doesn't. Only sites (`http`, `https`), email
addresses (`mailto`) and files open, and a file is only shown in its folder. A link of any other kind does
nothing.

### A page that another machine has for itself

What you work on in [a tab of another machine](#other-machines) often has a page that only that machine sees, as `http://localhost:5173`. Command
click on its address there, and it opens in the browser here. There's nothing to set up, and no `ssh -L` to type: Sofya
brings that port here by the ssh that the tab has.

- `localhost`, `127.0.0.1`, `[::1]` and `0.0.0.0` are that machine, with `http` or `https`, any port, and what comes after it.
- The page has the same port here. If something here has that one, or it's below 1024, it gets another, and the address in the browser says which.
- It ends when the last tab of that machine is closed, when Sofya ends, and when the network drops. Once the tab is back, click again.
- When it can't be, the tab says why, until you type there, and no page of this machine opens in its place. *Nothing answers there* also comes from a
  machine whose ssh server lets no port through (`AllowTcpForwarding no`).
- A machine that you got to by an `ssh` typed in another one can't show its pages here: the ssh from here ends at the first. With `ProxyJump` in your
  `~/.ssh/config`, `sofya --host` goes there directly, and then it can.
- Only the port that you click on comes. A page that asks another one for its data, as `localhost:3000`, finds what's there on this machine: click on an
  address with that port too.
- In an `ssh` that you typed in that tab, `localhost` is still the machine of the tab, and in a tab of here it's this one. Type `sofya` at its prompt first.

What this lets that machine do is in [Permissions](permissions.md#pages-of-another-machine).

## Claude Code, where you left it

A window slept, or the Mac restarted, with a Claude Code in the middle of something. Go to that window and the way back is already at
the prompt:

```
% claude --dangerously-skip-permissions --effort high --resume 1b9d6bcd-bbfd-4b2d-9b5d-ab8dfbbd4bed
```

Enter brings the conversation back. There's nothing to install or to turn on, and nothing runs until that Enter: fifty windows
that wake are fifty lines, not fifty agents.

- **If you want something else, type it.** The first letter, or a paste, takes the line's place. With a space, an arrow or Backspace you
  edit it instead, to add an option for example.
- **It waits for you.** Look and leave, sleep again, restart twice: it's there until you send something else in its place, or let go of
  it with Control C or Control U. If you typed before it came, it comes the next time.
- **What you quit is over.** After `/exit`, Control C or Control D in Claude Code there's no line. One that was killed, or that crashed, has it
  the next time that the window wakes. In bash, which doesn't say how a command ended, that's only if the window sleeps within 3 seconds.
- It's always the last conversation of the window: `/clear` begins another, and an empty one leaves no line. A `claude -p` never does.
- A command that types there, as [an agent does](#scripts-and-agents), isn't held by the line and doesn't mix with it: the line goes away
  first. In a window that a command woke there's none, and it comes the next time that you're the one who wakes it.
- A window from `sofya -e claude` has the line in a shell, where it would have begun a new conversation.
- In [a tab of another machine](#other-machines) it works the same, by the Sofya that is there.
- The tab of a terminal that you never named, closed with the line still there, stays in the panel.

Of the options that you gave, the line has the ones that Sofya knows to hold no secret: `--dangerously-skip-permissions`,
`--allow-dangerously-skip-permissions`, `--permission-mode`, `--model`, `--effort`, `--remote-control` (without its name), `--chrome`, `--no-chrome`,
`--ide` and `--brief`. The others are neither written down nor there. If one of those is missing, such as `--tools`, so is the permission to
do anything without asking, and any `--permission-mode` but `plan`, since what you left out may be what kept that safe.

There's no line, and the shell opens as it always did, when:

- another Claude Code has that conversation open, for longer than the last one takes to leave (10 seconds), or its file is gone, which Claude Code deletes after some weeks;
- it was with a model that isn't Claude, which takes more than the line has;
- another program started Claude Code: a script of yours, or a launcher;
- your shell sets `CLAUDE_CONFIG_DIR` by itself, where Sofya doesn't see it;
- the shell isn't zsh, fish or bash, or another one that edits its line.

Sofya reads which conversation it is in the files that Claude Code keeps in `~/.claude`. Nobody promised that those stay as they are: if
a new version changes them, the lines stop coming, and `claude --resume` is there as always. Other agents have none yet.

A window from before Sofya did this has the line after a sleep or a quit, and not after a crash.

## When an agent needs you

Give something to an agent such as Claude Code, and go do something else. When it has an answer or asks you something, Sofya
calls: macOS shows a notification with a sound, the panel marks the window, and its tab, if it has one, gets a yellow dot, or a 🔔 once it answered. A click on the
notification goes there. It's the same for a window of [another machine](#other-machines) that has a tab here, and for one with no
tab.

An agent is yours once you gave it something with an Enter of your own, in this app. Each Enter is worth two calls at most, for its
first answer and for the end of all that came of it:

| | |
| --- | --- |
| It asks something: a permission, a question, to sign in | calls at once, whatever it was doing |
| It answered, or failed, a minute or more after your last Enter there | calls at once |
| The same, sooner than that | the marks, and it calls when the minute is over, if you haven't been there |
| It answered, and something that it began still runs | the same two, [once it says so](#an-answer-with-work-still-going-on), and again when all of that is done, if you haven't been there since |
| It says something between those two, as when a part of it is done | only the marks |
| It goes on by itself after all that, or a command typed something there, and ends again | only the marks |
| You have that window in front of you | nothing, unless you touch neither the keyboard nor the mouse there for two minutes: then you're somewhere else, and it calls |
| An agent that only commands gave something to, as another agent does with `sofya type` or `sofya new-window` | nothing, not even for a question: it's for whoever typed it |
| A build, or any other program that doesn't say how it is | nothing: it can ring by itself, as in `just test; printf '\a'` |
| You stopped it with Escape | nothing |

With the same window in a tab on two Macs, the one where you typed calls.

Command J goes to the next one that calls, on any machine, with a tab or without one: first those that need you, by how long they've waited, and
then those that answered. Again, and it's the one after that. When there's none, the window says so.

**No sound** comes while a program listens to a microphone, as in a recording or a call, nor on a Mac that nobody touched for half an hour. While
the screen is recorded or shared, by any app, nothing shows but the marks, and when that's over the newest of what came meanwhile does, if you
haven't seen it. After three hours of that it shows, without a sound. This goes for
[what programs notify](#notifications-and-progress) too. Sofya knows of the screen only as
long as macOS tells of it, [which it doesn't promise](permissions.md#who-records-the-screen). On Linux it knows of both [by PipeWire](permissions.md#on-linux), and with no `pw-dump` there it's for the desktop to keep quiet. The rest is for macOS to decide: a Focus, such as Sleep, keeps
Sofya quiet, and System Settings, Notifications has its sound.

### An answer with work still going on

An agent says how it is with OSC 7501. Claude Code does it by itself, but while a subagent or a command that it left in the background still runs
it only says that it works, though it has answered you. It has a hook for the end of each turn, and one line there tells Sofya. In
`~/.claude/settings.json`:

```json
{
  "hooks": {
    "Stop": [{ "hooks": [{ "type": "command", "command": "[ -z \"$SOFYA_PANE\" ] || echo '{\"terminalSequence\":\"\\u001b]777;notify;Claude Code;Answered, and still at work\\u0007\"}'" }] }]
  }
}
```

It says so each time, and Sofya decides whether that's worth a call. A `claude -p` that a script or an agent runs there tells nothing of itself. Any agent can do the same: a bell or a notification (OSC 9 or 777) of one
that works is taken for an answer. Without the hook, Claude Code tells of an answer a minute late when only commands still run, and when subagents do
it calls once they are all done.

Some things to know:

- What an agent notifies after it stopped is otherwise left out: you have heard.
- An agent that you leave in an ssh takes back what it said, as Claude Code does, and from then on it works no more, and a bell there is that
  of any program. One that's killed there says nothing, and seems to work until the ssh ends. So does any that leaves, in a window from
  before Sofya knew of this, until that sleeps and wakes.
- An agent whose window ends in the middle of its work, or whose machine does, calls nobody: most of the time that was you.
- An app that starts, as after an update, goes on as the one before it: it asks each window whether what runs there is yours, and whether you saw how it
  ended. What was already so has its mark, and calls nobody again. It can't tell on which Mac you typed, so with the same window on two of them both call.
- A window whose shell began before Sofya knew of that can't say it, until it sleeps and wakes. There an app that starts takes every question for one
  that's yours, also that of an agent that only commands gave something to, if you ever were in that window. The rest it doesn't know until your next
  Enter there: an agent at work has no mark, and an answer calls when the agent notifies by itself, which Claude Code does a minute after it.
- A window from before Sofya had [commands for scripts](#scripts-and-agents) says nothing until it sleeps and wakes, and another machine needs a
  Sofya that knows of this too.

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

A program that is killed, or an ssh whose link is cut, has no time to put the terminal back as it was. Sofya does it once the
shell is in front again: what you type and click is no longer written in the way that the program had asked for, and if it had the
whole screen, what was there up to the cursor stays above the prompt, with the reason if it gave one. In Ghostty that takes a
`reset`. A program that you only stopped, with Control Z, keeps it all for when it's back, and so does one that still runs behind
another. On another machine by ssh, or inside tmux, it's for what runs there to do. Some things to know:

- If Control C does nothing in the programs after that, `stty sane` puts it right. Your zsh in a window of Sofya needs none of
  it, but one that you start inside another shell may.
- One that was drawing when it was killed may have the prompt in the middle of its last picture.
- A function of your shell that calls `tput smcup` keeps the whole screen until its `tput rmcup`. On a machine with every core
  busy it may lose it when a program that reads keys ends in the middle.
