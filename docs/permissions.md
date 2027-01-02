# Permissions, and what is open

What Sofya can do on your computer, what a program in it can do to you, and what another machine can. The short version: a program that
runs as you can already do almost anything as you, and a terminal makes that easier to see.

- [What macOS asks](#what-macos-asks), and [programs that read the keyboard or control the Mac](#programs-that-read-the-keyboard-or-control-the-mac)
- [Typing in other windows](#typing-in-other-windows)
- [What stays on the disk](#what-stays-on-the-disk), and [what goes out](#what-goes-out)
- [Less safe than in Ghostty](#less-safe-than-in-ghostty)
- [Sofya on another machine](#sofya-on-another-machine), [tabs](#a-tab-of-another-machine),
  [clipboard](#what-another-machine-copies), [files](#files-for-another-machine) and [pages](#pages-of-another-machine) of another machine
- [In a terminal that isn't Sofya's](#in-a-terminal-that-isnt-sofyas)
- [Images](#images), [a file for your shell](#a-file-for-your-shell), [who records the screen](#who-records-the-screen)
- [On Linux](#on-linux)

## What macOS asks

A program in Sofya that wants the microphone, the camera, your photos or a folder such as the Desktop makes macOS ask you, in the
name of Sofya, as in other terminals. What a yes means:

- **Every program that you run in Sofya has it from then on,** whichever one asked. Take it back in System Settings, Privacy & Security.
- **Any other program that runs as you can use it too,** by starting `sofya-server` with a command, or by typing in a window. No terminal can
  fully prevent this, but here nothing would show. Think of that before you give Sofya Full Disk Access.
- What asks is `sofya-server`, a program inside the app, or a shell would lose its permissions when its window closed. There's no public way
  to arrange that, so Sofya uses the private one that iTerm2, Chromium and LLDB use, and goes on without it if it's ever gone.
- On macOS 15 or newer, `ssh` to a machine in your own network needs [a yes too](install.md#on-a-mac), or it fails without saying why.
- In tmux, the permissions are those of whoever started its server.
- [The panel](using.md#the-panel) looks for Git repositories beside the folders of your sessions. If one is in the Desktop, Documents or
  Downloads, macOS may ask. Sofya only reads names there, and a no is fine.
- Keep the app in Applications. Elsewhere macOS may ask whether Sofya can read its own folder, and no shell starts until you answer.
- `just app` signs without a certificate, so macOS takes each new build for another app and asks again.

### Programs that read the keyboard or control the Mac

Such as a script with pynput, or an agent that clicks for you. The permission has to go to Sofya, the app, and not to the program. In System
Settings, Privacy & Security:

| The program | Allow Sofya in |
| --- | --- |
| only listens to the keyboard | Input Monitoring |
| types, clicks or controls other apps | System & App Protection Override. macOS 27.0 to 27.2 call it Device Control and Data Access, and older ones Accessibility |

- **Either one is for all that runs in Sofya,** agents included, so turn it off when you're done. The second opens nearly everything: macOS 27.3
  shows a red page with the list.
- **It's allowed, and the program still fails without a word?** Sofya may have a *no* in Input Monitoring, and then the other yes isn't enough. This
  takes the *no* away:

  ```sh
  tccutil reset ListenEvent io.github.luizomf.sofya-term
  ```

## Typing in other windows

Any program that runs as you can type in any window with `sofya type` and `send-keys`, and read its screen and its scrollback. Nothing
asks you first. That's how an agent works in another window, and there's no setting for it, since it would protect nothing: such a program
could open the same socket by itself, or change the files that your shell reads. tmux is the same. What it means:

- **A window is as strong as what's open in it.** An `ssh` to a server, a `sudo` that still remembers your password, a root shell:
  whoever runs as you can type there. Close those when you're done.
- **An agent that asks before each command can go around that** by typing in a window where nothing asks. If yours has a list of commands
  that it may run without asking, `sofya type`, `send-keys` and `new-window` are as good as any command. `wait-window`, `list-windows` and
  `capture-pane` only look, though a screen may show a secret.
- **Who wrote a message is only what the sender says.** `sofya type` tells an agent when [another agent](agents.md#give-work-to-another-agent) writes
  to it, so that it doesn't take that for your word. A program that wants to can leave it out, or write another. The same goes for what begins with
  `[from Sofya`. What Sofya writes there never has the words of the other program, since those may come from a page that it read.
- **A sandbox has to keep `~/.local/state/sofya` out.** A program that reaches the sockets there is outside of it.
- **`sofya --host` opens no door.** Your `ssh` gets into the other machine, or it doesn't. Whoever gets in there as you could already type in the
  windows there.
- **On a Mac, a window that a command opens by `ssh` belongs to the login on the screen.** It finds that keychain open, and has the
  permissions you gave Sofya there. The same `ssh` could already reach both by hand. If a key of yours should get less, limit it in
  `authorized_keys`.
- Another user of the computer can't type in your windows: only you can enter that folder.

**What looks like an agent may not be one.** Any output can have the codes by which an agent says how it's doing (OSC 7501), a file that you
`cat` included. The title of a window says the same for an agent that only speaks so, as Gemini CLI, but only while that agent is the
program in front: then whatever prints in that window can set it too, such as a job that the shell left in the background. After an Enter of yours, it can make Sofya call you with a text of its choice. A click there only goes to that window. It can also
draw something like Claude Code's input box, and so hold `sofya type` back, or let it type where you have a line begun. And a message that an
agent writes to another is then typed for whatever program is in front, which does with it what it does with any line: a Python that waits, or
the other end of an `ssh`. Not when what began the program in front is a shell of this computer that Sofya knows by its name and that may
be reading its commands there, which would run it: those codes are heard there as anywhere, and still no message for an agent is typed.
Sofya knows no more than that of what is in front. A shell with a name that it doesn't know, or one behind another program that holds the
terminal (`ssh`, `docker exec`, `tmux`, `screen`, `script`, a `sudo` that opens a terminal of its own) or that started it without giving
it the terminal, gets the message as any program does, and runs it. So may the shell of an agent that ends while a message is on its way
to it. And whoever never knew of an agent in a window types there as in any other.

**And it can keep a real agent quiet.** The codes by which a shell says that a command ended (OSC 133) can be in any output too: a job in the
background, a command of the agent that writes to the terminal, or the other end of an `ssh`. After one of them Sofya takes the agent in that
window for gone, and its next question or answer doesn't call you: the window goes on saying that it works. Look at a window that is quiet for
too long.

**The line that brings an agent back is never what a program said to type.** An agent such as Pi reports its way back by a code that any output can
have too (OSC 7577). So each shell gets a secret of its own in `$OSC7577_TOKEN`, new each time that one starts, and Sofya ignores a report that isn't
signed with it. A file that you `cat` or a machine at the end of an `ssh` doesn't have it, unless you send it there: keep it out of the `SendEnv` of
your `ssh`, and mind that `su` without `-`, `sudo -E` and `docker run -e` hand your variables on too. One that gets it all the same can't see which
program is in front on your side, and after a few wrong guesses Sofya reads no more reports in that shell. Every program that you start in that window
does have it, and so does whatever those start: the commands that an agent runs for you too, unless the agent takes it out first, as Pi does. Such a
one can speak for any program of yours that is in front in that window. It can't for the shell itself, nor while Claude Code, Qwen Code or Grok
Build is in front, which tell Sofya by their own files and never by this code. The most that it gets is a line for
[any agent that reports one](agents.md#what-each-agent-has), for another conversation, which may be one where the agent asks less or that the agent
itself wouldn't have offered, and with others of the options that Sofya knows, or no line. One for Copilot may let it do anything without asking
(`--allow-all-tools`). A Pi that you began with `--tools read` may come back with more tools or with all of them, and with `--no-extensions`, which
you never typed, an extension that you set up to hold it back isn't loaded. With `--skill` it also has those of your own skills that a setting of Pi
turns off, and those in `~/.pi/agent/skills` even if `PI_CODING_AGENT_DIR` or another `HOME` has it keep its files elsewhere. Sofya takes only an id
and those options, writes the line itself, and leaves the Enter to you.

**A wait says what the program there said.** One that wants to can make a failure look like a success. Don't let `ended 0` decide something that
matters about a program that you don't trust. The same codes can end a wait while the command still runs, and cut what
`capture-pane --output` gives; plain `capture-pane` has all that was printed.

## What stays on the disk

In `~/.local/state/sofya`, where only you can enter:

- the name and the folder of each window, and the command that it began with, until it ends. **A password in a command that you gave to
  `sofya -e`, `new-window` or `new-session` is there too.** What `new-window -e NAME=VALUE` gives a command isn't written down, though
  other users of the computer can read it in the list of processes while that `sofya` runs;
- the exit code of a window's command, for a day;
- which conversation with [an agent that comes back](agents.md#what-each-agent-has) was in a window, with
  [the options that hold no secret](agents.md#claude-code-where-you-left-it), and for one that reports its way back the number of its process, until you're done with it. For
  Claude Code, Sofya reads the names and the beginning of the files in `~/.claude`, and what's said there goes nowhere. For Qwen Code it
  reads the files in `~/.qwen/sessions`, which say what is open. Those have a token of Qwen Code too, which Sofya never keeps. Of the conversations it
  only looks at when each was last written. For Grok Build it reads the list of what is open, in `~/.grok`, and when something was last said there;
- your tabs, and the other machines that you went to, with the name, the folder and the command of each window there, and the names of
  the programs in it. [How to have Sofya forget them](using.md#when-something-looks-wrong);
- in `files`, what was sent here from another machine, for a week;
- in `between`, which window wrote to an agent in which other, that agent's name and whether an answer is due, for a month. What it wrote
  isn't there;
- [what Sofya itself needs](design.md#the-list-of-windows): sockets, locks, and what went wrong in a server.

**What you type at a prompt and what programs print is never written there.** It's in memory, and goes with the shell.

Before you press Enter on the line that brings an agent back, look at it: a sandbox or a variable that limited it from outside isn't in it,
and neither is an option that [Pi](agents.md#pi-where-you-left-it) or [Kimi Code](agents.md#kimi-code-where-you-left-it) keeps to itself.

## What goes out

**Sofya sends nothing to anybody.** It has no telemetry, no account and no check for updates: a new version is for you to
[get](install.md). The app and its servers talk by sockets in the folder above. What does leave this computer, or may:

- **Your `ssh`, to the machines that you name.** Sofya starts the one of your system, with your own `~/.ssh/config`. It also goes back by itself, at
  each start and when the network returns, to [a machine that has a tab](#a-tab-of-another-machine). While such a machine can't be
  reached, Sofya tries its `ssh` again every 10 seconds (after a refused login, every 5 minutes to an hour), and for up to 10 minutes after its last
  tab closed.
- **A link that you open** goes to your browser. For [a page of another machine](#pages-of-another-machine) Sofya also opens a port that only
  this computer can reach. It opens no other.
- **A path under your mouse, while you hold `Cmd`,** is looked for on the disk, and nothing is read or run. Without `Cmd`, and in
  `sofya attach`, no disk is looked at. If a path is on a network disk, or in a folder that the system fills from a network when somebody
  looks, as `/home` may be on a Mac, its name goes to that server, as with `ls`. Only `/net`, by that name, is left alone: there some systems
  go to any machine that a path names.
- **A file that you click on** is read by your own programs, and Sofya never runs it. Its name goes to your editor as one argument. If you have a
  program there that opens anything, as `open`, that one may run it. Vim and Neovim start without modelines, with which a file could set options.
  Your plugins still read it, as they do any file that you open. A path with a backtick, which both have run as a command, or with a control
  character isn't given to an editor at all. Pictures are decoded in Rust, in a process that does only that. A link to a file that a program makes
  itself, as `ls --hyperlink` does, works only for a file that is there and on that machine.
- **What you run.** An agent, a `git push` or a prompt that looks for updates does here what it does in any terminal, and Sofya doesn't limit it.

Building Sofya is another matter: that downloads its libraries, and the source of the emulator. The code that does it isn't in what you install.
`just check` fails if one of the usual libraries for the network gets into the app.

## Less safe than in Ghostty

**There is no secure keyboard entry.** Ghostty turns it on at a password prompt, so that no other app can read the keys. Here, an app that you
allowed in Input Monitoring or in [the list for those that control the Mac](#programs-that-read-the-keyboard-or-control-the-mac) reads what you type,
passwords included.

## Sofya on another machine

With your yes, the app puts [two programs](using.md#other-machines) on the machine at the end of your `ssh`.

- **It asks only after you typed `sofya` there,** at the keyboard, and that shell didn't find it. Text on a screen brings no question. After
  `sofya --host HOST` it asks too, and any program that runs as you can start that.
- **It looks before it asks,** by the same `ssh`: which machine that is, who you are, and whether there's a place for it. That changes nothing
  there. If the prompt where you typed is of another user or machine, as in a container, the app says so and stops.
- **A machine can lie about its name.** So the question shows what it calls itself and, beside it, the name that you gave to `ssh`. If another
  machine, user or processor answers after your yes, nothing goes.
- **The programs come from the app that you run,** by your `ssh`. Nothing is downloaded, here or there.
- **They run there as your user,** with no service and no open port. If you go there as root, that's root.
- **All of it or nothing.** That machine compares what came with its SHA-256 and runs both once before it puts them in place. Only a machine
  that goes down right then may keep a folder `~/.local/bin/.sofya.` and six letters, which goes the next time, once it's an hour old. If two apps bring one at
  the same moment, a lock on that home (`flock`) keeps the newer. Where a home can't be locked, as on some network disks, the older may stay.
- **That yes counts for the next versions.** A newer app replaces what an app brought. It never replaces what came another way, was changed
  since, or is newer. Remove the programs, and it asks again.

`sofya --host HOST install` is the same with no question: you named the machine yourself.

## A tab of another machine

A tab is of another machine when you say so here: with `sofya --host`, or by typing `sofya` at the end of an `ssh`. That machine could print
what `sofya` prints, so its word alone gets it nothing. Sofya goes there when your own keys typed the command, or when a tab went there
before by the same `ssh`.

- **An `ssh` that you only logged in by stays an `ssh`.** That machine sees what you type and paste, as in any terminal, and no more.
  Its title can be in the name of the tab, and is whatever that machine says. Sofya knows less of it than of a tab of its own, and the name
  ends with no more than that: `· ssh cave`, with the host that you gave to that `ssh`, or only `· ssh` or `· mosh-client` when it can't
  tell where that goes. Inside a tmux or a screen of this computer it sees no `ssh` at all, and the name ends with this computer.
- **A machine where a tab went once is trusted from then on.** If somebody takes it over, your next `ssh` to it can become its tab without
  you typing `sofya`. Then what you paste or drop there goes there, and Sofya connects to it at each start while it has a tab. The tab says
  which machine it's of, by the name that you typed. One that you went to from there is `box via cave`: that it's `box` is only
  what `cave` says.
- **Where a tab is comes last in its name, and only Sofya writes it.** The name of a session, a title, a program and a folder come from
  that machine or from a program, and they may read like the name of a machine. So they never end the name of a tab of another machine,
  nor a title that of any tab: `· cave` comes after them, and when the name doesn't fit they're cut and it isn't. Characters that show as
  nothing are left out of them, and a row of blank ones is one space. With so many tabs that `· box via cave` has no room by itself, its
  end stays. The system draws the title of the window and cuts it as it likes, so that one has only the first 48 characters of what
  was said.
- **Only an `ssh` that you log in by can become a tab.** That's one that you ran by itself, with nothing to do there, or only `sofya`. An
  `ssh` with a command, in a script or a pipe, or one that `rsync` or `git` started, is a job of this computer. Whatever that machine
  prints, its tab stays a tab of here, and closing that tab ends no job. Sofya goes by the command line of the `ssh`, so two things
  escape it: a command that only your `~/.ssh/config` gives it (`RemoteCommand`), and the rest of a line such as `ssh box; make`. If
  you close that one as a tab of `box`, `make` never runs.
- **One machine can't pass for another that Sofya knows.** Each has a number of its own, which isn't secret, so Sofya goes by its own way to
  a machine that it knows, and believes a new name only with the key that `ssh` took from it. **It can't check that key** with an OpenSSH older than
  8.5, where your `~/.ssh/config` has a `KnownHostsCommand` for that host, or for a machine that it only reached through another. There, a
  machine that somebody took over could show itself under one of your other tabs while the true one is away.
- **A name is one spelling.** `me@cave` or `-p 22 cave` counts as a new name for `cave`, and is checked as one.
- **It gets no more here than a program that prints.** It can't run anything here, nor read anything, though it can keep the app busy with large
  screens while its tab shows. Its pace is limited to 500 messages a second for a window, without the pieces of a picture, and 20 lines a second
  for its list. Its size, to 1024 windows, 64 KB for a title or a notice, and less than 1 GB for the pictures of one window, whether its tab shows or not.

## What another machine copies

A program there may [put text in your clipboard](using.md#what-you-copy-in-a-tab-of-another-machine) while its tab is the one that shows, as
any program in a terminal may, and nothing tells you. In a window with several shells, only while its shell is the one with the keyboard:
one that shows beside it copies nothing. It never hears what was there. Look at what you paste into a shell. A program
of this computer copies whether its tab shows or not, and an `ssh` that is no tab of another machine is one of those.

**Sofya asks before a paste of many lines where the program in front can't tell a paste from typing.** A program says that it can by a
code (`ESC [ ? 2004 h`), which any output can have too, and which stays on for the next program. Sofya believes it only of the program that
was in front when it came: after a `cat` of a bad file, or an `ssh` that ended badly, a paste of many lines into the shell that is back asks
first. What still passes for that shell: what the shell prints itself, as with its own `printf`, what a job in its background prints,
and a program that printed the code and was gone before Sofya looked. And behind an `ssh`, a tmux or a `docker exec` Sofya sees one
program only, whatever runs in it. All of this only matters in a shell that can't tell pastes, such as dash or the bash that comes
with macOS: zsh, fish and bash 5.1 or newer say it again at each prompt.

## In a terminal that isn't Sofya's

[`sofya attach`](using.md#in-any-other-terminal) asks that terminal to put in its clipboard what you select, and what a program in the window
copies. A program can set its title, ring its bell, and choose the shape and the color of its cursor too. The address of a link under your mouse
goes to that terminal, which may open it when you click: only `http`, `https` and `mailto`. Nothing else that a program prints gets out of the
window. The terminal, and whoever has that machine, sees all that you see and type, as with any `ssh`.

## Files for another machine

Only you can send one, with `Cmd+V`, a drop or `Ctrl+V` in [a tab of that machine](using.md#in-a-tab-of-another-machine). It has no way to ask for
a file.

- **It says itself what runs there.** A dishonest one could say Claude Code when it's an editor, and your `Ctrl+V` would send the picture in your
  clipboard. Don't open a tab on a machine that shouldn't have what you copy.
- **Only what a program gives as a file is one.** A page may have you copy the text `file:///home/you/secret`, and that is pasted as text.
- Whoever is root there, or logs in as you, can read the file for the week that it's there.

## Pages of another machine

A `Cmd`+click on `http://localhost:5173` in a tab of another machine
[opens that machine's page](using.md#a-page-that-another-machine-has-for-itself). Only your click does it, one port at a time. It's what `ssh -L
5173:localhost:5173` does, and means the same:

- **The port is open to this computer alone,** but to all that runs on it, sites that you visit included, as with any server on
  `localhost`. It closes with the last tab of that machine, and with Sofya.
- **To the browser it's `localhost`, as your own pages are.** Cookies go by name and not by port, so that machine gets the cookies that your
  `localhost` pages left, and can change them. What it stores under that port stays there for a later server of yours.
- **To your own servers too.** Many development servers let any page of `localhost` read what they have, as
  [Vite does](https://vite.dev/config/server-options#server-cors) unless told otherwise. So that page may read your source. Don't click in a tab
  of a machine that you don't trust.
- **What you click on is what somebody printed there.** Hold `Cmd` to read the address first. As `localhost`, `127.0.0.1`, `[::1]` or
  `0.0.0.0`, it never opens a page of this machine by mistake. Any other spelling, such as `127.1` or `a.localhost`, opens as one of here.
- **What has a port here keeps it.** Sofya looks first, and takes another port if a program of yours listens on that one. A server that you start on
  the same port later may not hear what's for `localhost` until that tab is closed.

## Images

A program may ask for an image by the name of its file, or of a piece of shared memory, as in Ghostty, and one over `ssh` may too. It hears
whether that worked, which tells it that the file exists and how large it is, never what's in it. And it can have two things deleted,
image or not:

- a piece of shared memory that you can read, whatever it's called;
- a regular file in a temporary folder (`/tmp`, `/dev/shm` or your own), if the program says that it's temporary and its path has
  `tty-graphics-protocol` anywhere, folders included.

## A file for your shell

Sofya starts zsh with a file of its own, `~/.local/state/sofya/zsh/.zshenv`, and then zsh reads yours as always. It has zsh mark where each
command begins and ends, with its exit code (OSC 133). It sets `ZDOTDIR` for that, and puts it back at once. None of your files change, and the programs that you run see nothing of it.

bash 5.1 or newer gets `~/.local/state/sofya/bash/env` in the same way. bash reads a file that a variable names (`ENV`) only in POSIX mode, so it
starts with `--posix`, and that file leaves the mode, puts `ENV` back, and then reads `/etc/profile` and yours, in the order that bash has. After them it
adds a mark to `PS0`, to `PS2` and at the end of `PROMPT_COMMAND`, unless you have marks of your own there, or those variables are exported or read-only.

## Who records the screen

To make no noise in a recording, Sofya asks macOS whether some program takes the screen and whether one listens to a microphone. It hears yes or
no, and needs no permission. There's no public way to ask the first, so Sofya uses a private one, and goes on without it if it's ever gone.

## On Linux

A desktop on Wayland asks nothing in the name of Sofya, and no program sees the keys that another one gets. What differs from a Mac:

- **Whatever runs as you can type in any window,** as [above](#typing-in-other-windows).
- **What you select is for the middle button at once,** and the next window you go to can read it. Don't select a password that you wouldn't copy.
- What the middle button pastes, or a text that you drag in, came from another program: Sofya asks first where it would ask for any paste,
  and takes at most 16 MB.
- A question, as before a paste that would run, is a box of `kdialog` or `zenity`. With neither, the answer is no.
- A notification has what the program said, for as long as the desktop keeps it.
- To know that somebody records the screen or listens, Sofya runs PipeWire's `pw-dump` when there's a notification to show. That lists
  each program with sound or video. Sofya looks for these two and keeps nothing.
- When a window closes, Sofya asks KDE whether you're logging out.
- A program that opens an address for you may come to the front once, by the desktop's word (`xdg-activation`).
- Two more files are in `~/.local/state/sofya`: the colors of KDE's title bar in `bar`, and the size of the letters in `font.json`.
