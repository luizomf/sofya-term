//! The window's end of the socket.

use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, ErrorKind, Write},
    net::Shutdown,
    os::unix::net::UnixStream,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, MutexGuard, Once, PoisonError},
    thread,
    time::{Duration, Instant},
};

use sofya_wire::{Frame, Inbox, Place, Reply, Request, VERSION, pack};

use crate::{Outcome, report};

/// How long a server may take to start.
const PATIENCE: Duration = Duration::from_secs(5);

/// The session that has no other name.
const FIRST: &str = "main";

/// Which session a window shows.
#[derive(Clone, Copy, Debug)]
pub enum Which<'a> {
    /// One that lost its window, or else a new one.
    Free,
    New(&'a [OsString]),
    /// This one, which another window loses. If it isn't there it starts, with a command.
    Named(&'a str, &'a [OsString]),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    NewFrame,
    /// Text for the clipboard.
    Copied(String),
    /// What is where the window asked.
    Found(Option<sofya_wire::Link>),
    /// The shell ended, another window took over, or the server said why not.
    Over(Result<(), String>),
}

pub struct Link {
    stream: UnixStream,
    frame: Arc<Mutex<Frame>>,
}

impl Link {
    /// Joins a session, or starts one. `tell` runs on a thread of its own.
    pub fn open(which: Which<'_>, attach: &Request, tell: impl Fn(News) + Send + 'static) -> Outcome<Self> {
        let (stream, claim, place) = match which {
            Which::Named(name, command) => join(name, command)?,
            Which::Free => match unseen()? {
                Some(found) => found,
                None => start_new(&[])?,
            },
            Which::New(command) => start_new(command)?,
        };
        let link = Self { stream, frame: Arc::default() };
        link.send(attach);
        let (stream, frame) = (link.stream.try_clone()?, Arc::clone(&link.frame));
        thread::Builder::new().name("link".into()).spawn(move || {
            let news = follow(stream, &claim, &frame, &tell)
                .map_err(|error| format!("{error}. To end it, and what runs in it: {}", end(&place)));
            tell(News::Over(news));
        })?;
        Ok(link)
    }

    pub fn send(&self, request: &Request) {
        let mut bytes = vec![];
        // It fails when the server is gone, and the other thread is already saying so.
        let _ = pack(request, &mut bytes).and_then(|()| (&self.stream).write_all(&bytes));
    }

    pub fn frame(&self) -> MutexGuard<'_, Frame> {
        self.frame.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Drop for Link {
    /// The other thread is reading, and holds the claim until it can't.
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both); // it fails when the server already has
    }
}

/// Until either side hangs up.
fn follow(mut stream: UnixStream, claim: &Claim, frame: &Mutex<Frame>, tell: &impl Fn(News)) -> io::Result<()> {
    let mut inbox = Inbox::default();
    loop {
        match inbox.take()? {
            Some(Reply::Update(update)) => {
                claim.hold(); // ours as soon as the window that had it leaves
                frame.lock().unwrap_or_else(PoisonError::into_inner).apply(update);
                tell(News::NewFrame);
            }
            Some(Reply::Clipboard(text)) => tell(News::Copied(text)),
            Some(Reply::Link(link)) => tell(News::Found(link)),
            Some(Reply::Refused(reason)) => return Err(io::Error::other(reason)),
            None if inbox.fill(&mut stream)? => {}
            None => return Ok(()),
        }
    }
}

/// The process of a server and the version it speaks, as it wrote them down. The first version
/// wrote nothing, and the second only the process.
fn server(place: &Place) -> (Option<u32>, u32) {
    let said = fs::read_to_string(&place.lock).unwrap_or_default();
    let mut numbers = said.split_whitespace().map_while(|word| word.parse().ok());
    let process = numbers.next();
    let version = numbers.next().unwrap_or_else(|| if process.is_some() { 2 } else { 1 });
    (process, version)
}

/// How to end a server of another version, which can't be asked to.
fn end(place: &Place) -> String {
    server(place).0.map_or_else(|| "pkill sofya-server".into(), |process| format!("kill {process}"))
}

/// A file that a window locks while it shows a session, so that others know. It's let go of even
/// if the window crashes.
struct Claim(File);

impl Claim {
    fn new(place: &Place) -> io::Result<Self> {
        let path = place.lock.with_extension("window");
        File::options().create(true).truncate(false).write(true).open(path).map(Self)
    }

    /// Whether the session is ours, and was nobody else's.
    fn hold(&self) -> bool {
        self.0.try_lock().is_ok()
    }
}

type Joined = (UnixStream, Claim, Place);

fn join(name: &str, command: &[OsString]) -> Outcome<Joined> {
    let place = Place::new(name)?;
    let claim = Claim::new(&place)?;
    let stream = match knock(&place)? {
        Some(_) if !command.is_empty() => {
            return Err(format!("the session {name} already runs something: choose another --session").into());
        }
        Some(stream) => stream,
        None => start(&place, name, command)?,
    };
    claim.hold(); // or the window that has it does, until it hears that it lost it
    Ok((stream, claim, place))
}

/// The first session that runs and has no window.
fn unseen() -> Outcome<Option<Joined>> {
    static TOLD: Once = Once::new();
    let place = Place::new(FIRST)?;
    let directory = place.socket.parent().ok_or("a socket is in a directory")?;
    let sockets = fs::read_dir(directory)?.filter_map(|entry| Some(entry.ok()?.path()));
    let sockets = sockets.filter(|path| path.extension().is_some_and(|extension| extension == "sock"));
    let names = sockets.filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned())).collect();
    for name in in_order(names) {
        let place = Place::new(&name)?;
        let claim = Claim::new(&place)?;
        if !claim.hold() {
            continue;
        }
        let Some(stream) = knock(&place)? else { continue };
        if server(&place).1 == VERSION {
            return Ok(Some((stream, claim, place)));
        }
        // It must not keep anyone from having a shell.
        TOLD.call_once(|| {
            let end = end(&place);
            let news = format!("the session {name} is from another version. To end it, and what runs in it: {end}");
            report(&*Box::<dyn std::error::Error>::from(news));
        });
    }
    Ok(None)
}

/// By age, as far as names tell: main, 2, 3 and so on, and then those that a person chose.
fn in_order(mut names: Vec<String>) -> Vec<String> {
    names.sort_by_key(|name| {
        let number = if name == FIRST { 1 } else { name.parse().unwrap_or(u32::MAX) };
        (number, name.clone())
    });
    names
}

/// In the first name that nobody uses.
fn start_new(command: &[OsString]) -> Outcome<Joined> {
    for number in 1_u32.. {
        let name = if number == 1 { FIRST.into() } else { number.to_string() };
        let place = Place::new(&name)?;
        let claim = Claim::new(&place)?;
        if claim.hold() && knock(&place)?.is_none() {
            let stream = start(&place, &name, command)?;
            return Ok((stream, claim, place));
        }
    }
    Err("there are too many sessions".into())
}

/// None when nobody lives there.
fn knock(place: &Place) -> io::Result<Option<UnixStream>> {
    match UnixStream::connect(&place.socket) {
        Ok(stream) => Ok(Some(stream)),
        Err(error) if [ErrorKind::NotFound, ErrorKind::ConnectionRefused].contains(&error.kind()) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Starts a server, which is beside this program, and waits for it to answer.
fn start(place: &Place, session: &str, command: &[OsString]) -> Outcome<UnixStream> {
    let program = env::current_exe()?.canonicalize()?.with_file_name("sofya-server");
    // Out of the app it has no name or reasons to show in a request for permission.
    let responsible = program.parent().is_some_and(|parent| parent.ends_with("Contents/MacOS"));
    let mut server = Command::new(program)
        .args(responsible.then_some("--responsible"))
        .args(["--session", session])
        .args(command)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::create(&place.log)?)
        .spawn()
        .map_err(|error| format!("sofya-server didn't start: {error}"))?;
    let end = Instant::now() + PATIENCE;
    loop {
        if let Ok(stream) = UnixStream::connect(&place.socket) {
            return Ok(stream);
        }
        if gave_up(&mut server)? || Instant::now() > end {
            let said = fs::read_to_string(&place.log).unwrap_or_default();
            return Err(format!("sofya-server didn't answer: {}", said.trim()).into());
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// It left with an error. Without one, another server was faster, and that one will answer.
fn gave_up(server: &mut Child) -> io::Result<bool> {
    Ok(server.try_wait()?.is_some_and(|status| !status.success()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sessions_come_back_in_the_order_they_were_made() {
        let names = ["notes", "10", "main", "2", "bench"].map(String::from).to_vec();
        assert_eq!(in_order(names), ["main", "2", "10", "bench", "notes"]);
    }

    #[test]
    fn a_server_says_who_it_is_and_what_it_speaks() {
        let directory = env::temp_dir().join(format!("sofya-server-{}", std::process::id()));
        let place = Place::inside(&directory, "main").unwrap();
        for (said, understood) in [("", (None, 1)), ("123", (Some(123), 2)), ("123 7", (Some(123), 7))] {
            fs::write(&place.lock, said).unwrap();
            assert_eq!(server(&place), understood, "{said:?}");
        }
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_session_has_one_window_at_a_time() {
        let directory = env::temp_dir().join(format!("sofya-claim-{}", std::process::id()));
        let place = Place::inside(&directory, "main").unwrap();
        let first = Claim::new(&place).unwrap();
        assert!(first.hold());
        assert!(first.hold(), "still ours");
        let second = Claim::new(&place).unwrap();
        assert!(!second.hold());
        drop(first);
        assert!(second.hold(), "the first window closed, or crashed");
        fs::remove_dir_all(&directory).unwrap();
    }
}
