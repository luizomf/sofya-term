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

## A file for zsh

Sofya starts zsh with a file of its own, `~/.local/state/sofya/zsh/.zshenv`, before yours: it sets `ZDOTDIR` for that, puts it back
at once, and then zsh reads your files as always. It has zsh mark where each command begins and ends, with its code
(OSC 133), and where its prompt is. None of your files change, and what the shell starts sees nothing of it.

## What stays on the disk

The name, the folder and the command of each window are in `~/.local/state/sofya`, where only you can
enter, until the window ends. A password in the arguments of `sofya -e` is there too, and what `sofya -e`
began with runs again when that window wakes. What `sofya new-window -e NAME=VALUE` gives a command isn't
written down. The code that a window's command ended with stays for a day, with the number of the window and nothing else.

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
