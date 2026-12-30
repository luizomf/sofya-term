# Permissions, and what is open

## What macOS asks

A program in Sofya that wants the microphone, the camera, your calendar, contacts, photos or a
folder such as the Desktop makes macOS ask you, in the name of Sofya, as in other terminals. It
helps to know what a yes means:

- It's for Sofya, so **every program you run in it has it from then on**, whichever one asked. Take
  it back in System Settings, Privacy & Security.
- **Any other program that runs as you can use it too**, by starting `sofya-server` with a command
  or by typing into a session. No terminal can fully prevent this, but here it takes no window, so
  nothing would show. Before you give Sofya a lot, such as Full Disk Access, consider that.
- `sofya-server` is the one macOS holds responsible, or a shell would lose its permissions when its
  window closed. macOS has no public way to arrange that: Sofya uses the private one that iTerm2,
  Chromium and LLDB use, and goes on without it if it's ever gone.
- In tmux, the one that answers is whoever started its server. From a shell in Sofya that's Sofya,
  until that shell ends; from login, tmux itself.
- [The panel](using.md#the-panel) looks for Git repositories beside the folders of your sessions. With a session in the
  Desktop, Documents or Downloads, macOS may ask for that folder when the panel opens. It only reads the names there, and
  with a no it goes on without them. It never looks in your home folder's own Desktop, Pictures and the like because of a
  session in your home.
- Keep the app in Applications. In the Desktop, Documents or Downloads, macOS asks whether Sofya may
  read its own folder, and no shell starts until you answer.
- `just app` signs without a certificate, and macOS takes each new build for another app: it asks
  again.

## Typing in other windows

Any program that runs as you can type in any window with `sofya type` and `send-keys`, read what's on its screen and what
scrolled away, and nothing asks you first. That's what lets an agent work in another window, and there is no setting for
it, since it would protect nothing: such a program could already open the same socket by itself, or change the files that your
shell reads. tmux is the same. What it means:

- **A window is as strong as what's open in it.** An ssh to a server, a `sudo` that still remembers your password, a root
  shell: whoever runs as you on this Mac can type there. Close those when you're done.
- **An agent that asks before each command can go around that** by typing in a window where nothing asks. If yours has a list
  of commands that it may run without asking, `sofya type`, `sofya send-keys` and `sofya new-window` are as good as any
  command. `sofya wait-window`, `list-windows` and `capture-pane` only look, though a screen may show a secret.
- **A sandbox has to keep `~/.local/state/sofya` out.** A program that reaches the sockets there is outside of it.
- **`sofya --host` opens no door.** It's your ssh that gets into the other machine, or doesn't, and Sofya listens on no port, but for
  [the pages that you click on](#pages-of-another-machine).
  Whoever gets in there as you could already type in the windows there.
- **On a Mac, a window that a command by ssh opens or wakes belongs to the login on the screen.** `launchd` starts it there, so
  what runs in it finds the keychain of that login open and has the permissions that you gave Sofya there, which the ssh itself doesn't. The same
  ssh could already reach both by hand, with `launchctl` or by typing in a window. If a key of yours should get less than that, limit it in
  `authorized_keys`.
- Another user of the Mac can't: only you can enter that folder.

**What says that it's an agent may not be one.** Any output can have the codes by which an agent says how it is (OSC 7501), a file that you `cat` or what a `curl` brings
included. After an Enter of yours it can then have Sofya [call you](using.md#when-an-agent-needs-you) with a text of its choice, as it already could with a notification. A
click there only goes to that window.

**Nor may what looks like Claude Code's input box be one.** Sofya knows the box [by how it looks](using.md#scripts-and-agents), in a
program that said the name `claude-code` with those same codes. Output with both can keep `sofya type` waiting for a draft that isn't there, or
let it type where you have a line begun. That lasts only while the program that printed it is in front, and an ssh is one program,
whatever runs at its other end.

What a wait says is what the shell or the program there said. A program that wants to can print the same marks, and make a
command that failed look as one that did well: don't let `ended 0` decide something that matters about a program that you don't trust.

## Sofya on another machine

With a yes, the app puts [two programs](using.md#other-machines) on the machine at the end of your ssh. What it means:

- **It asks only after you typed `sofya` there,** at the keyboard, and the shell said that it knows of none, or after `sofya --host HOST` here, which
  any program that runs as you can start. Text on a screen brings no question by itself. Something there can still answer so when it has a Sofya, and all that a yes gives it are two programs that anybody can have.
- **It looks before it asks.** By then the app went there by the same ssh, and a few lines of shell said which machine that is, who you are, what
  Sofya it has and whether there's a place for one. That changes nothing there. What they said is what the question shows.
- **What you typed somewhere else brings none.** A prompt such as `me@box` has to be of the same user and machine as the ssh gets to, or the
  app says so and stops, as in a container there or after a `su`. It may be in the row above, as many themes have it. A prompt that says neither
  can't warn it.
- **Your yes is for that machine.** If another name, user, home or processor answers when it goes to put it there, nothing goes, and it says so.
- **A machine can lie about its name,** as it can about all the rest: the question says what the machine calls itself, and beside it the name that you gave
  to ssh, whose key is what tells one from another. Of what it says of itself there's only a name and a user, with a `?` for whatever isn't of a name.
- **They come from the app that you run,** where they were since it was built, and go by your ssh. Nothing is downloaded, here or there, so there's
  no other site to trust, and it works where the other machine has no way out.
- **They run there as your user,** with no service, and open no port. If you go there as root, that's root, as in any shell of that ssh.
  Each window has a socket in `~/.local/state/sofya`, which only that user can enter: who can use it could already type in your shells.
- **All of it or nothing.** That machine compares what came with its SHA-256, runs both programs once, and only then puts them in their place. What
  goes wrong before that, as a full disk, a home where nothing may run or a link that is cut, leaves what was there and takes away the
  rest. A machine that doesn't say which one it is within half a minute is given up, and a network that goes silent halfway after 10 minutes. Only a machine that goes down right then may keep a folder
  `~/.local/bin/.sofya.` and six letters, which the next time takes away. An update that fails between one program and the other says so, and the
  next time ends it.
- **Two apps that bring one at the same time take turns,** and the newer one stays, by a lock on that home (`flock`). Where a home can't be locked, as on
  some network disks, two in the same moment may leave it with the older one, or with one that the next app takes for somebody else's.
- **That yes counts for the next ones.** A newer app replaces what an app brought, never what came another way or was changed since,
  and never with something older. Remove the programs, and the next time it asks again.
- Whoever has that machine can change what's in it, these programs too, as with the shell that you type in. What they say gets no more
  from the app than what a program prints in an ssh.

`sofya --host HOST install` is the same with no question: you named the machine yourself.

## On Linux

A desktop on Wayland asks nothing in the name of Sofya, and no program sees the keys that another one gets. What differs from a Mac:

- **Whatever runs as you can type in any window,** as [above](#typing-in-other-windows).
- A question, as before a paste that would run, is a box of `kdialog` or `zenity`. With neither, nothing is asked and it's a no.
- A notification has what the program said, for as long as the desktop keeps it.
- **What you select is for the middle button at once,** with no key to copy it, as in other programs there. Whichever window you go to next can
  read it, as it can the clipboard, so don't select a password that you wouldn't copy.
- What the middle button pastes, and a text that you drag in, came from another program, and Sofya asks first where it would ask for any other
  paste. It takes at most 16 MB of text, and waits a second for it.
- To know that somebody records the screen or listens to a microphone, Sofya reads what PipeWire carries, by its `pw-dump`, and only
  when there's a notification to show. That lists each program with sound or video; Sofya looks for these two and keeps nothing.
- A program that opens an address for you gets the desktop's word that it may come to the front, once. The word that Sofya was started with goes to its
  own window, and no shell sees it.
- When a window closes, Sofya asks KDE whether you're logging out. It hears yes or no.
- The colors for KDE's title bar are in `~/.local/state/sofya/bar`, and the size of the letters in `font.json` beside it.

## A file for zsh

Sofya starts zsh with a file of its own, `~/.local/state/sofya/zsh/.zshenv`, before yours: it sets `ZDOTDIR` for that, puts it back
at once, and then zsh reads your files as always. It has zsh mark where each command begins and ends, with its code
(OSC 133), where its prompt is, when it wants the rest of a line, and whether a `!` brings back older commands. None of your files change, and what the shell starts sees nothing of it.

## A tab of another machine

A tab is [of another machine](using.md#other-machines) when you say so here: with `sofya --host`, or by typing `sofya` at the end of an ssh. That
machine can print what `sofya` prints, and say yes to it, so its word alone gets it nothing. Sofya goes there when the keys that you pressed in that
tab typed the command, on a line that you sent to that ssh a moment ago, or when a tab went there before by the same ssh. What it means:

- **An ssh that you only logged in by stays an ssh.** The machine at its end sees what you type and paste there, as in any terminal, and no more:
  a file is still its path here, a new tab is of here, and Sofya never connects to it by itself.
- **A machine where a tab went once is taken at its word from then on.** If somebody else takes it over, your next ssh to it can become its tab without
  you typing `sofya`. Then, as in any tab of it, a file or a picture that you paste or drop there goes there whole, a tab that you open from it
  begins there, its sessions are in the panel, and Sofya connects to it at each start for as long as it has a tab. The tab says which machine it's
  of, by the name that you typed for it.
- **A machine says itself which one it is,** by a word that it keeps, so that all its names and addresses are one machine. The word is no secret: each
  machine that has a tab hears the one of the machine where the app is. So a machine that Sofya knows is the one at the end of its own way, whoever
  else says the word. When a name that led to another machine says it, or what's reached through another machine does, Sofya goes to the machine by
  the way that it has, and says so if there's none right now: the tabs of that machine stay its own, and no way to it is learned from that.
- **A name that you call from here for the first time is the machine that has its word and its key.** ssh knows each machine by a key that no
  other machine has, and tells Sofya which one it took. With the word of a machine that Sofya knows and the same key, it's that machine, by another
  name or on another network. With that word and another key it's a new machine, with tabs of its own, whatever it says. If the key is of
  another kind, which ssh may take from the same machine by another name, Sofya goes to the machine that it knows by its own way instead. So is the true one, when
  another said its word before Sofya ever went there. Nothing is refused, and a name that a machine already has goes on being a name of it,
  with the key that it has now. Another spelling of a name is a name called for the first time too, as `me@cave` or `-p 22 cave` for `cave`.
- **Where ssh doesn't tell the key, such a name is taken at its word:** with an OpenSSH older than 8.5, where your `~/.ssh/config` has a
  `KnownHostsCommand` of its own for that host, which Sofya leaves alone, for a machine that Sofya only ever reached through another, and for one that it knew before it kept keys, until it goes
  there again by a name that it has. Then if somebody took over what is at that name, and it says that it's one of your machines, the tabs of
  that machine show it once that machine is away, under the name that you typed for it.
- **Where you go back to is where you were in this app.** A machine says when somebody was in each of its windows, and that picks the one to begin
  with when you go to that machine, and nothing else. When you leave a window you're in the last one where Sofya saw you, on any machine, by
  the clock of here.
- **A machine is heard at a pace,** which no machine of yours gets near: 500 messages a second for a window, not counting the pieces of a picture, 20 lines
  a second for its list, 1024 windows with 1 MB for all that it says of them, and 64 KB for a title or a notice. What's known of the machines is written down at 64 KB a second at
  most. One that sends more waits, and the app goes on. An answer counts only from the machine that was asked.
- What such a tab shows is what that machine sent, cell by cell, and not what a program printed here. Sofya keeps of it only what a screen can
  have: a size that a window has, a short text in each cell, a picture with the room that its size says and 512 MB for all of them. A machine that
  somebody took over can still keep the app busy with large screens while its tab shows. It can't run anything here, nor read anything.

## What another machine copies

A program there may [put text in your clipboard](using.md#what-you-copy-in-a-tab-of-another-machine) while its tab is the one that shows, as
any program in a terminal may, and nothing tells you. It never hears what was there. Out of sight it can't. Look at what you paste
into a shell.

## Files for another machine

What you paste or drop into a tab of another machine [goes there](using.md#in-a-tab-of-another-machine). Only you can begin that, with
`Command V`, a drop, or `Control V`, in a tab that is of that machine [because you said so](#a-tab-of-another-machine), and it has no way to ask for a file. What it means:

- **It says itself what runs there.** One that isn't honest could say Claude Code when it's an editor, and your `Control V` there would send the
  picture, or the picture files, in your clipboard, and nothing else. Don't open a tab on a machine that shouldn't have what you copy.
- **Only what a program gives as a file is one.** Any page can have you drag or copy a text that reads as the address of a file,
  `file:///home/you/secret`, and that is pasted as the text that it is.
- It also says where the file landed, and that text is pasted there, with no code that would do more than a paste.
- Sofya itself reads the file, so macOS may ask whether it can enter the folder where that is, such as Desktop.
- Whoever is root there, or logs in as you, can read the file for as long as it's there, which is a week.

## Pages of another machine

A Command click on `http://localhost:5173` in a tab of another machine [opens the page of that one](using.md#a-page-that-another-machine-has-for-itself).
Only your click does it, one port at a time, and that machine has no way to ask for it. It's what `ssh -L 5173:localhost:5173` does, and means the same:

- **The port is open to this machine alone,** never to the network. But all that runs here can use it, whoever
  runs it, and so can a site that you visit, as with any server on `localhost`. Sofya has the port, and not the ssh, which may go on for longer: it's closed
  with the last tab of that machine, and with Sofya, though it's killed.
- **To the browser it's `localhost`, as your own pages are.** Browsers keep cookies by the name and not by the port, so that machine gets those that
  pages of `localhost` here have left, and can change them: sign in to something there, and you may be signed out of the same thing here. What a page
  stores is by name and port, and stays after the port is gone: a later server of yours on the same one finds it, a service worker
  included.
- **To your own servers too.** Many that people develop with let any page of `localhost` read what they have, on whichever port it is, as
  [Vite does](https://vite.dev/config/server-options#server-cors) unless it's told otherwise. So while a page of that machine is open, it may read the source that such a server has here. Don't click
  in a tab of a machine that you don't trust.
- **What you click on is what somebody printed there,** and it may open any page of that machine, with any words after its address. Hold Command to read it first.
  Written as `localhost`, `127.0.0.1`, `[::1]` or `0.0.0.0` it never gets to a page of this machine: without a way there, nothing opens. Any other
  spelling, as `127.1` or `a.localhost`, is an address like all others, and the browser opens it as one of here.
- **What has a port here keeps it.** A Mac would give it to Sofya though a program listens on it, on every address, and what you or others open here would go to that machine. So Sofya
  looks first, and takes another. A server that you begin on the same port later may not hear what's for `localhost` until the tab is closed.

## Who records the screen

To make no noise in a recording, Sofya asks macOS whether some program takes the screen and whether one listens to a microphone. It hears yes or no,
takes neither, and needs no permission. macOS has no public way to ask the first, so Sofya uses a private one,
and goes on without it if it's ever gone. On Linux it goes [another way](#on-linux).

## What stays on the disk

The name, the folder and the command of each window are in `~/.local/state/sofya`, where only you can
enter, until the window ends. A password in the arguments of `sofya -e` is there too, and what `sofya -e`
began with runs again when that window wakes. What `sofya new-window -e NAME=VALUE` gives a command isn't
written down. The code that a window's command ended with stays for a day, with the number of the window and nothing else.
Which conversation of Claude Code you were at in a window is there too, by its number, with the options that
[Sofya knows](using.md#claude-code-where-you-left-it) and nothing else of that command line, until you're done with it. To know that,
Sofya reads the names and the beginning of the files in `~/.claude`, and what is said there goes nowhere.
What limited Claude Code from outside its options, such as a sandbox, a program that started it or a variable, isn't in the line that brings it
back: look before you press Enter.
What was sent here from another machine is in `files` there for a week.

## Images

A program may ask for an image by the name of its file, or of a piece of shared memory, as in Ghostty,
and one far away, over ssh, may too. It hears whether that worked, which tells it that the file is
there and how large it is, never what's in there. And it can have two things deleted, whether or not
they turn out to be images:

- a piece of shared memory that you can read, whatever it's called;
- a regular file in a temporary folder (`/tmp` or your own), if it says that the file is temporary and
  its path has `tty-graphics-protocol` anywhere, the names of its folders included.

## Less safe than in Ghostty

- **There is no secure keyboard entry.** Ghostty turns it on at a password prompt, so that no other
  app can read the keys. Here, an app that you allowed to monitor the keyboard (System Settings,
  Privacy & Security, Input Monitoring or Accessibility) reads what you type, passwords included.
