//! The shell, its terminal and the windows on it, in one thread that sleeps in `poll`
//! until one of them has something to say.

use std::{
    env,
    ffi::OsString,
    io::{self, ErrorKind, Read},
    iter, mem,
    os::unix::net::UnixListener,
    thread,
    time::{Duration, Instant},
};

use libghostty_vt::{
    Terminal,
    color::{PaletteIndex, Rgb as VtRgb},
    effect::OnPtyWrite,
    key::Encoder,
    mode::Mode,
    terminal::ScrollViewport,
};
use pty_process::blocking::{Command, Pty, open};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
};
use toyterm_wire::{Colors, Reply, Request, Rgb, Size};

use crate::{
    Outcome,
    guest::{Guest, write_some},
    keys::encode,
    screen::Camera,
};

/// The fastest a window is given frames: past this, nobody sees the difference.
const FRAME: Duration = Duration::from_millis(8);
/// A program that says "don't draw yet" and dies must not freeze the window.
const LONGEST_HOLD: Duration = Duration::from_secs(1);
const SCROLLBACK_LINES: usize = 30_000;

/// Until the command ends.
pub fn run(listener: &UnixListener, command: &[OsString]) -> Outcome<()> {
    let mut guests = vec![];
    let (size, colors) = first_window(listener, &mut guests)?;

    let (pty, pts) = open()?;
    fcntl_setfl(&pty, fcntl_getfl(&pty)? | OFlags::NONBLOCK)?;
    pty.resize(pty_size(size))?;
    let mut child = program(command).spawn(pts)?;
    Session::new(pty, size, &colors, guests)?.run(listener)?;
    // Closing the PTY sent it a SIGHUP; if it doesn't care, nobody waits for it.
    thread::spawn(move || child.wait()).join().map_err(|_| "the shell could not be waited for")??;
    Ok(())
}

/// Nothing starts before there's a window, whose size is the program's from its first moment.
fn first_window(listener: &UnixListener, guests: &mut Vec<Guest>) -> Outcome<(Size, Colors)> {
    loop {
        let mut waiting = vec![PollFd::new(listener, PollFlags::IN)];
        waiting.extend(guests.iter().map(|guest| PollFd::new(&guest.stream, guest.waiting_for())));
        sleep(&mut waiting, None)?;
        drop(waiting);
        welcome(listener, guests);
        let mut found = None;
        for mut guest in mem::take(guests) {
            // Only the first request: the session hears the others.
            match guest.listen().and_then(|()| guest.request()) {
                Ok(Some(Request::Attach { size, colors, .. })) if found.is_none() => {
                    guest.attached = Some(Instant::now());
                    guests.insert(0, guest);
                    found = Some((size, *colors));
                }
                Ok(_) => guests.push(guest),
                Err(_) => {} // it left
            }
        }
        if let Some(found) = found {
            return Ok(found);
        }
    }
}

fn welcome(listener: &UnixListener, guests: &mut Vec<Guest>) {
    while let Ok((stream, _)) = listener.accept() {
        guests.extend(Guest::new(stream));
    }
}

fn sleep(waiting: &mut [PollFd<'_>], timeout: Option<Duration>) -> io::Result<()> {
    let timeout = timeout.map(|timeout| Timespec::try_from(timeout).unwrap_or_default());
    match poll(waiting, timeout.as_ref()) {
        Ok(_) | Err(rustix::io::Errno::INTR) => Ok(()),
        Err(error) => Err(error.into()),
    }
}

fn program(command: &[OsString]) -> Command {
    let shell = || env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into());
    let mut program = match command {
        [] => Command::new(shell()).arg("-l"),
        [name, arguments @ ..] => Command::new(name).args(arguments),
    };
    // An app opened from the desktop starts in / and without a locale.
    if env::current_dir().is_ok_and(|dir| dir.parent().is_none())
        && let Some(home) = env::home_dir()
    {
        program = program.current_dir(home);
    }
    if ["LANG", "LC_ALL", "LC_CTYPE"].iter().all(|name| env::var_os(name).is_none()) {
        program = program.env("LC_CTYPE", "UTF-8");
    }
    program.env("TERM", "xterm-256color").env("COLORTERM", "truecolor").env("TERM_PROGRAM", "toyterm")
}

fn pty_size(size: Size) -> pty_process::Size {
    let [width, height] = size.cell;
    pty_process::Size::new_with_pixel(
        size.rows,
        size.cols,
        size.cols.saturating_mul(width),
        size.rows.saturating_mul(height),
    )
}

/// Answers to a program's questions (where is the cursor? who are you?), until they are written.
#[derive(Default)]
struct Replies(Vec<u8>);

impl OnPtyWrite for Replies {
    fn on_pty_write(&mut self, _: &Terminal<'_>, data: &[u8]) {
        self.0.extend_from_slice(data);
    }
}

struct Session {
    pty: Pty,
    terminal: Terminal<'static>,
    camera: Camera,
    encoder: Encoder<'static>,
    guests: Vec<Guest>,
    /// Bytes on their way to the program.
    outgoing: Vec<u8>,
    /// Spent on output since the last frame.
    parsing: Duration,
    /// Something changed since the last frame.
    stale: bool,
    held_since: Option<Instant>,
    next_frame: Instant,
}

impl Session {
    fn new(pty: Pty, size: Size, colors: &Colors, guests: Vec<Guest>) -> Outcome<Self> {
        let mut terminal = Terminal::new(size.cols, size.rows)?;
        // Whichever limit comes first wins, and the default one for bytes holds a few hundred lines.
        terminal.set_scrollback_max_bytes(Some(usize::MAX))?;
        terminal.set_scrollback_max_lines(SCROLLBACK_LINES)?;
        terminal.set_default_mode(Mode::GRAPHEME_CLUSTER, true)?;
        terminal.enable_default_cursor_blink(true)?;
        terminal.vt_write(b"\x1b[0 q"); // the default takes effect when the cursor is reset
        terminal.register_effects(Replies::default())?.with_on_pty_write()?;
        let mut session = Self {
            pty,
            terminal,
            camera: Camera::new()?,
            encoder: Encoder::new()?,
            guests,
            outgoing: vec![],
            parsing: Duration::ZERO,
            stale: true,
            held_since: None,
            next_frame: Instant::now(),
        };
        session.paint(colors)?;
        Ok(session)
    }

    fn run(&mut self, listener: &UnixListener) -> Outcome<()> {
        let mut buffer = vec![0; 64 * 1024];
        self.serve(&vec![true; self.guests.len()])?;
        loop {
            let (from_shell, knocking, talking) = self.sleep(listener)?;
            if knocking {
                welcome(listener, &mut self.guests);
            }
            self.serve(&talking)?;
            if from_shell && !self.listen(&mut buffer)? {
                return Ok(());
            }
            write_some(&mut self.pty, &mut self.outgoing)?;
            self.show()?;
        }
    }

    /// Returns whether the shell has output (or is gone), whether someone is at the door, and
    /// which guests can be read or written.
    fn sleep(&self, listener: &UnixListener) -> io::Result<(bool, bool, Vec<bool>)> {
        let mut shell = PollFlags::IN;
        shell.set(PollFlags::OUT, !self.outgoing.is_empty());
        let mut waiting = vec![PollFd::new(&self.pty, shell), PollFd::new(listener, PollFlags::IN)];
        waiting.extend(self.guests.iter().map(|guest| PollFd::new(&guest.stream, guest.waiting_for())));
        let due = self.stale && self.guests.iter().any(Guest::ready);
        sleep(&mut waiting, due.then(|| self.wait_for_frame()))?;
        let gone = PollFlags::HUP | PollFlags::ERR;
        let stirred = |index: usize| !waiting[index].revents().is_empty();
        let from_shell = waiting[0].revents().intersects(PollFlags::IN | gone);
        Ok((from_shell, stirred(1), (2..waiting.len()).map(stirred).collect()))
    }

    /// How long until a window may be shown what changed.
    fn wait_for_frame(&self) -> Duration {
        let now = Instant::now();
        let held = self.held_since.map_or(Duration::ZERO, |since| LONGEST_HOLD.saturating_sub(now - since));
        held.max(self.next_frame.saturating_duration_since(now))
    }

    /// Reads what the shell printed, for at most one frame. False when it's gone.
    fn listen(&mut self, buffer: &mut [u8]) -> Outcome<bool> {
        let started = Instant::now();
        loop {
            match self.pty.read(buffer) {
                Ok(0) => return Ok(false),
                Ok(read) => {
                    let arrived = Instant::now();
                    self.terminal.vt_write(&buffer[..read]);
                    self.parsing += arrived.elapsed();
                }
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                // Linux says EIO, not end of file, when the last program closes the PTY.
                Err(error) if error.raw_os_error() == Some(rustix::io::Errno::IO.raw_os_error()) => return Ok(false),
                Err(error) => return Err(error.into()),
            }
            self.stale = true;
            if started.elapsed() > FRAME {
                break;
            }
        }
        let held = self.terminal.mode(Mode::SYNC_OUTPUT)?;
        self.held_since = held.then(|| self.held_since.unwrap_or(started));
        self.outgoing.append(&mut self.terminal.effect_handler_mut::<Replies>()?.0);
        Ok(true)
    }

    /// Hears the guests that stirred, and forgets the ones that left.
    fn serve(&mut self, stirred: &[bool]) -> Outcome<()> {
        // Someone who just came in isn't among those `poll` told about.
        let stirred = stirred.iter().copied().chain(iter::repeat(false));
        for (mut guest, stirred) in mem::take(&mut self.guests).into_iter().zip(stirred) {
            if stirred {
                let mut heard = guest.flush().and_then(|()| guest.listen()).and_then(|()| guest.request());
                while let Ok(Some(request)) = heard {
                    self.answer(&mut guest, request)?;
                    heard = guest.request();
                }
                if heard.is_err() {
                    continue;
                }
            }
            self.guests.push(guest);
        }
        let shown = self.guests.iter().filter_map(|guest| guest.attached).max();
        self.guests.retain(|guest| guest.attached.is_none() || guest.attached == shown);
        Ok(())
    }

    fn answer(&mut self, guest: &mut Guest, request: Request) -> Outcome<()> {
        let typed = self.outgoing.len();
        match request {
            Request::Attach { size, colors, .. } => {
                guest.attached = Some(Instant::now());
                guest.fresh = true;
                self.paint(&colors)?;
                self.resize(size)?;
            }
            Request::Key(key) => encode(&mut self.encoder, &self.terminal, key, &mut self.outgoing)?,
            Request::Text(text) => self.outgoing.extend_from_slice(text.as_bytes()),
            Request::Resize(size) => self.resize(size)?,
            Request::Scroll(lines) => {
                self.terminal.scroll_viewport(ScrollViewport::Delta(isize::try_from(lines)?))?;
                self.stale = true;
            }
        }
        if self.outgoing.len() > typed {
            self.terminal.scroll_viewport(ScrollViewport::Bottom)?;
            self.stale = true;
        }
        Ok(())
    }

    fn resize(&mut self, size: Size) -> Outcome<()> {
        self.pty.resize(pty_size(size))?;
        self.terminal.resize(size.cols, size.rows, size.cell[0].into(), size.cell[1].into())?;
        self.held_since = None;
        self.stale = true;
        Ok(())
    }

    fn paint(&mut self, colors: &Colors) -> Outcome<()> {
        let mut palette = self.terminal.default_color_palette()?;
        for (index, color) in (0..).zip(colors.palette) {
            palette.set(PaletteIndex(index), vt(color));
        }
        self.terminal
            .set_default_fg_color(Some(vt(colors.foreground)))?
            .set_default_bg_color(Some(vt(colors.background)))?
            .set_default_cursor_color(Some(vt(colors.cursor)))?
            .set_default_color_palette(Some(palette))?;
        Ok(())
    }

    /// Sends the window what changed, if it's time and it took the last one.
    fn show(&mut self) -> Outcome<()> {
        if !self.stale || !self.wait_for_frame().is_zero() {
            return Ok(());
        }
        let Some(window) = self.guests.iter_mut().find(|guest| guest.ready()) else { return Ok(()) };
        let mut update = self.camera.shoot(&self.terminal, window.fresh)?;
        update.parsing = mem::take(&mut self.parsing);
        window.fresh = false;
        self.stale = false;
        self.next_frame = Instant::now() + FRAME;
        let _ = window.tell(&Reply::Update(update)); // if it's gone, the next `poll` says so
        Ok(())
    }
}

const fn vt([r, g, b]: Rgb) -> VtRgb {
    VtRgb { r, g, b }
}
