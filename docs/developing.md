# Building, testing and measuring

## Build

It takes a Mac, because Core Text draws the letters, and:

- Rust, by [rustup](https://rustup.rs), which gets the version in `rust-toolchain.toml` by itself.
- [Zig](https://ziglang.org/download/) 0.17, which `brew install zig` has today.
- Xcode's command line tools (`xcode-select --install`).

The first build downloads the source of libghostty-vt from ghostty.org, checks its hash and compiles it.

```sh
cargo build --release    # both programs, which stay side by side in target/release
just app                 # target/Sofya.app, with both in it; takes `brew install just`, and `just setup` once
```

The server and the commands run on Linux too, without the window: `cargo build --release -p sofya-server -p sofya-cli`, and
`sofya-cli` goes in the `PATH` as `sofya`, with `sofya-server` beside it.

A copy outside an Applications folder has sessions of its own, so what you build doesn't touch the shells of
the app that you use.

## Test

To change something, start with [CLAUDE.md](../CLAUDE.md): it's for people as much as for agents.

```sh
just setup                      # once: the tools, and the hook that checks before each push
just check                      # format, lints, tests, licenses, spelling and secrets
just test-slow                  # with the tmux and vim that are installed, 200 MB of output, and 500 waits of each kind
just test-linux                 # the servers, the list and the commands, in Docker
just test-far                   # the commands and the tabs of other machines: a real ssh to a container, and its link cut
bench/letters.zsh               # in this terminal and in another, side by side
python3 bench/widths.py FILE    # where the cursor ends after each character: diff two terminals
```

In `just check` a script stands in for ssh, and a folder for the other machine. It can't show what a real sshd does with
its pipes, nor a link that goes silent: after a change to `relay.rs`, `come.rs`, `far.rs` or `talk.rs`, or to what the app has under `far/`, run `just test-far` too. It prints how long the first
screen and a key take. On a Mac it also goes through each way that two or three machines may be around a tab, with an sshd of its own, open
only to this machine, for the container to come back by.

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
