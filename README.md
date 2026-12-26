# toyterm

A toy terminal: one window, one shell, text on the GPU. It exists to answer what a small
native terminal costs in memory and CPU, and whether it's pleasant to build.

It has colors, styles, wide characters, emoji, scrollback (the wheel), resizing, dead keys
and input methods, and Option as Alt on the left. It has no copy and paste, mouse reporting,
tabs, settings or themes.

## Run

It needs Rust 1.96 and Zig 0.17 (`brew install rustup zig`). The first build downloads the
source of libghostty-vt from ghostty.org, checks its hash and compiles it.

```sh
cargo run --release                         # your shell
cargo run --release -- -e vim notes.txt     # something else
cargo run --release -- --font-size 15
cargo run --release -- --shot window.ppm    # save a picture after two seconds, and leave
```

Only tried on macOS on Apple silicon. Nothing in the code should stop Linux.

## How it works

| File | What it does |
| --- | --- |
| `session.rs` | A thread that owns the PTY and the emulator, and publishes frames |
| `frame.rs` | What the screen looks like: plain data |
| `keys.rs` | Key presses, in the bytes programs expect |
| `glyphs.rs` | Characters, drawn once into a texture |
| `painter.rs` | A frame, in one draw call |
| `window.rs` | The window, and when to draw |

[libghostty-vt](https://lib.ghostty.org/vt/) does the terminal part, through
[libghostty-rs](https://github.com/Uzaaft/libghostty-rs). winit, wgpu and cosmic-text do
the rest.

Memory on a Mac depends mostly on *when* it draws. Metal's driver keeps over 200 MB ready for
an app that keeps drawing, and lets go about a second after it stops. Hence a cursor that
stops blinking 10 seconds after the last key, and no GPU copies in an ordinary frame.

## Test

```sh
cargo test
cargo clippy --all-targets
```

## Measure

`bench/measure.py` opens a terminal, runs the same workload inside it and reads the memory
and CPU time of its processes from outside. The window must stay visible.

```sh
python3 bench/measure.py toyterm "$PWD/target/release/toyterm" -- \
    "$PWD/target/release/toyterm" -e "{run}"
```

`bench/replay.py` replays recorded output frame by frame and times how the terminal keeps
up. `--pace FILE` logs when toyterm drew each frame, and what parsing and painting took.

## License

[GNU Affero General Public License](LICENSE), version 3 or any later one. Code that came
from another project says so where it is, with its own notice.
