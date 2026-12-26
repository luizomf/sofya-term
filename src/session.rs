//! The shell and its terminal, on a thread of their own.
//!
//! One thread owns the PTY and the emulator and sleeps in `poll` until either the shell
//! or the window has something for it. The window gets a [`Frame`], at most one per
//! `FRAME`, and a nudge to look at it.

use std::{
    env,
    ffi::OsString,
    io::{self, ErrorKind, Read, Write},
    mem,
    os::unix::net::UnixStream,
    process::Child,
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        mpsc::{self, Receiver, Sender},
    },
    thread,
    time::{Duration, Instant},
};

use libghostty_vt::{Terminal, effect::OnPtyWrite, key::Encoder, mode::Mode, terminal::ScrollViewport};
use pty_process::blocking::{Command, Pty, open};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
};

use crate::{
    frame::{Camera, Frame},
    keys::{KeyPress, encode},
};

pub type Outcome<T> = Result<T, Box<dyn std::error::Error>>;

/// The fastest the window is asked to paint, about 120 times a second.
const FRAME: Duration = Duration::from_millis(8);
/// A program that says "don't draw yet" and dies must not freeze the window.
const LONGEST_HOLD: Duration = Duration::from_secs(1);
const SCROLLBACK_LINES: usize = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    pub cols: u16,
    pub rows: u16,
    /// One cell, in physical pixels.
    pub cell: [u16; 2],
}

/// What the window asks of the session.
#[derive(Debug)]
pub enum Request {
    Key(KeyPress),
    /// Text an input method composed, such as an accented letter.
    Text(String),
    Resize(GridSize),
    /// Lines to move through the history, up being negative.
    Scroll(isize),
}

/// What the session tells the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Nudge {
    NewFrame,
    Closed,
}

/// The window's end of the shell.
#[derive(Clone, Debug)]
pub struct Session {
    frame: Arc<Mutex<Frame>>,
    requests: Sender<Request>,
    bell: Arc<UnixStream>,
}

impl Session {
    /// Starts `command`, or the user's shell if it's empty. `nudge` runs on the session's thread.
    pub fn start(command: &[OsString], size: GridSize, nudge: impl Fn(Nudge) + Send + 'static) -> Outcome<Self> {
        let (pty, pts) = open()?;
        pty.resize(pty_size(size))?;
        fcntl_setfl(&pty, fcntl_getfl(&pty)? | OFlags::NONBLOCK)?;
        let child = program(command).spawn(pts)?;

        let (bell, doorbell) = UnixStream::pair()?;
        bell.set_nonblocking(true)?;
        doorbell.set_nonblocking(true)?;
        let (requests, inbox) = mpsc::channel();
        let frame = Arc::new(Mutex::new(Frame::default()));

        let session = Self { frame: Arc::clone(&frame), requests, bell: Arc::new(bell) };
        thread::Builder::new().name("session".into()).spawn(move || {
            let ended = Worker::new(pty, size, frame).and_then(|mut worker| worker.run(&inbox, &doorbell, &nudge));
            if let Err(error) = ended {
                eprintln!("toyterm: {error}");
            }
            hang_up(child);
            nudge(Nudge::Closed);
        })?;
        Ok(session)
    }

    pub fn send(&self, request: Request) {
        // Both fail only when the session is over, and a full pipe is already ringing.
        let _ = self.requests.send(request);
        let _ = (&*self.bell).write(&[0]);
    }

    pub fn frame(&self) -> MutexGuard<'_, Frame> {
        self.frame.lock().unwrap_or_else(PoisonError::into_inner)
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

/// Closing the PTY already sent the shell a SIGHUP; this only collects it.
fn hang_up(mut child: Child) {
    thread::spawn(move || child.wait());
}

fn pty_size(size: GridSize) -> pty_process::Size {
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

struct Worker {
    pty: Pty,
    terminal: Terminal<'static>,
    camera: Camera,
    encoder: Encoder<'static>,
    frame: Arc<Mutex<Frame>>,
    /// Bytes on their way to the program.
    outgoing: Vec<u8>,
    /// Spent on bytes since the last frame.
    parsing: Duration,
    /// Something changed since the last frame.
    stale: bool,
    held_since: Option<Instant>,
    next_frame: Instant,
}

impl Worker {
    fn new(pty: Pty, size: GridSize, frame: Arc<Mutex<Frame>>) -> Outcome<Self> {
        let mut terminal = Terminal::new(size.cols, size.rows)?;
        // Whichever limit comes first wins, and the default one for bytes holds a few hundred lines.
        terminal.set_scrollback_max_bytes(Some(usize::MAX))?;
        terminal.set_scrollback_max_lines(SCROLLBACK_LINES)?;
        terminal.set_default_mode(Mode::GRAPHEME_CLUSTER, true)?;
        terminal.enable_default_cursor_blink(true)?;
        terminal.vt_write(b"\x1b[0 q"); // the default takes effect when the cursor is reset
        terminal.register_effects(Replies::default())?.with_on_pty_write()?;
        Ok(Self {
            pty,
            terminal,
            camera: Camera::new()?,
            encoder: Encoder::new()?,
            frame,
            outgoing: vec![],
            parsing: Duration::ZERO,
            stale: true,
            held_since: None,
            next_frame: Instant::now(),
        })
    }

    /// Until the shell closes its side.
    fn run(&mut self, inbox: &Receiver<Request>, mut doorbell: &UnixStream, nudge: &impl Fn(Nudge)) -> Outcome<()> {
        let mut buffer = vec![0; 64 * 1024];
        loop {
            let (from_shell, rung) = self.sleep(doorbell)?;
            if rung {
                while matches!(doorbell.read(&mut buffer), Ok(1..)) {}
                for request in inbox.try_iter() {
                    self.serve(request)?;
                }
            }
            if from_shell && !self.listen(&mut buffer)? {
                return Ok(());
            }
            self.speak()?;
            if self.stale && self.wait_for_frame().is_zero() {
                let mut frame = self.frame.lock().unwrap_or_else(PoisonError::into_inner);
                self.camera.shoot(&self.terminal, &mut frame)?;
                frame.parsing = mem::take(&mut self.parsing);
                drop(frame);
                self.stale = false;
                self.next_frame = Instant::now() + FRAME;
                nudge(Nudge::NewFrame);
            }
        }
    }

    /// Returns whether the shell has output (or is gone) and whether the window rang.
    fn sleep(&self, doorbell: &UnixStream) -> io::Result<(bool, bool)> {
        let mut shell = PollFlags::IN;
        shell.set(PollFlags::OUT, !self.outgoing.is_empty());
        let mut waiting = [PollFd::new(&self.pty, shell), PollFd::new(doorbell, PollFlags::IN)];
        let timeout = self.stale.then(|| Timespec::try_from(self.wait_for_frame()).unwrap_or_default());
        match poll(&mut waiting, timeout.as_ref()) {
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
        let gone = PollFlags::HUP | PollFlags::ERR;
        Ok((waiting[0].revents().intersects(PollFlags::IN | gone), !waiting[1].revents().is_empty()))
    }

    /// How long until the window may be shown what changed.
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

    fn serve(&mut self, request: Request) -> Outcome<()> {
        let typed = self.outgoing.len();
        match request {
            Request::Key(press) => encode(&mut self.encoder, &self.terminal, &press, &mut self.outgoing)?,
            Request::Text(text) => self.outgoing.extend_from_slice(text.as_bytes()),
            Request::Resize(size) => {
                self.pty.resize(pty_size(size))?;
                self.terminal.resize(size.cols, size.rows, size.cell[0].into(), size.cell[1].into())?;
                self.held_since = None;
                self.stale = true;
            }
            Request::Scroll(lines) => {
                self.terminal.scroll_viewport(ScrollViewport::Delta(lines))?;
                self.stale = true;
            }
        }
        if self.outgoing.len() > typed {
            self.terminal.scroll_viewport(ScrollViewport::Bottom)?;
            self.stale = true;
        }
        Ok(())
    }

    /// Writes what the PTY has room for; `poll` says when there's more.
    fn speak(&mut self) -> io::Result<()> {
        while !self.outgoing.is_empty() {
            match self.pty.write(&self.outgoing) {
                Ok(written) => drop(self.outgoing.drain(..written)),
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SMALL: GridSize = GridSize { cols: 20, rows: 4, cell: [10, 20] };

    fn start(script: &str) -> Session {
        let command = ["/bin/sh", "-c", script].map(OsString::from);
        Session::start(&command, SMALL, |_| ()).unwrap()
    }

    /// Waits for `wanted` to be on the screen, as a person would.
    fn see(session: &Session, wanted: &str) {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let screen: String =
                session.frame().cells.iter().map(|cell| if cell.text.is_empty() { " " } else { &cell.text }).collect();
            if screen.contains(wanted) {
                return;
            }
            assert!(Instant::now() < end, "{wanted:?} never came, the screen says {screen:?}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn the_program_starts_with_the_size_of_the_window() {
        see(&start("stty size; sleep 5"), "4 20");
    }

    #[test]
    fn a_resize_reaches_the_program_and_the_screen() {
        let session = start("trap 'stty size' WINCH; echo ready; while :; do sleep 0.05; done");
        see(&session, "ready");
        session.send(Request::Resize(GridSize { cols: 30, rows: 6, ..SMALL }));
        see(&session, "6 30");
        let frame = session.frame();
        assert_eq!((frame.cols, frame.cells.len()), (30, 180));
    }

    #[test]
    fn typing_reaches_the_program() {
        let session = start("read -r line; echo \"got <$line>\"; sleep 5");
        session.send(Request::Text("olá\r".into()));
        see(&session, "got <olá>");
    }

    #[test]
    fn a_program_that_asks_who_we_are_gets_an_answer() {
        see(&start("stty raw -echo; printf '\\033[c'; head -c 5 | tr '\\033' E; sleep 5"), "E[?62");
    }

    #[test]
    fn more_typing_than_the_pty_holds_neither_blocks_nor_gets_lost() {
        let session = start("stty raw -echo; echo ready; sleep 0.3; head -c 200000 | wc -c; sleep 5");
        see(&session, "ready");
        session.send(Request::Text("x".repeat(200_000)));
        see(&session, "200000");
    }

    #[test]
    fn what_scrolled_away_is_still_there() {
        let session = start("echo first; seq 5000; sleep 5");
        see(&session, "5000");
        session.send(Request::Scroll(-1_000_000));
        see(&session, "first");
    }

    #[test]
    fn a_held_frame_waits_for_the_program_to_let_go() {
        let session = start(
            "printf 'before\\033[?2026h'; sleep 0.3; printf ' half'; sleep 0.3; printf ' whole\\033[?2026l'; sleep 5",
        );
        thread::sleep(Duration::from_millis(450));
        assert!(!session.frame().cells.iter().any(|cell| cell.text == "h"), "a half-drawn screen was shown");
        see(&session, "before half whole");
    }

    #[test]
    fn the_window_hears_that_the_shell_left() {
        let (tell, heard) = mpsc::channel();
        let _session =
            Session::start(&["/usr/bin/true".into()], SMALL, move |nudge| tell.send(nudge).unwrap()).unwrap();
        assert_eq!(heard.iter().last(), Some(Nudge::Closed));
    }
}
