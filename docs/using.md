# Using Sofya

Every day:

- [Open, close, get back](#open-close-get-back): what happens to a shell when you close a tab, quit or restart
- [Sessions and windows](#sessions-and-windows), as in tmux
- [The panel](#the-panel): find any window by a few letters
- [Search, copy, paste, links](#search-copy-paste-links)
- [Keys and mouse](#keys-and-mouse): all of them, on a Mac and on Linux

With agents:

- [When an agent needs you](#when-an-agent-needs-you), Sofya calls you
- [Claude Code, where you left it](#claude-code-where-you-left-it)
- [Scripts and agents](#scripts-and-agents): work in another window, and know how it went

Further:

- [In any other terminal](#in-any-other-terminal): your windows on a phone, or on somebody else's machine
- [Other machines](#other-machines): their windows, files, clipboard and `localhost`
- [What programs see](#what-programs-see): images, notifications, tmux
- [When something looks wrong](#when-something-looks-wrong)

Five words come up all the time:

- A **window** is one shell with its screen, as in tmux.
- A **session** is a name for windows that belong together.
- A **tab** shows one session at a time.
- An **app window** is what macOS calls a window. It holds the tabs.
- A window **sleeps** when its shell has ended and its name and folder are kept. Going there wakes it, with a new shell.

The keys here are those of a Mac. [The table](#keys-and-mouse) has those of Linux beside them, and [Sofya on Linux](linux.md) what
else is different there. Sofya needs Wayland there, and doesn't run on X11.

## Open, close, get back

| You | What happens to the shell |
| --- | --- |
| close a tab (`Cmd+W`) or an app window (`Option+Cmd+W`) | what runs goes on, out of sight |
| close a tab that sits at an empty prompt | it ends. `Shift+Cmd+T` opens a new one in the same folder |
| put a window to sleep (`Ctrl+B` `x`) | it ends, and the window keeps its name and folder |
| type `exit`, or press `Shift+Cmd+W` or `Ctrl+B` `&` | it ends and leaves the list, for good |
| quit (`Cmd+Q`), with every window in a tab and nothing running | it ends, and every window sleeps |
| quit with something running, or a window without a tab | Sofya asks. Enter leaves all of them running |
| nothing, and the app crashes | it goes on. The shells don't live in the app |
| restart the computer | everything that ran ends. Your tabs and windows come back asleep |

**Closed something by accident?** `Shift+Cmd+T` brings back the last tab or app window that was closed, and pressed again, the
one before. `Cmd+P` lists everything that still runs, with a tab or without one.

**Closing a tab never ends what runs in it.** Only a tab that is a plain shell, waiting at its prompt with nothing in the
background, ends when you close it. Give it a name or a second window and it stays. When Sofya can't tell what a shell is
doing, it keeps it.

**Quitting asks** when something runs, or when there are windows without a tab. Enter leaves everything as it is, idle shells
included. The other button, *Quit and End Them*, puts everything to sleep. The next time your tabs are where they were, and a window
that slept has a new shell in the same folder. A tab from `sofya -e` runs its command again. Logging out or shutting down doesn't ask.

Closing the last app window leaves Sofya in the Dock, and a click there opens it again. On Linux the app ends, and the shells
go on.

From a shell:

```sh
sofya -e ssh somewhere         # a new tab that runs this command
sofya new -s notes             # a session called notes, in this tab
sofya attach -t notes          # go to that session
sofya a                        # to the last one you were in
sofya --help                   # all the commands
sofya list-keys                # all the keys
```

A tab from `sofya -e` starts in the folder where you typed it, with the same variables. If its command fails, the tab stays with
what it said: Enter runs it again, and `Ctrl+D` closes it. After a sleep it runs without those variables, since they aren't written down.

## Sessions and windows

A new tab is only a terminal, with nothing around it. Open a second window in it with `Ctrl+B` `c`, or name it, and it becomes a
session. A row at the bottom then lists its windows, with the session's name at the right.

All of this comes from [tmux](https://github.com/tmux/tmux), names of the commands included. Press `Ctrl+B`, let go, and then the
other key.

| To | Key | Command |
| --- | --- | --- |
| open a window in this session | `Ctrl+B` `c` | `sofya new-window` |
| open a session | `Cmd+T`, in a new tab | `sofya new-session`, in this one |
| go to a window | `Ctrl+B` `1` to `9`, or click it | `sofya attach -t notes:2` |
| the next, the previous, the last awake one you were in | `Ctrl+B` `n`, `p`, `l` | |
| go back to the last awake session, on any machine | `Ctrl+B` `L` | `sofya attach`, awake or not |
| see all of them | `Cmd+P`, or `Ctrl+B` `s` | `sofya ls`, `sofya list-windows -a` |
| leave the session, for the prompt where this tab began | `Ctrl+B` `d` | |
| name the window, the session | `Ctrl+B` `,` and `$` | `sofya rename-window`, `rename-session` |
| move the window along the row | `Ctrl+B` `<` `>`, or drag it | `sofya swap-window -s 4 -t 2` |
| put the window to sleep | `Ctrl+B` `x` | `sofya sleep-window` |
| end the window | `exit`, `Ctrl+B` `&` | `sofya kill-window` |
| give it a new shell in the same place | | `sofya respawn-window` |

**If your hands know tmux,** some things differ:

- `Ctrl+B` `x` puts a window to sleep, where tmux kills the pane.
- `Ctrl+B` `<` and `>` move the window along the row, where tmux opens a menu.
- There are no splits yet. `Cmd+N` opens an app window as large as this one, a little to the side, or a little smaller where the screen is full.
- There's no copy mode: select with the mouse, or [search](#search-copy-paste-links).
- The prefix is always `Ctrl+B`.
- `sofya new-session -d` starts no shell until somebody uses the window, and `sofya ls` says `1 window, 0 awake`.

When a window sleeps or ends, or you close its tab, you go to the last window you were in that is awake, whatever its session or
machine, unless [another terminal](#in-any-other-terminal) shows it. `Ctrl+B` `x` and `&` ask first if something runs there. The commands don't ask.

`Ctrl+B` `l` and `L` wake nothing, and say so when there's nothing awake to go back to. A window wakes when you go to it by its number, `n` or `p`,
a click, the panel or `sofya attach`.

`Ctrl+B` `d` leaves the session running and gives you back the prompt where you typed `sofya`. When the shell of that prompt ends, the tab
closes, as after a tmux that you left. The panel still has the session.

A session shows in one tab at a time: `sofya attach` takes you to the tab that has it, if there is one.

`-t` takes a session (`notes`), a window by number or name (`notes:2`, `notes:draft`), or an id (`%17`), always exact. Without it, a
command is about the window where you type it. You can shorten a command while no other starts the same way, as in `sofya a`. All of
them work with the app closed too.

With tmux, mosh, screen or zellij in front, `Ctrl+B` goes to that program. In an `ssh` it goes to the other side while something there
has the whole screen. Anywhere else, press it twice to send one.

A sign after a window's name says how it is, and a tab has the one of its windows that asks most of you. [The signs](#the-signs) are the
same everywhere. A dim name sleeps.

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
| `←` `→` | along the windows of one line, with nothing typed |
| `Ctrl+U`, `Ctrl+W` | delete what you typed, or one word of it |
| `Esc`, `Cmd+P`, `Cmd+W`, a click outside | close it |
| `Shift+Cmd+S`, `Shift+Cmd+P` | pin it, or close it when it's pinned |

**Pinned,** it stays beside the terminal and says more: what each agent asks or does, in its own words, and after a minute for how
long. What sleeps is folded into one line at the bottom, blue while you're in one of them. A click opens it, and it stays open, the
next time too, until another click there. While the mouse or the keyboard is in the panel, every window keeps its place. Enter,
`Esc` or a click on the terminal gives the keyboard back, and `Cmd+P` searches again.

### The signs

They say how a window is, the same in the panel, on a tab and in the row of windows. Of two, you see the one that's higher here:

| | |
| --- | --- |
| a yellow dot | its [agent needs you](#when-an-agent-needs-you) |
| a green check | its agent answered, and you haven't been there yet. It may have left a command running, such as a server |
| a bell | it rang |
| a blue ring that turns | its agent works |
| a cross | it printed something since you were there |
| a moon | it sleeps. Only in the panel, and said once over all that sleep |

A window at rest has none. The colors are those of your theme. The ring stands still on a Mac with *Reduce motion* on, in System Settings,
Accessibility.

## Search, copy, paste, links

**Search** with `Cmd+F`. Enter goes up to the previous match and `Shift+Enter` down. Capitals don't matter. It goes through all
the scrollback, and a window keeps the last 30,000 lines. In vim, less or tmux, which keep their own scrollback, it finds only what's on the
screen.

**Copy what the last command printed** with `Shift+Cmd+C`, all of it, however long. `sofya capture-pane --output` prints the same, for a
file or another program. It works in zsh and fish 4, and in [bash with two lines](#bash).

**Pasting many lines into a program that would run each one** makes Sofya ask first. Inside tmux it can't ask, so look at what you
paste there.

**A file** dragged or pasted becomes its path, quoted for the shell. In a tab of another machine
[the file goes there first](#in-a-tab-of-another-machine).

**Links** open with `Cmd`+click, and show where they go while you hold `Cmd`. Sites open with or without `https://`: `example.com/page`
does, and `docs.rs/x` doesn't, since it looks like a file. A file is only shown in its folder.

**A program can write to your clipboard** (OSC 52), and never read it.

## Keys and mouse

`sofya list-keys` prints the keys of the machine where you type it. On Linux, `Ctrl+Shift` takes the place of `Cmd`, and
`Ctrl+Shift+Alt` that of `Shift+Cmd`. Where the table has two keys for Linux, both work.

| | Mac | Linux |
| --- | --- | --- |
| **Tabs** | | |
| new tab, new app window | `Cmd+T`, `Cmd+N` | `Ctrl+Shift+T`, `Ctrl+Shift+N` |
| close the tab; what runs goes on | `Cmd+W` | `Ctrl+Shift+W` |
| close the app window; what runs goes on | `Option+Cmd+W` | as your desktop does (`Alt+F4`) |
| bring back what was closed | `Shift+Cmd+T` | `Ctrl+Shift+Alt+T` |
| end the shell | `Shift+Cmd+W` | `Ctrl+Shift+Alt+W` |
| go to tab 1 to 8, to the last | `Cmd+1` to `8`, `Cmd+9` | `Alt+1` to `8`, `Alt+9` |
| next tab | `Ctrl+Tab`, `Shift+Cmd+]`, `Shift+Cmd+L` | `Ctrl+Tab`, `Ctrl+Shift+→` |
| previous tab | `Ctrl+Shift+Tab`, `Shift+Cmd+[`, `Shift+Cmd+H` | `Ctrl+Shift+Tab`, `Ctrl+Shift+←` |
| **Get around** | | |
| the panel | `Cmd+P` | `Ctrl+Shift+P` |
| the panel, pinned | `Shift+Cmd+S`, `Shift+Cmd+P` | `Ctrl+Shift+Alt+S`, `Ctrl+Shift+Alt+P` |
| the next window that needs you | `Cmd+J` | `Ctrl+Shift+J` |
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
| show or hide the title bar | `Shift+Cmd+D` | `Ctrl+Shift+Alt+D` |
| show or hide the tabs | `Shift+Cmd+B` | `Ctrl+Shift+Alt+B` |
| minimize | `Cmd+M` | `Ctrl+Shift+M` |
| read [the settings](settings.md) again | `Shift+Cmd+,` | `Ctrl+Shift+,` |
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

## When an agent needs you

Give Claude Code something to do and go away. When it answers, or asks something, Sofya calls: a notification with a sound, and
a mark in the panel and on the tab. A click on the notification goes there, and `Cmd+J` goes to the next window that needs you, on any
machine.

| | |
| --- | --- |
| it asks for a permission, a decision or a login | calls at once |
| it answered or failed, a minute or more after your last Enter | calls at once |
| it answered sooner than that | calls when the minute is over, if you haven't been there |
| you're looking at that window | doesn't call, unless you touch nothing for two minutes |
| another agent, or a script, gave it the work | never calls. It's for whoever asked |

It makes no sound while a program listens to a microphone, or when nobody has touched the Mac for half an hour. While the screen is
recorded or shared it shows only the marks, and the newest notification comes after. System Settings, Notifications and
your Focus decide the rest.

Claude Code says how it is by itself, with [OSC 7501](https://mitchellh.com/writing/program-status-osc7501). Any program that sends it gets
the same. For a build, ring the bell yourself: `just test; printf '\a'`.

**When it answers but leaves something running in the background,** and that's only commands, such as a server or a watcher, it counts
as an answer: the ring stops, and Sofya calls you. While a subagent works the ring goes on, and Claude Code says nothing of what it
answered meanwhile. One hook makes it tell Sofya at the end of each turn. In `~/.claude/settings.json`:

```json
{
  "hooks": {
    "Stop": [{ "hooks": [{ "type": "command", "command": "[ -z \"$SOFYA_PANE\" ] || echo '{\"terminalSequence\":\"\\u001b]777;notify;Claude Code;Answered, and still at work\\u0007\"}'" }] }]
  }
}
```

If you also have that window open in Sofya on another Mac, the one where you typed calls you.

## Claude Code, where you left it

A window slept, or the Mac restarted, with a Claude Code in the middle of something. Go to that window, and the way back is
already typed:

```
% claude --model opus --effort high --resume 1b9d6bcd-bbfd-4b2d-9b5d-ab8dfbbd4bed
```

Enter resumes the conversation. Nothing runs before that, and there's nothing to install. If you want something else, type it: the
line goes away with your first letter. To change the line, begin with an arrow.

- What you quit (`/exit`, `Ctrl+C`, `Ctrl+D`) is over, and leaves no line.
- The line has the options that Sofya knows to hold no secret: `--model`, `--effort`, `--permission-mode`, `--chrome`, `--no-chrome`, `--ide`,
  `--brief`, `--remote-control` without its name, `--dangerously-skip-permissions` and `--allow-dangerously-skip-permissions`. If another one had to
  be left out, so is the permission to act without asking: what's missing may be what kept that safe.
- It works in zsh, fish and bash, and only for a `claude` that you started yourself, with a Claude model. If your shell sets
  `CLAUDE_CONFIG_DIR`, Sofya doesn't see it, and there's no line.
- Sofya finds the conversation in the files that Claude Code keeps in `~/.claude`. If a new version of it changes those, the
  lines stop coming, and `claude --resume` works as always.

Other agents don't have this yet.

## Scripts and agents

A script or an agent can open a window, run something there, wait for the end, and read the output. You can go and look at any
time, and nothing comes to the front by itself.

```sh
pane=$(sofya new-window -dP -F '#{pane_id}')     # %17
sofya type -t $pane --enter 'just test'          # waits, prints: ended 1, and fails as that did
sofya capture-pane -t $pane --output             # what that printed
sofya type -t $pane --enter --no-wait 'npm start'
sofya wait-window -t $pane --text 'Listening' --timeout 60
sofya send-keys -t $pane C-c
sofya kill-window -t $pane                       # when you're done with it
```

`new-window` adds to the session where you type it, and begins one where `sofya ls` shows nothing yet. Typed outside of Sofya's windows, it takes
the `-t` of a session that's there, or use `new-session`, with the same `-dP -F`. For an agent that knows tmux, one line in
its `CLAUDE.md` or `AGENTS.md` is enough:

> In Sofya (`$SOFYA_PANE` is set), `sofya` does what `tmux` does: `sofya --help`.

Keep the `%17`. It never changes and is never used again, while `notes:2` is another window as soon as the row changes.

### Waiting

`type --enter` and `wait-window` end when the other window stops, and print how:

| | |
| --- | --- |
| `ended 1` | the command ended with this exit code |
| `idle` | the shell is at its prompt |
| `done` | an agent finished its turn, and what it left in the background |
| `blocked permission approve …` | an agent asks something, and says so itself. Look, and answer with `send-keys`. A plain `read`, `less` or an editor is a command that still runs |
| `error …` | a program says that it failed |
| `found` | what `--text` waited for |

The exit code of `sofya` says whether to go on, so `sofya type -t $pane --enter 'just test' && git push` pushes only what passed:

| | |
| --- | --- |
| 0 | it ended well: `ended 0`, `idle`, `done` or `found` |
| 1 | it didn't: `ended` with any other code, `error`, or `blocked`, which isn't done yet. Or Sofya couldn't do it, or can't be sure that this is the answer to your command, and says why in the standard error |
| 2 | wrong usage |
| 3 | somebody was typing there, or in a menu |
| 124 | the `--timeout` is over, or the program there didn't read all that was typed within a minute. Without a `--timeout` it waits as long as the work takes |

The words have the real code. In a script with `set -e`, which ends at the first failure, this goes on and has them:

```sh
how=$(sofya type -t $pane --enter 'just test') || code=$?
echo "$how"                                      # ended 101
```

For a program that doesn't say when it's done, such as Python or an `ssh`, use `--text` with something it will print, or
`--no-wait`. The text you type may show up too, and match: to wait for `ready`, type `rea''dy`.

<a id="bash"></a>**bash** needs this at the end of `~/.bashrc`, version 4.4 or newer. zsh needs nothing, nor does fish 4. fish 3 doesn't say when a command ends.

```sh
PS0='\e]133;C\a'
PS1='\[\e]133;D;$?\a\e]133;A\a\]'$PS1'\[\e]133;B\a\]'
```

Without it, `type --enter` types nothing and says so, and `sofya type --help` has these lines too. After an `exec zsh` the window marks nothing either: open another. A window that began with a command, as `new-window -dP 'just test'`, needs none of
this: `wait-window` says how it ended, for a day.

### When you're typing there too

What a command types never mixes with what you type. If you have a line half written in a shell, it waits
until you send it or let go of it with `Ctrl+C` or `Ctrl+U`. In Claude Code it waits until the input box is empty. After 10 seconds, or
sooner with a shorter `--timeout`, it gives up with 3 and types nothing. An Enter by itself that would send your line gives up at once. `--anyway`
doesn't wait.

So an agent that works while you sleep doesn't hang on a line that you left, and doesn't lose it either. In a shell it can open another window. In
Claude Code, `sofya send-keys -t %17 C-s` sets your draft aside, and it comes back once the agent's message is sent.

`type` pastes text, and `send-keys` presses keys, by tmux's names. `type` never presses Enter on a question: that would be an answer. Text
can come from a file, too: `sofya type -t %17 < notes.txt`. Typing in a window that sleeps wakes it.

What a command types goes to the shell's history, as anything else. Begin it with a space to keep it out, if your shell has
`HIST_IGNORE_SPACE`.

### Reading and listing

- `sofya capture-pane -S - > FILE` saves the whole scrollback. `-e` keeps the colors, and `-J` joins the lines that were wrapped.
- `sofya display -p -t %17 '#{pane_status}'` prints `working`, or one of the words above.
- `sofya list-windows -a -F '…'` takes tmux's names: `session_name`, `session_windows`, `session_attached`, `window_id`, `window_index`,
  `window_name`, `window_active`, `window_activity`, `pane_id`, `pane_index`, `pane_active`, `pane_pid`, `pane_tty`, `pane_current_command`,
  `pane_current_path`, `pane_title`, and two of ours, `pane_status` and `window_asleep`. `#S`, `#I`, `#W`, `#T`, `#D` and `#P` work too, and
  conditions don't.
- `window_activity` is when the window last printed something, in seconds since 1970. Silence may only be a pause.
- `pane_tty` tells in which window a process is: compare it with `ps -o tty=`, after `/dev/`.

What all of this lets a program do is in [Permissions](permissions.md#typing-in-other-windows).

## In any other terminal

From a phone, somebody else's machine, Terminal.app or a Linux with no desktop, `ssh` home if you aren't there, and type:

```sh
sofya                    # after an ssh: the last window you were in, or a new one
sofya a -t notes         # that session, a window (notes:2) or an id (%17)
sofya new -s notes       # a new session
```

The window fills that terminal, with no row of windows. `Ctrl+B` `d` leaves it, and what runs goes on. It goes on too if the network drops.

| After `Ctrl+B` | |
| --- | --- |
| `c` | a new window in this session |
| `n`, `p`, `l`, `1` to `9` | the next, the previous, the last awake one you were in, that one |
| `w`, `s` | list the windows of this session, or all the sessions. A window whose agent `works`, `answered` or `needs you` says so |
| `L` | the last awake session |
| `<`, `>` | move the window along its session |
| `x`, `&` | put it to sleep, end it. `y` says yes |
| `PageUp` | look at what scrolled away. `q`, `Esc` or typing goes back to the end |
| `Ctrl+B` | send one to the program |
| `?` | these keys |

**A window shows in one place at a time,** since it has one size. The last to come has it. The other says *open in another window*, and Enter
there brings it back. When a window ends or sleeps, you go to the last one you were in that is awake and shows nowhere
else, or else back to your shell.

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
[Claude Code's line](#claude-code-where-you-left-it) if you were in a conversation.

**When you go on from `studio` to a third machine,** and the tab goes along, the window on `studio` where you typed that `ssh` is in no list:
`Ctrl+B` `d` takes you back to it. If the app is away for more than half a minute, as when your laptop sleeps, `sofya ls` on `studio`
shows that window until it's back. If somebody goes to it there meanwhile, it stays in the list, and doesn't end with your tab. Nor does it
end if something besides that `ssh` runs there, such as a job in the background.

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

What you select there, and what a program there copies through the terminal (OSC 52), is in the clipboard of the machine where you sit.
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
- **To have Sofya forget the other machines,** quit it and delete `~/.local/state/sofya/machines.json`. What runs there stays.

## What Sofya keeps

On disk, in `~/.local/state/sofya`, where only your user can enter: the name and folder of each window, the command it began with, its exit code for
a day, the id of its Claude Code conversation, and which tabs you had. **What you type at a prompt and what programs print is only in memory,**
passwords included, and is gone when the shell ends. A password in a command that you give to `sofya -e`, `new-window` or `new-session` is
written down with it. Give it as `new-window -e NAME=VALUE` instead, which isn't. Your shell's history is your shell's.

A tab closed at its empty prompt leaves nothing behind but its folder, for `Shift+Cmd+T`. [Permissions](permissions.md#what-stays-on-the-disk) has the
rest.
