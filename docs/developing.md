# Building, testing and measuring

## Build

On a Mac, and [on Linux](linux.md#install) what its page says:

- Rust, by [rustup](https://rustup.rs), which gets the version in `rust-toolchain.toml` by itself
- Zig 0.17, `cargo-about` and `just`: `brew install cargo-about just zig`
- Xcode's command line tools: `xcode-select --install`

```sh
just app                 # target/Sofya.app, in about three minutes the first time
tools/build.sh           # only the programs, in target/release
```

The first build downloads the source of libghostty-vt from ghostty.org and checks its hash.

What `just app` makes says its commit in `sofya --version`, with `-dirty` when a file isn't as in that commit. A copy outside an Applications folder
has sessions of its own, so what you build doesn't touch the shells of the app that you use. On Linux that's a copy in a folder named
`target`.

## Change something

[CLAUDE.md](../CLAUDE.md) says where things go and what the code should be like. It's for people as much as for agents.

```sh
just setup               # once: the tools, by brew, and a hook that runs `just check` before each push
just check               # format, lints, tests, licenses, spelling and secrets
just fix                 # what can be fixed by itself
```

On a Mac the tests know which letter comes from which font: `brew install --cask font-fira-code-nerd-font font-jetbrains-mono`.

`just check` runs on both systems, and each leaves out what only the other has. After a change to `window/src/system.rs`, `typeface.rs` or
`linux/`, run it on both. These are slower, and have their moment:

| | When |
| --- | --- |
| `just test-far` | after a change to `relay.rs`, `come.rs`, `far.rs`, `talk.rs` or `far/`: a real `ssh` to a container, with its link cut |
| `just test-desktop` | after a change to `linux/`: the app in a KWin that nobody sees |
| `just test-linux` | the servers, the list and the commands, in Docker |
| `just test-packages` | what `just packages` made, installed in each Debian, Ubuntu and Fedora that it's for |
| `just test-kits` | what the app puts on other machines, on each system people have there |
| `just test-slow` | with your tmux and vim, 200 MB of output, and 500 waits of each kind |
| `just test-agents` | after a change to `turn.rs`, `resume.rs` or `panes/src/agents/`, and every week: [each agent in the real Sofya](#the-agents-as-they-are-this-week) |

What keys and commands do to the tabs is tested in the app itself (`window/tests/tabs`), with a window that never reaches the screen:
`hide.m` is loaded into the app, hides it and types. Its other machines are folders, and `machines.c` stands for `ssh`.

For letters, run `bench/letters.zsh` here and in another terminal, side by side. `python3 bench/widths.py FILE` says where the cursor ends after
each character: diff two terminals.

## The agents, as they are this week

Agents change every week, and Sofya's signs are only as true as what each of them says of itself. `just test-agents` installs each one at its
current version, the newest that is a week old, and has it work in the real Sofya on Linux: it asks whether to trust the folder, starts, works,
answers, gets two Enters that begin nothing, asks before a command, goes on, is stopped, fails, ends its turn with a command still running and
with another agent still at work, and comes back after its shell died. For each step it prints how the agent truly was beside what Sofya showed:

```
Codex 0.180.0
  starts            at rest                   idle
  works             works                     working
  asks              asks                      blocked permission
  leaves a command  answered, a command runs  done
  back              its shell died            came back
```

It takes Docker and some fifteen minutes, and costs nothing: a made-up model (`tools/agents/model.py`) answers, and only when the round says so,
which is how the round knows how the agent truly is. Each agent runs in a container with no network, no key and none of your folders.

What installs an agent is somebody else's program, and it runs as root in a container of its own, behind a wall (`tools/agents/wall.py`): it
reaches the internet, but no private address, no network that your machine is in and nothing by IPv6, and has no right to change that. What
answers on a public address stays open to it, as to anybody: also the one of your router, or of a machine that only your VPN reaches by a
route wider than a /16. Names are resolved by 1.1.1.1 and 8.8.8.8, since your own resolver is often your router, so a network that blocks
those can't install. Each run first tries the wall itself, and `just test-agents --wall` does only that, in seconds.

`tools/agents/tried.json` has the version of each that was tried last, and what is accepted though it isn't right, with the reason, such as an
agent that says nothing of its failures. When anything else differs, the command names the agent, both versions and the step, and fails:

```
Not as it was when last tried:
Codex 0.180.0 → 0.181.0, asks: asks, and Sofya showed `working`. Before: `blocked permission`
```

Then mend Sofya, or accept it in `tried.json` with its reason, and [say so](agents.md#what-was-tried) where people read it. With `--accept` it
writes the new versions there for the agents whose signs are as before, `--as-tried` takes the versions of that file, to try a change of yours
against what is known, and a name or more tries only those: `just test-agents --built codex pi`, where `--built` keeps the Linux build that is
there. A new agent is an entry in `tools/agents/agents.py`, with the files that point it at the model.

## Measure

```sh
just bench sofya sofya-tabs ghostty
```

It opens each terminal with a window of the same size, runs the same things in it, and reads the memory and the CPU time of its processes from
outside: still, with a blinking cursor, printing 1 GB, with a full scrollback, and one minute later. `sofya-tabs` does it in one of ten
tabs, and `sofya-splits` in one of four splits, which macOS asks once to allow, since it presses keys. The numbers go to
`bench/results.jsonl`, and what got worse since the last run is marked. Keep the window visible and the machine quiet.

Two more measures run if you name a program for each: `FILM="…"` for one that draws 30 times a second, and `TERMBENCH=…` for a benchmark with
scenes.

`bench/replay.py` replays recorded output frame by frame and times how the terminal keeps up. `sofya --pace FILE` logs when it drew each
frame, and what parsing and painting took.

[Releasing](releasing.md) says how a build gets to those who don't make their own.
