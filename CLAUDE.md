# Sofya Term

> Strangers read all of this, history included, and an old commit can't be taken back. Write every
> commit, comment and issue for them: generic names, no personal context, no machine names or home
> paths.

A terminal that stays: a server keeps the shell and the screen, a window draws them. Close the
window and what was running goes on. A black screen and good letters come before any feature, and
the bar is Ghostty, in how it looks and in what it costs.

## Working here

```sh
just setup    # once in a new clone: the tools, and the hook that runs `just check` before a push
just check    # everything a push needs: format, lints, tests, licenses, spelling, secrets
just fix      # what can be fixed by itself
just app      # builds target/Sofya.app
just bench    # memory, CPU and speed: `just bench sofya ghostty` puts them side by side
```

A copy outside an Applications folder, or on Linux in `target`, has sessions of its own (`sofya-dev`, or wherever `SOFYA_STATE_DIR` says),
so nothing you try ends or shows the shells of the app you use.

It runs on a Mac and on Linux, and `just check` on one doesn't compile what is for the other.

Many copies can check at once, each in a worktree of its own: they share no port, no folder and no build, and
need no lock. With 16 cores, eight take a third longer than one. A test that fails only then found something: see what really
happened before it waits any longer. In a new worktree on a Mac, `cp -cRp <another one>/target .` first saves most of the first
build and of its disk. Never point two at one target: the tests run the server that is beside them.

Cargo runs the tests by `tools/fence.sh`, with an empty home, and they fail when something is written there: a test gives what it starts
a home of its own, or one started by hand writes in yours. On a Mac they are also killed when they open the Desktop, the Documents or
the Downloads of whoever runs them, or macOS would ask that person, once for each build. So a test that says "killed" went where none
should.
To try a build with your own home, or a program in it, start it by hand with `tools/fence.sh PROGRAM`.

`just check` is there to help you. It's as strict as we could make it because a machine can point
at the file and line the moment something looks doubtful, and you keep your attention for the
design. Run it often, and read what it says as a colleague's note: it's usually right about the
code, so fix the code.

When it's wrong here, say so in the code: `#[expect(lint, reason = "...")]` on the smallest piece
that needs it. The server and `wire` are stricter still, since a panic there takes the shell with
it. When a rule keeps asking for worse code, turn it off in `Cargo.toml`, with the reason
beside it.

Found a bug the checks let through? The fix brings the check that would have caught it, so that it
can't come back unnoticed.

A change that somebody can see or type comes with its doc in the same commit: `docs/using.md`, `docs/agents.md` for what agents get, and
for a command its line in `cli/src/every.txt`, its page in `cli/src/commands.txt`, and a line in `cli/src/usage.txt` only if it's one of the few that
`sofya --help` shows, which has to fit in a screen. Start from what they want to do, for someone who has never seen it.
A doc says what somebody does with it; an edge case goes in the test or the comment.

## Where things go

| Crate | What it does |
| --- | --- |
| `wire` | what the two programs say to each other |
| `server` | the shell, the emulator, and how keys are written for programs |
| `window` | letters, theme, keyboard, mouse and GPU |
| `panes` | the list of windows, awake or asleep, and how one wakes, sleeps and ends |
| `cli` | the commands: `sofya ls`, `sofya new-window` and the others. In `attach/`, the window that `sofya attach` draws in any terminal. `paint.rs` has the few colors of what a command prints, and nothing else writes one |
| `responsible`, `app`, `canvas`, `insert`, `kernel`, `notify`, `wayland` | the calls to the system that need unsafe code, which the others forbid. `wayland` is for Linux alone, and all the others but `kernel` for a Mac |

In `window`, `chrome.rs` has what surrounds the terminal: the title bar, the tabs and the handle that
moves the window. `layout.rs` says where the terminal is among all that, and whatever has to know asks there; `block.rs` has the
border and the light of what stands beside something else, a terminal or the panel. `dots.rs` has the dots over a window and over each of its shells, `header.rs` what comes
under those with the mouse, `line.rs` the line between two shells while it moves, `carry.rs` where a shell lands that the mouse carries, and `figures.rs` small drawings made of lines. Where each tab is and how it looks is in `row.rs`, only numbers, and `label.rs`
writes the titles. `strip.rs` has the status line, with the windows of a session. The painter gets a scene and some marks to put over it, rectangles and images, and
knows of none of these. What programs show with the Kitty protocol is a `Picture` in the code, and
`pictures.rs` draws it. A window has what its tabs share, such as the fonts; `tab.rs` has what belongs to one
session, `group.rs` the shells that show together as one window (`window/splits.rs` has the keyboard and the mouse among them), `view.rs` what belongs to one shell, and `saved.rs` what's written down of the tabs for the next time.

`window.rs` takes each event to whoever has the keyboard or the mouse, and shows what came of it: a new behaviour
begins in the file of what behaves. `search.rs` has the bar that looks for something, from its keys to what it asks
the server, `naming.rs` the names typed for a session or a window, and `sending.rs` what's pasted into a tab of another machine and has
to go there first. All are tested with no window.

The panel with every session is in `panel.rs`: its keys and its mouse. In `panel/`, `rows.rs` has what it lists and
where the cursor goes, `find.rs` the search, `folders.rs` where a session could begin, `ago.rs` how long something has been so, `menu.rs` what the right button offers, and `look.rs`
where each thing is and its marks, with `look/card.rs` for what only a panel beside the terminal has, and for a search that finds nothing, and `look/menu.rs` for the menu. `recent.rs` and
`look/recent.rs` have the card that lists the windows by their last use while Control stays down. Nothing in it waits: what may take long, such as a disk, answers later, as an event of the app.
What it does to the window around it, such as taking the keyboard and some of the width, is in `window/panel.rs`.

`kit.rs` has the three buttons that a Mac's title bar has, for a new tab, a split at the right and the panel beside the terminal: the bar is the system's, so the buttons are
too, and no terminal gives them room. `menu.rs` has the menus of a Mac. What gets a key or a letter after Control B gets a line there too, or a reason not to, and a test asks for it.

What the window asks of the system goes by `system.rs`, and letters by `typeface.rs`: these are a Mac's, and `linux/` has files with the
same names in them. Something new that only a system can do gets a function in both, even if one of them does nothing.

The app outlives its windows: `app.rs` has them all, and grants the `Wish` that one asks for. `door.rs` hears from a
`sofya` that somebody types, and `build.rs` knows when a new build took the place of the one that runs. `calls.rs` decides when an agent is
reason to call the user, with no window and no clock.

What a feature does to the window around it goes in `window/<feature>.rs`, and to the app in `app/<feature>.rs`, each in an `impl` of
its own. Shells that come beside others are in `app/splitting.rs`, and those that leave in `app/closing.rs`. What a window is, and how its
shells share the room, is in `panes/src/splits.rs`, and every change of it in `panes/src/moves.rs`; the commands for it are in `cli/src/split.rs`. `window.rs` and `app.rs` keep what all the features share.

The split is held by the compiler: the server can't draw, and the window can't parse. When
something seems to need both, it's usually a new message in `wire`.

What Sofya knows of one agent alone, such as Claude Code, is in its file in `panes/src/agents/`, and nowhere else: the others
ask `panes/src/agents.rs`, which says what such a file holds.

## Taste

- When it's unclear how something should behave, do what Ghostty does. If that has a cost in
  security, `docs/permissions.md` says so, in the same commit: what is open, why, and what it means.
- Simple first. Small functions with names that say what they do, and the standard library before
  a dependency.
- The user chooses a font and a theme. Everything else is ours to get right.
- Letters are judged on a screen, by eye, at native size: `bench/letters.zsh` here and in Ghostty,
  side by side.
- A claim about speed or memory comes with a number from `just bench`.
