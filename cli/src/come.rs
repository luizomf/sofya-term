//! `sofya` at the end of an ssh: the window that shows it goes on with this machine, and nothing is drawn inside of a
//! terminal inside of a window.
//!
//! What's typed there reaches that window by an escape sequence, as the end of a report that nobody made (OSC 7501), with a
//! word made for this once. The window takes the way of the ssh that it sees in front, goes there, and gives the word back, which only
//! this machine knows: in any other, or in a file that somebody prints, it's of no use.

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

/// What are you, and then what every terminal answers: whoever doesn't know the first is known by the second.
const QUESTION: &[u8] = b"\x1b[>0q\x1b[c";
/// How long an answer may take, through any number of machines.
const PATIENCE: Duration = Duration::from_secs(3);
/// How long the window may take to come. It has an ssh of its own to open.
const LONGEST: Duration = Duration::from_secs(15);
/// After how long it says what the window may be waiting for. One that comes is there sooner, but for a slow link.
const SOON: Duration = Duration::from_secs(3);
const MOMENT: Duration = Duration::from_millis(20);
const CONTROL_C: u8 = 3;

/// What somebody asked for, in a file that has their word for a name. It's gone once the window has come.
#[derive(Serialize, Deserialize)]
struct Asked {
    /// None for the last one where somebody was, or a new one.
    pane: Option<u32>,
    /// Where a new one begins.
    #[serde(with = "text::path")]
    folder: Option<PathBuf>,
}

fn folder(list: &List) -> PathBuf {
    list.state().join("asked")
}

/// What came of a call to the window that shows this terminal.
pub enum Called {
    /// It goes on with this machine.
    Came,
    /// It's no window of Sofya. With what came from the terminal meanwhile, its answers and whatever somebody typed.
    Nobody(Vec<u8>),
}

/// Whether this terminal is a window of Sofya, as it says itself, whatever the variables say. With what came from it meanwhile.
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

/// Has the window that shows this terminal go on with this machine.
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
            // The window goes by the keys that were pressed, the first time: a line of the history, or one that was completed,
            // tells it nothing. It sees what's typed now, and this asks again.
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

/// Gives the window that comes with this word what they asked for, once. None is for the last window where somebody was,
/// which whoever comes knows, unless it `begins` a new one.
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
    fs::remove_file(&file)?; // whoever does it is the one that comes
    if SystemTime::now().duration_since(age).is_ok_and(|age| age > LONGEST) {
        return Err(nobody()); // its ssh was cut meanwhile
    }
    let Asked { pane, folder } = serde_json::from_slice(&asked)?;
    match pane {
        None if begins => begin(list, &Beginning { folder, ..Beginning::default() }).map(Some),
        pane => Ok(pane),
    }
}

/// Has a word that still waits count from now. False if the window took it meanwhile: nothing puts it back.
fn renew(file: &Path) -> bool {
    File::options().write(true).open(file).and_then(|word| word.set_modified(SystemTime::now())).is_ok()
}

fn say(bytes: &[u8]) -> io::Result<()> {
    let mut out = io::stdout().lock();
    out.write_all(bytes)?;
    out.flush()
}

/// The terminal, that gives each key as it comes and shows none, until this goes.
struct Raw {
    before: Termios,
    /// What was typed and not read yet is for whoever has the terminal next.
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

    /// What was typed or answered within this time.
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

    /// All that came until it had answered, or said nothing for too long.
    fn ask_who(&self) -> io::Result<Vec<u8>> {
        say(QUESTION)?;
        let end = Instant::now() + PATIENCE;
        let mut said = vec![];
        while Instant::now() < end {
            said.extend(self.read(MOMENT)?);
            if said.contains(&CONTROL_C) {
                break;
            }
            // As in `ESC [ ? 62 ; 22 c`.
            let answer = said.windows(3).position(|bytes| bytes == b"\x1b[?").and_then(|at| said.get(at..));
            if answer.is_some_and(|answer| answer.contains(&b'c')) {
                break;
            }
        }
        Ok(said)
    }
}

/// In what the server of a window answers to the first question.
const NAME: &[u8] = b"(sofya ";

impl Drop for Raw {
    fn drop(&mut self) {
        let how = if self.keeps { OptionalActions::Now } else { OptionalActions::Flush };
        let _ = tcsetattr(io::stdin(), how, &self.before); // the terminal is gone
    }
}
