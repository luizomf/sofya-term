//! `sofya attach` in a terminal that isn't Sofya's: a PTY with an emulator at its other end, which draws what comes and
//! answers as a terminal does. What it shows is compared, cell by cell, with what the server sends to a window.

#![expect(clippy::panic, clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    env,
    fs::{self, DirBuilder},
    io::{ErrorKind, Read as _, Write as _},
    os::{
        fd::{AsFd as _, OwnedFd},
        unix::{fs::DirBuilderExt as _, net::UnixStream},
    },
    path::{Path, PathBuf},
    process::Child,
    sync::atomic::{AtomicU32, Ordering},
    thread,
    time::{Duration, Instant},
};

use pty_process::blocking::{Command, Pty};
use rustix::{
    fs::{OFlags, fcntl_getfl, fcntl_setfl},
    process::{Pid, Signal, kill_process},
    termios::{Termios, tcgetattr},
};
use sofya_panes::{List, Pane, Shape, Side, Spot, Start};
use sofya_wire::{Colors, Frame, Inbox, Reply, Request, Rgb, Size, pack};

mod candle;
mod colors;
mod ends;
mod keys;
mod links;
mod look;
mod programs;
mod screen;
mod tmux;
mod windows;

use screen::{Emulator, Seen};

const PATIENCE: Duration = Duration::from_secs(30);
/// The beginning of the notice that another window has the shell. The rest may not fit.
const TAKEN: &str = "open in";
static OUTERS: AtomicU32 = AtomicU32::new(0);
const MOMENT: Duration = Duration::from_millis(5);
const SIZE: [u16; 2] = [80, 24];
/// Stands for the shell where the command was typed. It stays after the command ends, since a Mac takes the terminal
/// from everybody once its first program is gone.
const SHELL: &str =
    r#"sh -c 'echo $$ > "$OUTER.pid"; exec "$0" "$@"' "$0" "$@"; echo $? > "$OUTER.code"; exec sleep 1000"#;
/// A locale that every system has: a new Ubuntu has no other. With none, `less` takes accented letters for binary.
const LANG: &str = if cfg!(target_os = "macos") { "en_US.UTF-8" } else { "C.UTF-8" };
/// Colors that nobody has as defaults, so that a program that assumes its own is found out.
const FOREGROUND: Rgb = [201, 202, 203];
const BACKGROUND: Rgb = [21, 22, 33];
const CURSOR: Rgb = [250, 120, 10];

struct Home {
    folder: PathBuf,
    list: List,
}

impl Home {
    fn new(name: &str) -> Self {
        // Short, since the path of a socket has at most 104 bytes.
        let folder = PathBuf::from("/tmp").join(format!("sofya-at-{name}-{}", std::process::id()));
        DirBuilder::new().mode(0o700).create(&folder).unwrap();
        let folder = folder.canonicalize().unwrap();
        let list = List::at(&folder).unwrap();
        Self { folder, list }
    }

    /// A window with a plain shell, or with this command.
    fn open(&self, session: &str, command: &[&str]) -> u32 {
        self.open_with(&server(), session, command)
    }

    fn open_with(&self, server: &Path, session: &str, command: &[&str]) -> u32 {
        let pane = |_: &[Pane]| {
            Ok::<_, std::io::Error>(Pane {
                session: session.into(),
                folder: Some(self.folder.clone()),
                ..Pane::default()
            })
        };
        let pane = self.list.add(pane).unwrap();
        self.start(server, &pane, command);
        pane.number
    }

    fn start(&self, server: &Path, pane: &Pane, command: &[&str]) {
        self.start_in("/bin/sh", server, pane, command);
    }

    fn start_in(&self, shell: &str, server: &Path, pane: &Pane, command: &[&str]) {
        let path = env::var_os("PATH").unwrap_or_default();
        let variables = [
            ("HOME", self.folder.as_os_str()),
            ("SHELL", shell.as_ref()),
            ("PATH", path.as_os_str()),
            ("LANG", LANG.as_ref()),
            ("HISTFILE", "/dev/null".as_ref()), // a history would be written while the folder is being removed
            ("PS1", "$ ".as_ref()),
            ("SOFYA_STATE_DIR", self.folder.as_os_str()),
        ];
        let environment = variables.map(|(name, value)| (name.into(), value.into()));
        let command: Vec<_> = command.iter().map(Into::into).collect();
        let how = Start { command: &command, environment: Some(&environment), size: Some(SIZE), from_afar: false };
        self.list.start_with(server, pane, how).unwrap();
    }

    /// Types `sofya attach` in a terminal of this size, as after an ssh.
    fn attach(&self, target: &str, size: [u16; 2]) -> Outer {
        self.type_with(&["attach", "-t", target], size, |command| command)
    }

    fn type_with(&self, line: &[&str], size: [u16; 2], prepare: impl FnOnce(Command) -> Command) -> Outer {
        self.type_in(env!("CARGO_BIN_EXE_sofya-cli"), line, size, prepare)
    }

    fn type_in(&self, program: &str, line: &[&str], size: [u16; 2], prepare: impl FnOnce(Command) -> Command) -> Outer {
        let (pty, pts) = sofya_kernel::open_pty().unwrap();
        fcntl_setfl(&pty, fcntl_getfl(&pty).unwrap() | OFlags::NONBLOCK).unwrap();
        pty.resize(pty_process::Size::new(size[1], size[0])).unwrap();
        let own = self.folder.join(format!("outer{}", OUTERS.fetch_add(1, Ordering::Relaxed)));
        let mut command = Command::new("/bin/sh").args(["-c", SHELL, program]).args(line).current_dir(&self.folder);
        for name in ["TMUX", "SOFYA_PANE", "SOFYA_LIST", "COLORTERM", "NO_COLOR"] {
            command = command.env_remove(name);
        }
        let command = command
            .env("SOFYA_STATE_DIR", &self.folder)
            .env("HOME", &self.folder)
            .env("SHELL", "/bin/sh")
            .env("SSH_CONNECTION", "127.0.0.1 1 127.0.0.1 22")
            .env("OUTER", &own)
            .env("TERM", "xterm-256color");
        let tty = pts.as_fd().try_clone_to_owned().unwrap();
        let before = tcgetattr(&tty).unwrap();
        let child = {
            let _turn = sofya_kernel::alone();
            prepare(command).spawn(pts).unwrap()
        };
        Outer {
            pty: Some(pty),
            tty,
            before,
            child,
            own,
            emulator: Emulator::new(size),
            log: vec![],
            is_deaf: false,
            pace: None,
        }
    }

    /// What the server sends to a window of this size, which takes the shell from any other.
    fn frame(&self, pane: u32, size: [u16; 2]) -> Frame {
        self.frame_of(pane, size, [8, 16])
    }

    /// With cells of this size, in pixels.
    fn frame_of(&self, pane: u32, [cols, rows]: [u16; 2], cell: [u16; 2]) -> Frame {
        let mut window = self.window(pane);
        window.ask(&Request::Attach { size: Size { cols, rows, cell }, colors: Box::new(colors()) });
        while window.frame.cols != cols || window.frame.rows().len() != usize::from(rows) {
            window.step();
        }
        window.frame
    }

    fn window(&self, pane: u32) -> Window {
        let stream = self.list.knock(pane).unwrap().unwrap();
        stream.set_read_timeout(Some(PATIENCE)).unwrap();
        let mut window = Window { stream, inbox: Inbox::default(), frame: Frame::default() };
        window.ask(&Request::Hello(self.list.version(pane).unwrap().unwrap()));
        window
    }

    fn wait_until(&self, what: &str, done: impl Fn() -> bool) {
        let end = Instant::now() + PATIENCE;
        while !done() {
            assert!(Instant::now() < end, "it never came to {what}: {:?}", self.list.read());
            thread::sleep(MOMENT);
        }
    }

    /// Waits until this file, written by a program in a window, is as wanted.
    fn wait_for(&self, file: &str, done: impl Fn(&str) -> bool) -> String {
        let end = Instant::now() + PATIENCE;
        loop {
            let said = fs::read_to_string(self.folder.join(file)).unwrap_or_default();
            if done(&said) {
                return said;
            }
            assert!(Instant::now() < end, "it never came to that: {said:?}");
            thread::sleep(MOMENT);
        }
    }

    /// Waits until this terminal shows what the server has. Another window takes the shell to ask for that, and Enter
    /// brings it back here, so the program notices nothing.
    fn compare(&self, pane: u32, outer: &mut Outer, what: &str) {
        let end = Instant::now() + PATIENCE;
        let begun = outer.log.len().saturating_sub(1 << 14);
        loop {
            outer.settle();
            let seen = outer.emulator.see();
            let wanted = Seen::of(&self.frame(pane, outer.emulator.size));
            outer.until("it's told that another has it", |outer| outer.words().contains(TAKEN));
            outer.say(b"\r");
            outer.until("it's back", |outer| !outer.words().contains(TAKEN));
            let differences = seen.compare(&wanted);
            if differences.is_empty() {
                return;
            }
            assert!(
                Instant::now() < end,
                "{what}: {} differ\n{}\n{seen}\n---\n{wanted}\n{}",
                differences.len(),
                differences[..differences.len().min(12)].join("\n"),
                outer.log[begun..].escape_ascii()
            );
        }
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        for pane in self.list.read().unwrap_or_default() {
            let _ = self.list.sleep(pane.number);
        }
        let _ = fs::remove_dir_all(&self.folder);
    }
}

fn server() -> PathBuf {
    let server = PathBuf::from(env!("CARGO_BIN_EXE_sofya-cli")).with_file_name("sofya-server");
    assert!(server.exists(), "build it first: cargo build -p sofya-server");
    server
}

/// The emulator's colors, which it also reports when asked.
fn colors() -> Colors {
    let palette = std::array::from_fn(|index| {
        let level = u8::try_from(index).unwrap() * 9;
        [40 + level, 90 + level / 2, 200 - level]
    });
    Colors { foreground: FOREGROUND, background: BACKGROUND, cursor: CURSOR, palette }
}

/// Takes the place of the app's window, and shows nothing.
struct Window {
    stream: UnixStream,
    inbox: Inbox,
    frame: Frame,
}

impl Window {
    fn ask(&mut self, request: &Request) {
        let mut bytes = vec![];
        pack(request, &mut bytes).unwrap();
        self.stream.write_all(&bytes).unwrap();
    }

    fn step(&mut self) {
        match self.inbox.take().unwrap() {
            Some(Reply::Screen(screen)) => self.frame.apply(*screen),
            Some(Reply::Pixels { picture, size, pixels }) => self.frame.collect(picture, size, &pixels),
            Some(_) => {}
            None => assert!(self.inbox.fill(&mut self.stream).unwrap(), "the server left"),
        }
    }
}

struct Outer {
    pty: Option<Pty>,
    /// The side of the program, kept open to see how it was left.
    tty: OwnedFd,
    before: Termios,
    child: Child,
    /// The files of this one begin with this path.
    own: PathBuf,
    emulator: Emulator,
    log: Vec<u8>,
    is_deaf: bool,
    /// As with a slow link: the most bytes that it takes in a millisecond, when that one began, and how many it has
    /// taken.
    pace: Option<(usize, Instant, usize)>,
}

impl Outer {
    fn pump(&mut self) -> bool {
        let Some(pty) = &mut self.pty else { return false };
        let mut bytes = vec![0; 1 << 16];
        if let Some((pace, since, taken)) = &mut self.pace {
            let millis = usize::try_from(since.elapsed().as_millis()).unwrap();
            bytes.truncate((millis * *pace).saturating_sub(*taken).min(256));
            if bytes.is_empty() {
                return false;
            }
        }
        let read = match pty.read(&mut bytes) {
            Ok(read) => read,
            Err(error) if error.kind() == ErrorKind::WouldBlock => 0,
            Err(_) => 0, // the program is gone
        };
        if let Some((.., taken)) = &mut self.pace {
            *taken += read;
        }
        self.log.extend_from_slice(&bytes[..read]);
        let answers = self.emulator.take(&bytes[..read]);
        if !self.is_deaf {
            self.say(&answers);
        }
        read > 0
    }

    fn say(&mut self, bytes: &[u8]) {
        let mut left = bytes;
        let end = Instant::now() + PATIENCE;
        while !left.is_empty() {
            match self.pty.as_mut().unwrap().write(left) {
                Ok(written) => left = &left[written..],
                Err(error) if error.kind() == ErrorKind::WouldBlock => {
                    assert!(Instant::now() < end, "it reads nothing");
                    thread::sleep(MOMENT);
                }
                Err(error) => panic!("{error}"),
            }
        }
    }

    fn text(&self) -> String {
        self.emulator.see().to_string()
    }

    /// The screen as words in one line, since a notice wraps where it has to.
    fn words(&self) -> String {
        self.text().split_whitespace().collect::<Vec<_>>().join(" ")
    }

    fn until(&mut self, what: &str, mut done: impl FnMut(&Self) -> bool) {
        let end = Instant::now() + PATIENCE;
        loop {
            for _ in 0..64 {
                if !self.pump() {
                    break;
                }
            }
            if done(self) {
                return;
            }
            assert!(
                Instant::now() < end,
                "it never came to this: {what}, with {} bytes\n{}",
                self.log.len(),
                self.text()
            );
            thread::sleep(MOMENT);
        }
    }

    fn see(&mut self, text: &str) {
        self.until(text, |outer| outer.text().contains(text));
    }

    /// Waits until nothing has come for a while.
    fn settle(&mut self) {
        let mut last = Instant::now();
        while last.elapsed() < Duration::from_millis(150) {
            if self.pump() {
                last = Instant::now();
            } else {
                thread::sleep(MOMENT);
            }
        }
    }

    fn resize(&mut self, size: [u16; 2]) {
        self.emulator.resize(size);
        self.pty.as_ref().unwrap().resize(pty_process::Size::new(size[1], size[0])).unwrap();
    }

    fn signal(&self, signal: Signal) {
        kill_process(self.client().unwrap(), signal).unwrap();
    }

    fn client(&self) -> Option<Pid> {
        Pid::from_raw(fs::read_to_string(self.own.with_extension("pid")).ok()?.trim().parse().ok()?)
    }

    fn end(&mut self) -> Option<i32> {
        let mut code = None;
        let own = self.own.with_extension("code");
        self.until("its end", |_| {
            code = fs::read_to_string(&own).ok().and_then(|code| code.trim().parse().ok());
            code.is_some()
        });
        code
    }
}

impl Outer {
    /// Fails unless the next shell finds the terminal as it was.
    fn check_clean(&mut self, how: &str) {
        // The kernel sets this flag by itself, until somebody reads.
        let own = rustix::termios::LocalModes::PENDIN;
        let is_same = |now: &Termios| {
            (now.local_modes - own, now.input_modes, now.output_modes, now.control_modes)
                == (
                    self.before.local_modes - own,
                    self.before.input_modes,
                    self.before.output_modes,
                    self.before.control_modes,
                )
        };
        let end = Instant::now() + PATIENCE;
        while !is_same(&tcgetattr(&self.tty).unwrap()) {
            assert!(Instant::now() < end, "after {how}: {:?}, and not {:?}", tcgetattr(&self.tty), self.before);
            thread::sleep(MOMENT);
        }
        self.settle();
        let left = self.emulator.is_left();
        assert!(left.is_empty(), "after {how}: {left:?}\n{}\n{}", self.text(), self.log.escape_ascii());
    }
}

impl Drop for Outer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        self.is_deaf = true; // nobody is there to hear it
        let end = Instant::now() + PATIENCE;
        // On a Mac a program doesn't end before its last output is read.
        while self.child.try_wait().is_ok_and(|status| status.is_none()) && Instant::now() < end {
            self.pump();
            thread::sleep(MOMENT);
        }
    }
}
