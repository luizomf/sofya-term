<p align="center">
  <picture>
    <source media="(prefers-reduced-motion: reduce)" srcset="docs/pictures/goes-on-still.webp">
    <img src="docs/pictures/goes-on.webp" width="838" alt="A candle burns in a terminal. Somebody clicks the red button and the window closes: “Window closed. Still running.” A click on Sofya Term in the Dock opens it again, and the candle, still burning, is much shorter.">
  </picture>
</p>

# Sofya Term

A terminal for macOS, and more recently Linux, made to work with AI agents. Close the window, and they keep going.

> **Alpha, built in the open,** and [ready to try](docs/install.md). I work on it every day, and a lot is still being tested. Something may
> break on your machine: if it does, [tell me](https://github.com/luizomf/sofya-term/issues). Here's
> [what it doesn't do yet](#what-it-keeps-and-what-it-doesnt-do).

An agent works for an hour. Meanwhile you close its tab, forget where another one was, or restart the computer. In Sofya each shell
runs in a server of its own, and the window only draws it: close it in the middle of the work, open it again, and the work is still going.
It calls you when an agent needs you, and an agent can use its windows as you do.

I started it on December 26, 2026, and agents have worked in it since that day. I direct, and Claude writes the code. It's open source,
under the MIT license.

<picture>
  <source media="(max-width: 600px)" srcset="docs/pictures/work-phone.webp">
  <img src="docs/pictures/work.webp" alt="An editor in the first of three tabs. A panel lists the windows of three machines, and a yellow dot marks the one where Claude Code waits for an answer.">
</picture>

## With agents

**You see all of them at once.** `Cmd+P` lists every window, on this machine and the others where you work, with a sign beside it: a ring that turns while an agent
works, a green check when it has answered, a yellow dot when it needs you. If you're somewhere else, [Sofya calls
you](docs/agents.md#when-an-agent-needs-you), and `Cmd+J` goes to the next one that waits.

**They go on without the window.** Close the tab, or quit and press Enter when Sofya asks: they keep working. An agent on another machine
goes on when the network drops or your laptop sleeps.

**The conversation comes back.** A restart of the computer ends whatever ran, and agents too. Go to the window where Claude Code was: the
command that resumes that conversation is already typed, and Enter runs it.

**An agent can use another window.** It types a command there, waits for the end and reads the output, while you go on in yours:

```sh
pane=$(sofya new-window -dP -F '#{pane_id}')   # a window out of sight: %17
sofya type -t $pane --enter 'just test'        # types it, waits, and prints: ended 1
sofya capture-pane -t $pane --output           # what the tests said
```

**So you can talk to one, and it runs the others.** [Paste one text and see it happen](docs/talk-to-one.md), with the agent that you already have.

The commands have tmux's names, which agents already know. Send yours to [the page for agents](docs/agents.md#for-the-agent). zsh, fish 4
and bash 5.1 need nothing for this, and [an older bash two lines](docs/agents.md#bash).

Claude Code has all of it today, with nothing to set up. Any other agent goes on without the window and can use the others. The signs and
the calls work with every program that [says how it's doing](docs/agents.md#any-other-agent), and the conversations of seven more come back too:
[what was tried with each](docs/agents.md#what-was-tried).

![Claude Code in a tab of another machine, asking whether it may edit a file](docs/pictures/agent.webp)

## Afraid of the terminal?

Maybe an agent sent you here, and you never asked for a terminal. Sofya is for you too:

- **Closed it by accident?** What was running still is, and `Shift+Cmd+T` brings the tab back, output and all. If nothing was running, you get a new
  shell in the same folder.
- **Your agent finished, or needs you?** Sofya calls you: a notification, and a mark on the tab. That's Claude Code today, and any other
  that [says how it's doing](docs/agents.md#any-other-agent).
- **Lost?** `Cmd+P` lists all that you have open, by name. Type a few letters and press Enter.

## Used to it?

I lived in tmux for years, and I still like it. But tmux is a second terminal between your program and the window, and
things get lost there: images, some keys, a search over the whole scrollback. Here there's only one. Sessions, windows and `Ctrl+B` come
from tmux, and the emulator inside is Ghostty's.

**Tabs can be other machines.** `ssh studio`, type `sofya` there, and the tab belongs to `studio`. It's one big tmux, whichever
machine you're on. Drop a file on the tab and it goes there. `Cmd`+click on its `localhost:5173` and the page opens here. If the
network drops, what runs there goes on. All it takes is your `ssh` key: if a Linux machine has no Sofya, the app offers to put it there.

**Any terminal shows your windows.** From a phone, or somebody else's machine, `ssh` home and type `sofya a`: the window opens
[right there](docs/using.md#in-any-other-terminal), as with `tmux attach`.

**Programs can draw images.** This is `kitten icat`, which comes with [kitty](https://sw.kovidgoyal.net/kitty/kittens/icat/). Any program that
uses [kitty's protocol](docs/using.md#images) can, such as `timg` and yazi:

![A sunset over hills and firs, drawn in the terminal by kitten icat, between one prompt and the next](docs/pictures/images.webp)

## Install

On a Mac with an Apple chip, or on Debian, Ubuntu or Fedora with Wayland, in a terminal:

```sh
curl -fsSL https://github.com/luizomf/sofya-term/releases/latest/download/install.sh | sh
```

[**Installing the alpha**](docs/install.md) says what that line does, and has the files for those who prefer to do it by hand.
Anything may change from one alpha to the next. An update may ask you to end your open shells first, and its notes say when.

Sofya sends nothing to anybody: no telemetry, no account, no check for updates. It only reaches other machines by your own `ssh`, and only those
that you name. [What goes out](docs/permissions.md#what-goes-out) has the details.

### Build it yourself

It takes a few minutes. On a Mac (macOS 13 or newer) you need [Rust](https://rustup.rs), [Homebrew](https://brew.sh)
and Xcode's command line tools (`xcode-select --install`). Then:

```sh
brew install cargo-about just zig              # Zig has to be 0.17
git clone https://github.com/luizomf/sofya-term
cd sofya-term
just app
mv target/Sofya.app /Applications/
```

On Linux it needs Wayland: it won't run on X11. [Sofya on Linux](docs/linux.md) has the steps, and what's missing there.

## The first keys

| Mac | Linux | |
| --- | --- | --- |
| `Cmd+T` | `Ctrl+Shift+T` | a new tab |
| `Cmd+P` | `Ctrl+Shift+P` | the panel: find any window, and go there |
| `Ctrl+B` `c` | the same | another window in this tab |
| `Cmd+W` | `Ctrl+Shift+W` | close the tab. What runs in it goes on |
| `Shift+Cmd+W` | `Ctrl+Shift+Alt+W` | end the shell, for good |
| `Cmd+Q` | `Ctrl+Shift+Q` | quit |

**Quitting asks first if something runs,** or if a window has no tab: Enter leaves everything running, and the other button ends it.
With nothing to ask, the shells end, as they do when the computer restarts. Their windows keep their name and folder, and get a new
shell when you go there: that's what Sofya calls sleep. The guide has [all the keys](docs/using.md#keys-and-mouse).

## What it keeps, and what it doesn't do

It writes down the name and folder of each window, the command that you began it with, if any, and which conversation with an agent was
in it. So keep passwords out of that command. What you type at a prompt and what programs print is only in memory.
[Permissions](docs/permissions.md) has the rest, with the one way in which it's [less safe than Ghostty](docs/permissions.md#less-safe-than-in-ghostty).

There are no splits yet: `Cmd+N` opens a second window to put beside the first. No other prefix than `Ctrl+B`, no remapping of
keys, no plugins, no ligatures, no Windows. You choose a [font and a theme](docs/settings.md). It has one user so far, me, on a Mac.
On Linux it was tried on Fedora with KDE.

## Why another terminal? Uai.

tmux keeps your shells, and Ghostty draws them. Sofya does both jobs, so it takes the place of the pair. If you're happy with one inside
the other, keep them. It has ideas from five programs that I like, and each does a lot that Sofya doesn't:

- **[tmux](https://github.com/tmux/tmux)** gave it sessions, windows, `Ctrl+B`, the names of the commands, and some fifteen years of
  my life. The ideas are theirs, after [GNU screen](https://www.gnu.org/software/screen/), which did it first, in 1987. The code was written
  from nothing, so the bugs are ours.
- **[Ghostty](https://ghostty.org)** is [the engine](https://lib.ghostty.org/vt/) that runs inside. It has splits, hundreds of
  themes, and many more people testing it.
- **[Rex](https://superlogical.com/rex)**, by the people behind Ghostty, gave it the agent that comes back in its window, and
  [the way programs say that they're done](https://mitchellh.com/writing/program-status-osc7501). It has apps for iPhone and iPad.
- **[Herdr TUI](https://herdr.dev/tui/)** gave it patience: after a refused `ssh`, Sofya waits longer and longer before it tries again, so nobody
  gets banned. It runs in the terminal you already have, with plugins, and on Windows too.
- **[OMXTerm](https://github.com/luizomf/omxterm)**, my terminal before this one, gave it its looks, from the tabs to the panel. It has splits, files
  and snippets, and it runs on Windows too. I didn't make it alone: [ruscher](https://github.com/ruscher),
  [Gabriel Albuquerque Alencar](https://github.com/Gaalbu), [Francisco Juan](https://github.com/Juan-Severiano),
  [Jay](https://github.com/jay23606) and [MayurK-cmd](https://github.com/MayurK-cmd) wrote parts of it.

Thank you, all five, and tmux most of all. Many more people have work in here: [thanks to them too](docs/thanks.md).

## More

[Using Sofya](docs/using.md) · [agents](docs/agents.md) · [on Linux](docs/linux.md) · [settings](docs/settings.md) · [permissions](docs/permissions.md) ·
[how it works, and why](docs/design.md) · [building and testing](docs/developing.md) · [thanks](docs/thanks.md) · [a security problem](SECURITY.md)

MIT License, © 2026 Luiz Otávio Miranda. Code that came from another project says so where it is, and [`licenses`](licenses) has
the notices.
