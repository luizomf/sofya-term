//! The terminal where this runs: what it can do, its size, and how it was before, which it gets back however this ends.

use std::{
    env,
    fs::File,
    io::{self, ErrorKind, Read as _, Write as _},
    os::fd::{AsFd, BorrowedFd},
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::{Mode, OFlags, open},
    termios::{OptionalActions, SpecialCodeIndex, Termios, tcgetattr, tcgetwinsize, tcsetattr, ttyname},
};
use sofya_wire::{Colors, Size};

use super::{
    draw::{Abilities, Depth},
    input::{Answer, Input, Parser},
};

/// The other screen, so that what's on this one stays as it was. And the title, for a terminal that keeps it.
const ENTER: &str = "\x1b[?1049h\x1b[22;2t\x1b[0m\x1b[r\x1b[?6l\x1b[H\x1b[2J";
/// A color and a line that few terminals had, and which attributes there are then.
const STYLE: &str = "\x1b[0;4:3;48;2;1;2;3m\x1bP$qm\x1b\\\x1b[0m";
/// The last one is what every terminal answers: what it didn't say before that it never will.
const QUESTIONS: &str = "\x1b[>0q\x1b[?u\x1b[?2026$p\x1b[?2027$p\x1b[16t\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b]12;?\x1b\\";
const LAST_QUESTIONS: &str = "\x1b[5n\x1b[c";
/// No wrap at the edge, pastes as such, the focus, the mouse by cells, and when its user goes from dark to light.
const BEGIN: &str = "\x1b[?7l\x1b[?2004h\x1b[?1004h\x1b[?1000h\x1b[?1002h\x1b[?1003h\x1b[?1006h\x1b[?2031h";
/// The keys in the ways that tell them apart: Kitty's, with what Shift makes of each, or else xterm's.
const KEYS: [&str; 2] = ["\x1b[>5u", "\x1b[>4;2m\x1b[0m"];
/// Undoes all of that. What a terminal doesn't have it leaves alone.
const LEAVE: &str = concat!(
    "\x1b[?2026l\x1b]8;;\x1b\\\x1b[?2031l\x1b[?1006l\x1b[?1003l\x1b[?1002l\x1b[?1000l\x1b[?1004l\x1b[?2004l",
    "\x1b[>4m\x1b[<u\x1b[r\x1b[0m\x1b[?7h\x1b[0 q\x1b[?25h\x1b[23;2t\x1b[?1049l"
);
const CURSOR_COLOR: &str = "\x1b]112\x1b\\";
const CLUSTERS: [&str; 2] = ["\x1b[?2027h", "\x1b[?2027l"];
/// If this program is killed, nobody else is left to do it. It says when it knows how the terminal was, and gets a line once it's
/// ours, others with what else there is to undo, and an empty one when all went well. The shell that has the terminal by then may
/// have put its settings back by itself, and begun to edit a line with others: those aren't ours any more.
const WATCHER: &str = "trap '' HUP INT QUIT TERM TSTP TTIN TTOU
was=$(stty -g <&2); echo; read -r _ || exit; ours=$(stty -g <&2); more=
while read -r line; do [ \"$line\" ] || exit; more=$line; done
printf %s \"$more$1\" >&2; sleep 0.1; [ \"$(stty -g <&2)\" != \"$ours\" ] || stty \"$was\" <&2";

/// How long an answer may take. The first one says how far the terminal is, and then the others get longer.
const PATIENCE: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];
/// How long what was written before the end may take to leave.
const LAST_WORDS: Duration = Duration::from_secs(2);

/// Those that do all of this and don't answer everything we ask.
const CAPABLE: [&str; 9] = ["ghostty", "kitty", "wezterm", "iterm2", "foot", "tmux", "xterm.js", "konsole", "contour"];

/// As xterm, for what the terminal doesn't say. The first two are nobody's, so that none of the 16 is taken for them.
pub const COLORS: Colors = Colors {
    foreground: [230, 230, 230],
    background: [1, 1, 1],
    cursor: [230, 230, 230],
    palette: [
        [0, 0, 0],
        [205, 0, 0],
        [0, 205, 0],
        [205, 205, 0],
        [0, 0, 238],
        [205, 0, 205],
        [0, 205, 205],
        [229, 229, 229],
        [127, 127, 127],
        [255, 0, 0],
        [0, 255, 0],
        [255, 255, 0],
        [92, 92, 255],
        [255, 0, 255],
        [0, 255, 255],
        [255, 255, 255],
    ],
};
/// Of a cell, in pixels, when nobody says.
const CELL: [u16; 2] = [8, 16];

#[expect(clippy::struct_excessive_bools, reason = "each tells of something else")]
pub struct Terminal {
    file: File,
    /// What it has yet to take.
    out: Vec<u8>,
    before: Termios,
    /// Waits for the end of this program, at the other side of a pipe.
    watcher: Option<Watcher>,
    pub parser: Parser,
    pub abilities: Abilities,
    pub colors: Colors,
    /// It says so when it got as far as we ask.
    pub answers: bool,
    keyboard: bool,
    /// Whether that mode is ours to take back.
    set_clusters: bool,
    /// The cursor got a color that its user didn't give it.
    pub has_cursor_color: bool,
    cell: [u16; 2],
}

/// What it answered.
#[derive(Default)]
struct Said {
    name: String,
    style: String,
    whole_frames: bool,
    /// As the terminal puts it: 1 is on, 2 is off.
    clusters: u32,
}

impl Terminal {
    /// Takes over the one where this runs. Also gives what somebody typed meanwhile, after what they had `said` before.
    pub fn new(said: &[u8]) -> io::Result<(Self, Vec<Input>)> {
        let stdin = io::stdin();
        Self::on(own_file(stdin.as_fd(), OFlags::NONBLOCK)?, own_file(stdin.as_fd(), OFlags::empty())?, said)
    }

    /// It never waits for `file`, and the watcher has the other one, which is the same terminal.
    fn on(file: File, other: File, said: &[u8]) -> io::Result<(Self, Vec<Input>)> {
        let before = tcgetattr(&file)?;
        let erase = before.special_codes[SpecialCodeIndex::VERASE];
        let mut terminal = Self {
            watcher: Watcher::new(other).ok(), // without it all is well, but for a kill
            parser: Parser::new(if [0, 0xff].contains(&erase) { 0x7f } else { erase }),
            file,
            out: vec![],
            before,
            abilities: Abilities::default(),
            colors: COLORS,
            answers: false,
            keyboard: false,
            set_clusters: false,
            has_cursor_color: false,
            cell: CELL,
        };
        // The answers in it are to what somebody else asked.
        let mut typed = terminal.parser.feed(said, Instant::now());
        typed.retain(|input| !matches!(input, Input::Answer(_)));
        terminal.make_raw()?;
        if let Some(watcher) = &mut terminal.watcher {
            watcher.tell("");
        }
        terminal.write(ENTER.as_bytes());
        typed.extend(terminal.get_to_know()?);
        terminal.begin();
        Ok((terminal, typed))
    }

    /// No key does anything by itself, nor shows.
    fn make_raw(&self) -> io::Result<()> {
        let mut raw = self.before.clone();
        raw.make_raw();
        Ok(tcsetattr(&self.file, OptionalActions::Now, &raw)?)
    }

    fn get_to_know(&mut self) -> io::Result<Vec<Input>> {
        // The console of Linux and older ones show some of these as text.
        let term = env::var("TERM").unwrap_or_default();
        if !["linux", "vt", "ansi"].iter().any(|old| term.starts_with(old)) {
            self.write(QUESTIONS.as_bytes());
            self.ask_colors();
            self.write(STYLE.as_bytes());
        }
        self.write(LAST_QUESTIONS.as_bytes());
        let (mut said, mut typed) = (Said::default(), vec![]);
        let began = Instant::now();
        let mut patience = PATIENCE[0];
        let mut is_done = false;
        while let Some(left) = patience.checked_sub(began.elapsed()).filter(|_| !is_done) {
            for input in self.wait(left)? {
                let Input::Answer(answer) = input else {
                    typed.push(input);
                    continue;
                };
                patience = PATIENCE[1];
                is_done |= answer == Answer::Attributes;
                self.learn(&answer);
                match answer {
                    Answer::Name(name) => said.name = name.to_lowercase(),
                    Answer::Style(style) => said.style = style,
                    Answer::Mode(2026, state) => said.whole_frames = [1, 2].contains(&state),
                    Answer::Mode(2027, state) => said.clusters = state,
                    _ => {}
                }
            }
        }
        self.conclude(&said, &term);
        Ok(typed)
    }

    /// Takes in what it says of itself, whenever it does.
    pub const fn learn(&mut self, answer: &Answer) {
        match answer {
            Answer::Here => self.answers = true,
            Answer::Keyboard => self.keyboard = true,
            Answer::Cell(cell) => self.cell = *cell,
            Answer::Foreground(color) => self.colors.foreground = *color,
            Answer::Background(color) => self.colors.background = *color,
            Answer::Cursor(color) => self.colors.cursor = *color,
            Answer::Color(index, color) => self.colors.palette[*index] = *color,
            _ => {}
        }
    }

    fn conclude(&mut self, Said { name, style, whole_frames, clusters }: &Said, term: &str) {
        let is_capable = CAPABLE.iter().any(|one| name.starts_with(one));
        // An ssh seldom brings this along.
        let is_said = env::var("COLORTERM").is_ok_and(|said| ["truecolor", "24bit"].contains(&said.as_str()));
        let is_kept = ["1:2:3", "1;2;3"].iter().any(|color| style.contains(color));
        self.abilities = Abilities {
            depth: if is_capable || is_said || is_kept || term.contains("direct") {
                Depth::Full
            } else if term.contains("256") || !name.is_empty() {
                Depth::Palette
            } else {
                Depth::Sixteen
            },
            lines: is_capable || style.contains("4:3"),
            clusters: (1..=3).contains(clusters),
            whole_frames: *whole_frames,
        };
        self.set_clusters = *clusters == 2;
    }

    pub fn ask_colors(&mut self) {
        for index in 0..16 {
            self.write(format!("\x1b]4;{index};?\x1b\\").as_bytes());
        }
    }

    /// Its user changed them. The last answer is as at the beginning.
    pub fn ask_again(&mut self) {
        self.write(b"\x1b]10;?\x1b\\\x1b]11;?\x1b\\\x1b]12;?\x1b\\");
        self.ask_colors();
        self.write(b"\x1b[c");
    }

    fn begin(&mut self) {
        self.write(BEGIN.as_bytes());
        self.write(KEYS[usize::from(!self.keyboard)].as_bytes());
        if self.set_clusters {
            if let Some(watcher) = &mut self.watcher {
                watcher.tell(CLUSTERS[1]);
            }
            self.write(CLUSTERS[0].as_bytes());
        }
    }

    /// After something else had it, as the shell while this was stopped.
    pub fn begin_again(&mut self) -> io::Result<()> {
        self.make_raw()?;
        self.write(ENTER.as_bytes());
        self.begin();
        Ok(())
    }

    pub fn size(&self) -> Size {
        let window = tcgetwinsize(&self.file).ok().filter(|size| size.ws_col > 0 && size.ws_row > 0);
        let Some(window) = window else { return Size { cols: 80, rows: 24, cell: self.cell } };
        let (cols, rows) = (window.ws_col, window.ws_row);
        let cell = [window.ws_xpixel / cols, window.ws_ypixel / rows];
        Size { cols, rows, cell: if cell.contains(&0) { self.cell } else { cell } }
    }

    pub fn write(&mut self, bytes: &[u8]) {
        self.out.extend_from_slice(bytes);
    }

    /// Whether it took all that there was.
    pub const fn is_ready(&self) -> bool {
        self.out.is_empty()
    }

    /// Gives it what it has room for.
    pub fn flush(&mut self) -> io::Result<()> {
        while !self.out.is_empty() {
            match self.file.write(&self.out) {
                Ok(0) => return Err(ErrorKind::WriteZero.into()),
                Ok(written) => drop(self.out.drain(..written)),
                Err(error) if error.kind() == ErrorKind::WouldBlock => break,
                Err(error) if error.kind() == ErrorKind::Interrupted => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// What came from it, if anything did. An error when it's gone.
    pub fn read(&mut self) -> io::Result<Vec<Input>> {
        let mut bytes = [0; 4096];
        match self.file.read(&mut bytes) {
            Ok(0) => Err(ErrorKind::UnexpectedEof.into()),
            Ok(read) => Ok(self.parser.feed(&bytes[..read], Instant::now())),
            Err(error) if [ErrorKind::WouldBlock, ErrorKind::Interrupted].contains(&error.kind()) => Ok(vec![]),
            Err(error) => Err(error),
        }
    }

    /// The same, for so long at most.
    fn wait(&mut self, left: Duration) -> io::Result<Vec<Input>> {
        self.flush()?;
        let left = Timespec::try_from(left).map_err(io::Error::other)?;
        let flags = if self.is_ready() { PollFlags::IN } else { PollFlags::IN | PollFlags::OUT };
        match poll(&mut [PollFd::new(&self.file, flags)], Some(&left)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => Ok(vec![]),
            Ok(_) => self.read(),
            Err(error) => Err(error.into()),
        }
    }

    /// Waits until it took all that there was, for so long at most.
    fn drain(&mut self, patience: Duration) -> io::Result<()> {
        let late = Instant::now() + patience;
        loop {
            self.flush()?;
            let left = late.saturating_duration_since(Instant::now());
            if self.is_ready() || left.is_zero() {
                return Ok(());
            }
            self.wait(left)?;
        }
    }

    /// Puts it as it was. What it still has to answer, and what the mouse did meanwhile, would be typed in the shell.
    fn leave(&mut self) -> io::Result<()> {
        // What it has yet to take is a part of a frame, which may be in the middle of a sequence.
        self.drain(LAST_WORDS)?;
        if !self.is_ready() {
            self.out.clear();
            self.write(b"\x1b\\"); // the end of any
        }
        if self.set_clusters {
            self.write(CLUSTERS[1].as_bytes());
        }
        if self.has_cursor_color {
            self.write(CURSOR_COLOR.as_bytes());
        }
        self.write(LEAVE.as_bytes());
        if !self.answers {
            return self.drain(PATIENCE[1]);
        }
        self.write(b"\x1b[c");
        // One that answers always does, unless nobody is there any more.
        let late = Instant::now() + PATIENCE[1];
        let mut is_over = false;
        while !is_over {
            let left = late.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            is_over = self.wait(left)?.contains(&Input::Answer(Answer::Attributes));
        }
        Ok(())
    }
}

impl AsFd for Terminal {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.file.as_fd()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.leave(); // it may be gone
        let _ = tcsetattr(&self.file, OptionalActions::Flush, &self.before); // the same
        if let Some(mut watcher) = self.watcher.take() {
            watcher.tell("");
            let _ = watcher.0.wait(); // it's over at once
        }
    }
}

/// The terminal, opened again: what this one does with it, as never to wait, the shell's own wouldn't notice.
pub fn own_file(terminal: BorrowedFd<'_>, more: OFlags) -> io::Result<File> {
    let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC | more;
    let own = ttyname(terminal, vec![]).and_then(|name| open(name.as_c_str(), flags, Mode::empty()));
    // In a container it may have a name that isn't there. Then a slow link holds this program now and then.
    own.map_or_else(|_| Ok(File::from(terminal.try_clone_to_owned()?)), |own| Ok(File::from(own)))
}

/// A shell that puts the terminal as it was if this program ends and doesn't.
struct Watcher(Child);

impl Watcher {
    /// It has seen how the terminal is when this returns.
    fn new(terminal: File) -> io::Result<Self> {
        let mut command = Command::new("/bin/sh");
        command.args(["-c", WATCHER, "sh"]).arg([CURSOR_COLOR, LEAVE].concat());
        let mut child =
            sofya_kernel::start(command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::from(terminal)))?;
        if let Some(said) = child.stdout.as_mut() {
            let _ = said.read(&mut [0]); // nothing comes from one that couldn't, and it's gone
        }
        Ok(Self(child))
    }

    fn tell(&mut self, line: &str) {
        if let Some(pipe) = &mut self.0.stdin {
            let _ = writeln!(pipe, "{line}"); // the same
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{panic, thread};

    use super::*;

    /// What a terminal that answers everything got, until the program has let go of it.
    fn answer(mut pty: File) -> String {
        let (mut all, mut bytes) = (vec![], [0; 4096]);
        while let Ok(read @ 1..) = pty.read(&mut bytes) {
            all.extend_from_slice(&bytes[..read]);
            if bytes[..read].windows(3).any(|some| some == b"\x1b[c") {
                pty.write_all(b"\x1b[0n\x1b[?62c").unwrap();
            }
        }
        String::from_utf8(all).unwrap()
    }

    /// It took three seconds, for an answer that wasn't asked for.
    #[test]
    fn one_that_answers_nothing_is_left_at_once() {
        let (pty, pts) = sofya_kernel::open_pty().unwrap();
        let mut pty = File::from(pty.as_fd().try_clone_to_owned().unwrap());
        let reads = thread::spawn(move || {
            let (mut all, mut bytes) = (vec![], [0; 4096]);
            while let Ok(read @ 1..) = pty.read(&mut bytes) {
                all.extend_from_slice(&bytes[..read]);
            }
            String::from_utf8(all).unwrap()
        });
        let [file, other] = [0, 1].map(|_| File::from(pts.as_fd().try_clone_to_owned().unwrap()));
        let (terminal, _) = Terminal::on(file, other, b"").unwrap();
        let began = Instant::now();
        drop(terminal);
        assert!(began.elapsed() < PATIENCE[1], "it took {:?}", began.elapsed());
        drop(pts);
        assert!(reads.join().unwrap().contains(LEAVE));
    }

    #[test]
    fn a_panic_leaves_the_terminal_as_it_was() {
        let (pty, pts) = sofya_kernel::open_pty().unwrap();
        let pty = File::from(pty.as_fd().try_clone_to_owned().unwrap());
        let hears = thread::spawn(move || answer(pty));
        let before = tcgetattr(&pts).unwrap();
        let [file, other] = [0, 1].map(|_| File::from(pts.as_fd().try_clone_to_owned().unwrap()));
        let caught = panic::catch_unwind(panic::AssertUnwindSafe(|| {
            let (_terminal, typed) = Terminal::on(file, other, b"\x1b[?62;22cls").unwrap();
            assert_eq!(typed.len(), 2, "the answer isn't typed: {typed:?}");
            assert_ne!(tcgetattr(&pts).unwrap().local_modes, before.local_modes);
            panic::resume_unwind(Box::new("as a panic does")); // without its words among those of the tests
        }));
        assert_eq!(*caught.unwrap_err().downcast::<&str>().unwrap(), "as a panic does");
        let after = tcgetattr(&pts).unwrap();
        assert_eq!(
            (after.local_modes, after.input_modes, after.output_modes),
            (before.local_modes, before.input_modes, before.output_modes)
        );
        drop(pts);
        assert!(hears.join().unwrap().contains(LEAVE));
    }
}
