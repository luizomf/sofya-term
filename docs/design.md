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
| `kernel` | knows in which folder a shell is and what runs in it; tells when the files of a folder come or go; hears signals again |
| `app` | what macOS asks and tells an app: whether it may quit, that it was opened again |
| `canvas` | shows in the window what the GPU painted |
| `insert` | lets in text that no key typed: an emoji picked from a list, a file dragged into the window |
| `wayland` | what a desktop on Wayland gives and takes: the clipboard, what is selected, what is dragged, and which window is in front |

The compiler keeps them apart: the server can't draw and the window can't parse.

In the code a **pane** is a shell with its server, and what people call a window: `%17`, a number that is never
used again. A **session** is only a name that panes share, and a tab shows one of them. There's no program in charge. Everything is in
`~/.local/state/sofya`, a directory that only its user can enter:

| | |
| --- | --- |
| `panes/17.json` | what's known of a pane: session, name, order, folder, command. It's in the list for as long as this is there |
| `panes/17.sock`, `.lock`, `.log` | its server's: the socket, a lock that keeps a second one from starting, and what went wrong |
| `panes/renaming` | a session that is getting another name, and its panes: they have it from then on, though each file says it a little later. It goes when they all do |
| `list.lock` | held by whoever changes the list, one at a time. A server that finds it taken goes on, and tries again a second later. It says how many names were given: who reads the list takes no turn, and reads it again if that changed |
| `next` | the number for the next pane |
| `machines.json` | the other machines that a tab shows: how to get there, the windows that each had the last time, and when somebody was in each, in this app |
| `ssh/` | the sockets of the connections to them, while the app runs |
| `keys/` | the key that ssh took from each of them, a file for each connection while it's made |
| `machine` | who this machine is, a number drawn once: whoever comes by another name or address finds the same one |
| `ended/17` | the code that a pane's command ended with, for whoever asks after it's gone. A day later, the next one to end takes it away |
| `zsh/.zshenv` | the file that has zsh mark its commands, the same for every pane |
| `windows.json` | the app's: its windows, their tabs, the session that each had before and the terminal that it was, and those that were closed |
| `tabs/` | which windows of this machine have a tab, a file for each app that says so: the one of here, and those of other machines, each by the `machine` that it's on |
| `door` | the app's socket, where `sofya -e` and `sofya attach` ask it to show something |

A pane whose server isn't there is **asleep**, and nothing has to say so: a crash, a restart of the Mac and
Control B `x` all end in the same place. Only three things delete a file from the list: a shell that ended by itself, someone who
asked for it, and the app, when no tab has a pane any more that is **plain**. That's one whose file says in `automatic` that Sofya
chose the name of its session, which is still that one, with no name of its own, no command and no other pane in the session. No
command may have used it either (`kept`): who typed there from another window, waited for it or opened it out of sight counts on its number, and may
have yet to read what came of it. No app may have a tab with it, in front or not, open or closed (`tabs/`), nor behind what it shows: the window where an ssh went on to another machine (`covered`) is in the list of the app
whose tab came by it, and ends by itself only when that ssh is over. It has to be out of sight too, with a shell that is seen to wait: whatever can't be read or found out keeps it, and so does a file from before there was
an `automatic`. Whoever gives it a name at that moment waits for the list, and finds it gone or as it was. Each change is a whole new file in the place of the old one, and a power cut leaves one of the two.

A shell may end because its machine goes down, and some, as zsh, then say that they ended well. So its server waits 3 seconds before it deletes
the file, and is ended meanwhile: the pane is there after the restart, asleep. For those seconds it's out of sight only if a key ended the shell, with no
prompt in between and no other program in front, or an app on another machine would close its tab. When it stays in sight its windows hear nothing until the server is gone:
sent away earlier they would find it there and come back, over and over.

Not being able to look is no answer. A pane is gone when its file isn't there, damaged when what the file says makes no sense, and
asleep when nobody has its lock. Anything else that goes wrong, with no files left to open, no memory or no permission, leaves it as it was
known, and whoever asked tries again or says why. The app keeps a few files open for nothing, for the question before it quits: macOS can't
make one without.

The app and the servers ask for more files than a program usually has, and the server starts the shell with as many as there were before
(`SOFYA_FILES`, which the shell doesn't get).

A Mac that shuts down ends the shell and its server a moment apart, and many programs then say that they did well.
So a server whose shell ended marks the pane, which is gone for everybody at once, and deletes the file 3 seconds later. If it's
made to end before that, the pane is there again, asleep. An `exit` typed just before the Mac shuts down comes
back the same way, and a shell that somebody ends with `kill` alone counts as one that ended by itself if it leaves with a code.

The app doesn't end a plain one that is back that way, though it sleeps: its user never said so.

A shell **waits** when it's alone on its terminal and takes each key as it comes, without the terminal's echo, as zsh, bash, fish and tcsh
do while they edit a line. The kernel lists what else has the terminal, whoever its user is. In a loop, a `read` or a hook of its own a shell
gives the terminal its usual ways back, so it's busy. Some can't be told apart: what edits a line just as the prompt does
(`vared`, `read -e`, `read -sk`, any `read` of fish) and a command that the shell has yet to read, for the few milliseconds after Enter. One that has no editor (dash, and
ksh unless it's told to) never seems to wait, and stays. A shell that marks its commands settles these: while its marks say that one
runs, it stays. They only ever keep it, since they say nothing of what is in the background, nor of what runs before each prompt. After an `exec zsh`,
which marks nothing, the last of them says for good that a command runs, so that one stays too.

Two copies of the app with the same list don't know each other's tabs, but for what `windows.json` has of one of them. A plain one in the
background of the other may end when the first quits.

A file that can't be read stays as it is. The app says so once, `list-windows` shows it, and `kill-window -t %17`
deletes it. Nobody can tell which session it was in, so until then `notes:2` names nothing, and `list-windows` says
`notes:-`: it could be another window by now.

A window that moves along its row takes the `order` of another. Whoever stops half way through leaves two with the same one, and
the lower number goes first until one of them moves again.

A copy of the app outside an Applications folder uses `sofya-dev` instead, and leaves your sessions alone; `SOFYA_STATE_DIR`
says another place, for tests. A shell gets its own in `SOFYA_LIST`, beside its pane in `SOFYA_PANE`: the commands of
one copy don't take the number for one of theirs.

**Another machine** is an ssh away, and nothing else: no port, and no program that waits there. `sofya --host` becomes the system's
`ssh`, with one line for the shell there. What's needed for a window to show a shell of another machine is one more command, which only
programs use:

- `sofya relay %17` is the way to the server of a pane, which it wakes if it sleeps. It prints a line that says which machine that is
  and which versions of the messages its server speaks, and from then on carries bytes both ways: the window talks to a server
  far away as it does to one here. It ends with the server, or with the ssh, and the shell goes on.
- `sofya relay` prints the list as a line of JSON, with how each window is, and one more line with what changed each time that something does.
- `sofya relay --orders` also does what comes in, a line of JSON each: begin a window, name one, close it. A command of its own by ssh would take
  a few times longer. The app also says there which windows it has a tab with, each time that this changes and by each new way, before what
  to close: a server knows who shows its window, and nothing of a tab that is behind another, or that waits for the network. What it has to close is its to decide,
  by `List::close`, as for a tab of its own app. The app keeps each of those orders until it's answered, and says them again by the next way if the first was cut.

- `sofya relay --files` takes files from its input, each after a line of JSON with its name and its size, and says where each is once it's whole. The
  app sends so what is pasted or dropped into a tab of that machine (`far/courier.rs`), by one more ssh on the same connection. It's no message
  of the server's: a shell keeps the server it was born with, and would take no file until it ended, while a command is new as soon as Sofya is. What's
  typed meanwhile waits in `sending.rs`, and the path is a paste like any other. When a file fails, the way to the shell may be gone too with nobody to say so, so
  what waited goes only after the server has answered something.

A page that a machine has for itself opens here by that connection too (`far/page.rs`). Sofya listens on a port of this machine, and each time that the
browser comes in, an ssh of its own takes it to the port there (`ssh -W`). `ssh -O forward` would do it with one command, but the port is then of the
first ssh, which outlives the tab, and Sofya if it crashes, for as long as the browser has a page open. What's Sofya's needs nobody to end it: `Reach::pages`
has the ports, and goes with the connection.
Two things have to be asked first. Whether somebody listens there, by a `-W` that says so before the browser opens. And whether somebody has the port here, by
a look at both addresses of `localhost`: a Mac gives them to who asks, though another program listens on every address.

A server that starts for a window has no shell until the window says its size. If none is there after 5 seconds, as when a link is cut right at
the beginning, the server leaves and the pane is asleep again.

In the app a machine is an ssh that runs that last one (`window/src/far.rs`) and an ssh for each shell that somebody goes to
(`far/pipe.rs`), all by the connection of the first. The windows of a machine go into the same list as those of here, with the number of the
machine above their own, and `shells.rs` knows who is to do what's asked of each. So the rest of the app has no other case for them. What each
machine was like is kept in `machines.json`. Every ssh has `BatchMode`, or a question that nobody sees would hold a tab forever.

All of these begin with an empty line, and whoever reads them skips what makes no sense, since the shell there may print something of its own first.
A wait and a relay also look at their output, to leave when nobody reads it: an ssh that ends says nothing else.
A link that is cut says nothing at all, and the `sshd` there goes on for a long time. So a window says something every ten seconds, even
if there's nothing to say, and a relay that hears nothing for thirty leaves: until then its pane counts as one that somebody sees, and a bell
in it is written down nowhere. By hand, `sofya relay` leaves after thirty seconds too, unless something comes in.

`sofya` at the end of an ssh asks the window to come, by a word in an escape sequence, which any file may have in it too. So the sequence names no machine: the server of
the window says which ssh it has in front (`Reply::Asks`), the app goes there by the same way, and asks that machine for whom the word is. Only the one where
somebody typed `sofya` a moment ago knows it (`cli/src/come.rs`), and then the tab is of that machine. That machine could say yes to a word that it printed by
itself, so the app only goes when a tab went that way before, or when the keys pressed in that window typed the command (`typed.rs`). The window where the ssh runs is `covered`: it's in the
list, and nothing shows it. On another machine that lasts for as long as the app is there to go back to it. A tab knows all those that it went through (`Tab::through`), and never the same machine twice.

A machine is the one that says so, by a word in its state folder, so that every name and address of it is one machine. But the word is one that any other
may say, so one that is known is reached by its own way: the one that it has, or a name called from here that led to no other machine. What says the word at the end of
the name of another, or through another machine, is not asked any further, and whoever went there goes to the machine by its own way instead (`place`, in `far.rs`, and
`Follower::arrive`): or one that somebody took over would say that it's another, by itself or by a machine of its own, and have its tabs.
A name that nobody called is the machine that has the word and the key that ssh took from it (`far/key.rs`), and a new one if it has the word and another key.

What a machine says is taken at a pace and within a size (`Pace`, `MOST_LIST`), and written down a few times a second at most, less often the more it is. The order in
which its user was in its windows is kept by the app (`Machine::visits`), by one clock for all the machines (`Shells::now`): what the machine says of that only
picks among its own windows, for who goes there (`Far::last`).

What comes from a server of another machine passes by a guard, `far/pipe.rs`: that machine may be somebody else's, and gets no more here than a
program that prints in a plain ssh. Text for the clipboard is taken only from a shell that shows, or when a copy was asked for, and so on.

On a Mac what an ssh starts belongs to the ssh's own login, even after it ends, and the keychain is closed there. So a command that came by one has
`launchd` start the server, by a job of the login on the screen, which goes as soon as the server answers. What to run gets to it by a pipe
and not by a file, since it may have a secret in it. When the job can't start it, or macOS holds it for 2 seconds with a question, the one that was
held is ended, under the lock of its pane, and the command starts another by itself.
A command that is killed in the middle leaves its job there, and the next one that needs a job takes it away: the name has the number of the
process that made it, and one that still runs keeps its own. The server that such a job had started goes on.

A server begins by closing whatever was open in the program that started it, but for the standard three. A script that waits for the end of a pipe would
otherwise wait until the window ends, and the shell would have the files of the app.

**When a window is done** is something that only its server decides, in `turn.rs`, which knows no clock and no terminal:
it's told of each Enter, each mark of the shell and each report of a program, and says whether that Enter was answered. What makes it
hard is an Enter that comes while something else still runs, since the first end to come is not its own. Only an end
that comes after the Enter counts, never a prompt by itself. If something ran when it was typed, a stop has to last a second, with nothing left to
read in the PTY, before it's believed: a prompt may take long to come, and nothing is read until then. And a program says that it's done before it paints its last answer, so
that one waits until it stops painting. Being late by that much is the price of never being early.

It doesn't look further into what the shell makes of its lines. When there was another Enter since somebody began to wait,
whoever that one was for, the answer says that it may not be theirs. The shell also tells two things that no standard mark does,
as the end of a report (OSC 7501) that nobody made: that it wants the rest of a line, and that a `!` means something at this
prompt.

**Whom to call for** is the app's to decide, in `window/src/calls.rs`, which knows no window and no clock either. A server says what its program does
(`Request::Follow`), and the app follows every window that is awake, with a tab or without one: those here by a connection of their own, and those of
another machine by its `sofya relay`. Whether that was for the user of this app is something that only the app knows, since an Enter pressed in
it is theirs and what a command types never passes by there. So the servers have nothing to agree on, and no two apps call for the same thing. An agent with something in the background
says that it works for as long as that does, so what it rings and notifies meanwhile, which servers pass on to whoever watches, tells that it answered. That's
kept in memory alone: after a restart nobody is called for what came before.

Since when it's so, and in what words, goes from the server as well (`Doing`), for the panel to say. It's a time of day and not a length, so nothing is
sent as it goes by, and the panel paints itself again when a minute is over, only while it shows.

Whatever goes to the program leaves by one queue, `outgoing.rs`, each text whole. That's why two that type at once never mix,
and why the server knows which Enter was whose.

A frame carries only the rows that changed, and one is made only when the window took the last: a slow
window skips frames, and never holds the shell. An image is sent once, before the first frame that
shows it, and forgotten by the window with the first that doesn't. How much there is above and below a
frame comes just before it, when that's another number than the last. The window sends its colors when it attaches, since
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

**The window on two systems.** What it asks of macOS is in `system.rs` and `typeface.rs`, and `linux/` has the same names for a
desktop on Wayland. The rest of the window doesn't know which one it's on, but for the keys. On Linux:

- Pango finds the fonts and sets the text, and Cairo draws it, by the same rules as above. Cairo hands the outlines of one thread to another when
  both read the same font, though each has fonts of its own: some letters came out as others. So one thread at a time asks for
  outlines, and only one draws: more spent their time waiting for each other.
- A frame goes to the compositor without waiting for the one before (`Mailbox`). To wait would hold all the windows while one is minimized.
- The app can't stop for a question: a desktop takes a program that doesn't answer for one that hangs. So the question is a program of the
  desktop's, and what it was about is done when its answer comes, as an event, if it's still about the same shell (`AppEvent::Sure`).
- systemd ends what a service started when the service ends, whatever became of it since, and all that is in a scope when one program of it takes
  the memory of the machine. So a server that starts from anywhere under the user's systemd, as from an app of the desktop or when a timer opens a
  window, gets a scope of its own (`panes/src/scope.rs`), or starts plainly where nobody makes one.

Memory on a Mac depends mostly on *when* it draws. Metal's driver keeps over 200 MB ready for
an app that keeps drawing, and lets go about a second after it stops. Hence a cursor that
stops blinking 10 seconds after the last key, and no GPU copies in an ordinary frame.
