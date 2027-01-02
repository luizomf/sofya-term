# Thanks

Sofya is young, and most of what's good in it is older. This is who we owe, and for what.

## tmux 💜

[tmux](https://github.com/tmux/tmux) comes before everybody. Nicholas Marriott began it in 2007, and with it you can close a
terminal and lose nothing. Sessions, windows, `Ctrl+B`, `attach`, `capture-pane`, `send-keys`, `#{pane_id}`: whoever knows tmux finds the way here, and
agents do too, since they learned it there. We took its ideas and its words, and none of its code. Without tmux there would be no Sofya.
Thank you, from the heart.

Before it there was [GNU screen](https://www.gnu.org/software/screen/), by Oliver Laumann and Carsten Bormann, in 1987. It did this first.

## What Sofya is made of

Their code runs in Sofya. A few files of ours were also translated from Ghostty's, and say so. The notices are in [`licenses`](../licenses), and
in the app.

- **[Ghostty](https://ghostty.org)**, by Mitchell Hashimoto and many others: the emulator inside, [libghostty-vt](https://lib.ghostty.org/vt/). How letters are
  measured and fitted, and how the path of a dropped file is written, are translated from its code. When we don't know how something should
  behave, we do what Ghostty does.
- **[libghostty-rs](https://github.com/Uzaaft/libghostty-rs)**, by Uzair Aftab and Leah Amelia Chen: that emulator, for Rust.
- **[Highway](https://github.com/google/highway)**, **[simdutf](https://github.com/simdutf/simdutf)**, **[uucode](https://github.com/jacobsandlund/uucode)**,
  **[Wuffs](https://github.com/google/wuffs)** and **[Björn Höhrmann's UTF-8 decoder](https://bjoern.hoehrmann.de/utf-8/decoder/dfa/)**: what the emulator itself is
  built on.
- **[Nerd Fonts](https://www.nerdfonts.com)**: the table that says how each icon fits its cell, by way of Ghostty.
- **[Rust](https://www.rust-lang.org)** and **[Zig](https://ziglang.org)**: the languages of Sofya and of the emulator. **[musl](https://musl.libc.org)** is the C library
  in the programs that go to a Linux server.
- **[wgpu](https://github.com/gfx-rs/wgpu)** paints, and **[winit](https://github.com/rust-windowing/winit)** brings the windows, the keys and the mouse.
- **[objc2](https://github.com/madsmtm/objc2)**, by Mads Marquart, and **[core-foundation-rs](https://github.com/servo/core-foundation-rs)**, by the people of Servo: how Rust
  talks to a Mac.
- **[Fontations](https://github.com/googlefonts/fontations)** reads what a font says of itself.
- **[gtk-rs](https://gtk-rs.org)**: the way to the system's own **[Pango](https://www.gtk.org/docs/architecture/pango)** and
  **[Cairo](https://www.cairographics.org)**, which find and draw the letters on Linux.
- **[wayland-rs](https://github.com/smithay/wayland-rs)**, **[Smithay's toolkit](https://github.com/smithay/client-toolkit)** and
  **[sctk-adwaita](https://github.com/PolyMeilex/sctk-adwaita)**: the clipboard on Wayland, and a title bar where the desktop draws none.
- **[rustix](https://github.com/bytecodealliance/rustix)**, **[libc](https://github.com/rust-lang/libc)** and **[pty-process](https://git.tozt.net/pty-process)**: the
  way to the system, and to the terminal that each shell gets.
- **[Serde](https://serde.rs)** and **[postcard](https://github.com/jamesmunns/postcard)**: what's written to the disk, and what the window and the server say to each other.
- **[image](https://github.com/image-rs/image)**, **[png](https://github.com/image-rs/image-png)**, **[compact_str](https://github.com/ParkMyCar/compact_str)**, **[memmap2](https://github.com/RazrFalcon/memmap2-rs)**,
  **[bytemuck](https://github.com/Lokathor/bytemuck)**, **[pollster](https://github.com/zesterer/pollster)** and **[unicode-rs](https://github.com/unicode-rs)**: small, and each does one
  thing well.

They bring others with them. `licenses/crates.txt`, inside the app, has every one with its authors.

## What Sofya speaks

- **[OSC 7501](https://mitchellh.com/writing/program-status-osc7501)**, by Mitchell Hashimoto: how a program says that it works, needs you or is done. Half of what
  Sofya does for agents begins there.
- **[Semantic prompts](https://gitlab.freedesktop.org/Per_Bothner/specifications/blob/master/proposals/semantic-prompts.md)** (OSC 133), by Per Bothner: where
  each command begins and ends, and how it went.
- **[kitty](https://sw.kovidgoyal.net/kitty/)**, by Kovid Goyal: the protocols for [images](https://sw.kovidgoyal.net/kitty/graphics-protocol/) and for
  [the keyboard](https://sw.kovidgoyal.net/kitty/keyboard-protocol/).
- **[xterm](https://invisible-island.net/xterm/)**: what every terminal says it is, this one too.

## An idea, or a fact

- [Rex](https://superlogical.com/rex), [Herdr TUI](https://herdr.dev/tui/) and [OMXTerm](https://github.com/luizomf/omxterm): [the README](../README.md#why-another-terminal-uai) says what
  each gave, and who wrote OMXTerm.
- [WezTerm](https://wezterm.org): the tab of a command that failed stays, and one that went well closes.
- [vi](https://docs-archive.freebsd.org/44doc/usd/12.vi/paper-1.html), by Bill Joy: `H`, `J`, `K` and `L` for left, down, up and right. The
  [ADM-3A](https://en.wikipedia.org/wiki/ADM-3A) by Lear Siegler, a terminal of 1976, had the arrows on those keys, and [Vim](https://www.vim.org) brought
  them to us.
- [iTerm2](https://iterm2.com), [Chromium](https://www.chromium.org) and [LLDB](https://lldb.llvm.org): a call to macOS that they rely on too. By it a shell keeps
  its permissions when the window is gone.
- [Bash's manual](https://www.gnu.org/software/bash/manual/): how to begin a shell with a file of ours and leave yours as they are.
- [GTK](https://www.gtk.org): how far a page goes on after the fingers leave a touchpad.
- [Fira Code](https://github.com/tonsky/FiraCode), [JetBrains Mono](https://www.jetbrains.com/lp/mono/) and [JuliaMono](https://juliamono.netlify.app): the letters that Sofya looks for
  on your computer. It brings none.
- Dostoevsky: the name and the icon come from Sonya, in *Crime and Punishment*.

Something of yours is in here and not on this page? [Say so](https://github.com/luizomf/sofya-term/issues), and it will be.
