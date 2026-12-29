# Building, testing and measuring

## Build

On a Mac it takes the following, and [on Linux](linux.md#install) what its page says:

- Rust, by [rustup](https://rustup.rs), which gets the version in `rust-toolchain.toml` by itself.
- [Zig](https://ziglang.org/download/) 0.17, which `brew install zig` has today.
- Xcode's command line tools (`xcode-select --install`).

The first build downloads the source of libghostty-vt from ghostty.org, checks its hash and compiles it.

```sh
cargo build --release    # both programs, which stay side by side in target/release
just app                 # target/Sofya.app, with both in it; takes `brew install just`, and `just setup` once
```

What `just app`, `just packages` and `just rpm` make says its commit too, as in `sofya 0.1.0 (29bd557)`, with `-dirty` when a file isn't as in that commit.

A copy outside an Applications folder has sessions of its own, so what you build doesn't touch the shells of
the app that you use. On Linux that's what is in a folder named `target`.

## Test

To change something, start with [CLAUDE.md](../CLAUDE.md): it's for people as much as for agents.

```sh
just setup                      # once: the tools, and the hook that checks before each push
just check                      # format, lints, tests, licenses, spelling and secrets
just test-slow                  # with the tmux and vim that are installed, 200 MB of output, and 500 waits of each kind
just test-desktop               # on Linux: the app itself, in a KWin that nobody sees
just test-linux                 # the servers, the list and the commands, in Docker
just test-packages              # what `just packages` made, in a clean container of each Debian, Ubuntu and Fedora that it's for
just test-kits                  # what the app puts on other machines, on each system that people have there, and that a failure leaves nothing
just test-far                   # the commands and the tabs of other machines: a real ssh to a container, and its link cut
bench/letters.zsh               # in this terminal and in another, side by side
python3 bench/widths.py FILE    # where the cursor ends after each character: diff two terminals
```

In `just check` a script stands in for ssh, and a folder for the other machine. It can't show what a real sshd does with
its pipes, nor a link that goes silent: after a change to `relay.rs`, `come.rs`, `far.rs` or `talk.rs`, or to what the app has under `far/`, run `just test-far` too. It prints how long the first
screen and a key take. On a Mac it also goes through each way that two or three machines may be around a tab, with an sshd of its own, open
only to this machine, for the container to come back by.

On a Mac the tests know which letter comes from which font, and take FiraCode Nerd Font and JetBrains Mono: `brew install --cask
font-fira-code-nerd-font font-jetbrains-mono`, if you have neither.

`just check` runs on both systems, and each leaves out what only the other has: after a change to `window/src/system.rs`, `typeface.rs` or what is in
`linux/`, run it on both, and `just test-desktop` on Linux. That one has a desktop, a bus and a home of its own, types and clicks there, and looks at what comes of it.

What keys and commands do to the tabs is tested in the app itself (`window/tests/tabs`), with a window that never
reaches the screen: `hide.m`, beside it, is loaded into the app, hides it and types. Its other machines are folders, and `machines.c` stands for ssh.

## Measure

```sh
FILM="film --loop" TERMBENCH=path/to/termbench just bench sofya sofya-tabs ghostty
```

It opens each terminal with a window of the same size, runs the same things in it, and reads the
memory and the CPU time of its processes from outside: still, with a blinking cursor, printing
1 GB, with a full scrollback, with a program that draws 30 times a second, with the scenes of
a benchmark, and one minute later. Those two programs are yours, and optional. The numbers go to
`bench/results.jsonl`, and what got worse since the last run is marked. The window must stay
visible, and the machine quiet. `sofya-tabs` does it in one of ten tabs, with a shell in each of
the others.

`bench/replay.py` replays recorded output frame by frame and times how the terminal keeps
up. `--pace FILE` logs when sofya drew each frame, and what parsing and painting took.

## Release

[Releasing](releasing.md) says how a build gets to those who don't make their own.
