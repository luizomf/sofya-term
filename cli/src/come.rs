//! `sofya` typed at the end of an ssh, in a window of Sofya: that window connects to this machine by itself, so no
//! terminal is drawn inside of another.
//!
//! The two meet through an escape sequence (OSC 7501) that carries a word made for this one time. The window follows
//! the ssh that it sees in front, gets here on its own, and gives the word back. The word is worth nothing on any other
//! machine, nor in a file that somebody prints later.

use std::{
    env,
    fs::{self, File},
    io::{self, Read as _, Write as _},
    os::fd::AsFd as _,
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    termios::{OptionalActions, Termios, tcgetattr, tcsetattr},
};
use serde::{Deserialize, Serialize};
use sofya_panes::{List, chance, make_private, replace, text};

use crate::{
    Failure, has_terminal,
    orders::{Beginning, begin},
};

/// Asks the terminal for its name, and then for its attributes. Every terminal answers the second, so one that doesn't
/// know the first isn't waited for.
const QUESTION: &[u8] = b"\x1b[>0q\x1b[c";
const PATIENCE: Duration = Duration::from_secs(3);
/// How long the window may take to come. It has to open an ssh of its own.
const LONGEST: Duration = Duration::from_secs(15);
/// After how long to say what the window may be waiting for. Only a slow link takes longer than this.
const SOON: Duration = Duration::from_secs(3);
const MOMENT: Duration = Duration::from_millis(20);
const CONTROL_C: u8 = 3;

/// What somebody asked for, in a file named after their word. The window removes it when it comes.
#[derive(Serialize, Deserialize)]
struct Asked {
    /// None for the last window that somebody used, or for a new one.
    pane: Option<u32>,
    #[serde(with = "text::path")]
    folder: Option<PathBuf>,
}

fn folder(list: &List) -> PathBuf {
    list.state().join("asked")
}

pub enum Called {
    /// The window that shows this terminal has connected.
    Came,
    /// The terminal isn't a window of Sofya. This has what came from it meanwhile: its answers, and what somebody
    /// typed.
    Nobody(Vec<u8>),
}

/// Whether this terminal says that it's a window of Sofya, whatever the variables say. Also returns what came from it
/// meanwhile.
pub fn is_window() -> Result<(bool, Vec<u8>), Failure> {
    let mut terminal = Raw::new()?;
    let said = terminal.ask_who()?;
    if said.contains(&CONTROL_C) {
        return Err(Failure::Unheard);
    }
    terminal.keeps = true;
    Ok((is_name_in(&said), said))
}

fn is_name_in(said: &[u8]) -> bool {
    said.windows(NAME.len()).any(|bytes| bytes == NAME)
}

/// Has the window that shows this terminal connect to this machine.
pub fn come(list: &List, pane: Option<u32>) -> Result<Called, Failure> {
    if !has_terminal() {
        return Ok(Called::Nobody(vec![]));
    }
    let mut terminal = Raw::new()?;
    let said = terminal.ask_who()?;
    if said.contains(&CONTROL_C) {
        return Err(Failure::Unheard);
    }
    if !is_name_in(&said) {
        terminal.keeps = true;
        return Ok(Called::Nobody(said));
    }
    let folder = folder(list);
    make_private(&folder)?;
    let token = chance()?;
    let file = folder.join(&token);
    let asked = Asked { pane, folder: env::current_dir().ok() };
    replace(&file, &serde_json::to_vec(&asked).map_err(io::Error::from)?)?;
    let ask = || say(format!("\x1b]7501;state=clear:id=sofya/come/{token}\x07").as_bytes());
    ask()?;
    let (mut end, hint) = (Instant::now() + LONGEST, Instant::now() + SOON);
    let (mut gave_up, mut hinted) = (false, false);
    while file.try_exists().unwrap_or(true) && !gave_up && Instant::now() < end {
        let typed = terminal.read(MOMENT)?;
        gave_up = typed.contains(&CONTROL_C);
        if !hinted && Instant::now() >= hint {
            // The first time, the window only comes if it saw `sofya` typed key by key. A line from the history or a
            // completed one doesn't count, so the user has to type it here.
            hinted = true;
            say(b"sofya: the first time on a machine, type sofya and press Enter here\r\n")?;
        } else if hinted && typed.contains(&b'\r') && renew(&file) {
            ask()?;
            end = Instant::now() + LONGEST;
        }
    }
    if fs::remove_file(&file).is_err() {
        return Ok(Called::Came); // the window took it
    }
    let why = "the window didn't come. It goes by an ssh of its own, which can ask nobody for a password, and only to the machine \
               that the ssh in front of it goes to. Where that window is, sofya --host HOST says what's wrong";
    Err(if gave_up { Failure::Unheard } else { why.to_owned().into() })
}

/// Gives the window that has this word what was asked for, once. None means the last window that somebody used, unless
/// it `begins` a new one.
pub fn receive(list: &List, token: &str, begins: bool) -> io::Result<Option<u32>> {
    let nobody = || io::Error::other("nobody asked for that");
    if token.is_empty() || !token.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(nobody());
    }
    let file = folder(list).join(token);
    let asked = match fs::read(&file) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Err(nobody()),
        asked => asked?,
    };
    let age = fs::metadata(&file)?.modified()?;
    fs::remove_file(&file)?; // only one can remove it, and that one goes on
    if SystemTime::now().duration_since(age).is_ok_and(|age| age > LONGEST) {
        return Err(nobody());
    }
    let Asked { pane, folder } = serde_json::from_slice(&asked)?;
    match pane {
        None if begins => begin(list, &Beginning { folder, ..Beginning::default() }).map(Some),
        pane => Ok(pane),
    }
}

/// Starts the time of a word again. False if the window has taken it, in which case the file isn't made again.
fn renew(file: &Path) -> bool {
    File::options().write(true).open(file).and_then(|word| word.set_modified(SystemTime::now())).is_ok()
}

fn say(bytes: &[u8]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(bytes)?;
    out.flush()
}

/// The terminal without echo, one key at a time, until this is dropped.
struct Raw {
    before: Termios,
    /// Leave what wasn't read yet for whoever reads the terminal next.
    keeps: bool,
}

impl Raw {
    fn new() -> io::Result<Self> {
        let before = tcgetattr(io::stdin())?;
        let mut raw = before.clone();
        raw.make_raw();
        tcsetattr(io::stdin(), OptionalActions::Drain, &raw)?;
        Ok(Self { before, keeps: false })
    }

    fn read(&self, within: Duration) -> io::Result<Vec<u8>> {
        let _ = self;
        let stdin = io::stdin();
        let within = Timespec::try_from(within).unwrap_or_default();
        let mut waiting = [PollFd::from_borrowed_fd(stdin.as_fd(), PollFlags::IN)];
        match poll(&mut waiting, Some(&within)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => return Ok(vec![]),
            Ok(_) => {}
            Err(error) => return Err(error.into()),
        }
        let mut bytes = [0; 1024];
        let read = stdin.lock().read(&mut bytes)?;
        if read == 0 {
            return Err(io::ErrorKind::UnexpectedEof.into());
        }
        Ok(bytes.get(..read).unwrap_or_default().into())
    }

    /// Everything that came until the terminal answered, or was silent for too long.
    fn ask_who(&self) -> io::Result<Vec<u8>> {
        say(QUESTION)?;
        let end = Instant::now() + PATIENCE;
        let mut said = vec![];
        while Instant::now() < end {
            said.extend(self.read(MOMENT)?);
            if said.contains(&CONTROL_C) {
                break;
            }
            // The attributes look like `ESC [ ? 62 ; 22 c`.
            let answer = said.windows(3).position(|bytes| bytes == b"\x1b[?").and_then(|at| said.get(at..));
            if answer.is_some_and(|answer| answer.contains(&b'c')) {
                break;
            }
        }
        Ok(said)
    }
}

/// How a window of Sofya begins its answer to the first question.
const NAME: &[u8] = b"(sofya ";

impl Drop for Raw {
    fn drop(&mut self) {
        let how = if self.keeps { OptionalActions::Now } else { OptionalActions::Flush };
        let _ = tcsetattr(io::stdin(), how, &self.before); // the terminal is gone
    }
}
