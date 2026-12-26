//! The window's end of the socket.

use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, ErrorKind, Write},
    os::unix::net::UnixStream,
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    thread,
    time::{Duration, Instant},
};

use toyterm_wire::{Frame, Inbox, Place, Reply, Request, pack};

use crate::Outcome;

/// How long a server may take to start.
const PATIENCE: Duration = Duration::from_secs(5);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum News {
    NewFrame,
    /// Text for the clipboard.
    Copied(String),
    /// What is where the window asked.
    Found(Option<toyterm_wire::Link>),
    /// The shell ended, another window took over, or the server said why not.
    Over(Result<(), String>),
}

pub struct Link {
    stream: UnixStream,
    frame: Arc<Mutex<Frame>>,
}

impl Link {
    /// Joins the session called `session`, and starts it with `command` if there's none. `tell`
    /// runs on a thread of its own.
    pub fn open(
        session: &str,
        command: &[OsString],
        attach: &Request,
        tell: impl Fn(News) + Send + 'static,
    ) -> Outcome<Self> {
        let place = Place::new(session)?;
        let stream = match UnixStream::connect(&place.socket) {
            Ok(_) if !command.is_empty() => {
                return Err(format!("the session {session} already runs something: choose another --session").into());
            }
            Ok(stream) => stream,
            Err(error) if [ErrorKind::NotFound, ErrorKind::ConnectionRefused].contains(&error.kind()) => {
                start(&place, session, command)?
            }
            Err(error) => return Err(error.into()),
        };
        let link = Self { stream, frame: Arc::default() };
        link.send(attach);
        let (stream, frame) = (link.stream.try_clone()?, Arc::clone(&link.frame));
        thread::Builder::new().name("link".into()).spawn(move || {
            let news = follow(stream, &frame, &tell)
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

/// Until the server hangs up.
fn follow(mut stream: UnixStream, frame: &Mutex<Frame>, tell: &impl Fn(News)) -> io::Result<()> {
    let mut inbox = Inbox::default();
    loop {
        match inbox.take()? {
            Some(Reply::Update(update)) => {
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

/// How to end a server of another version, which can't be asked to.
fn end(place: &Place) -> String {
    let process = fs::read_to_string(&place.lock).unwrap_or_default();
    // The first version didn't write it down.
    if process.is_empty() { "pkill toyterm-server".into() } else { format!("kill {process}") }
}

/// Starts a server, which is beside this program, and waits for it to answer.
fn start(place: &Place, session: &str, command: &[OsString]) -> Outcome<UnixStream> {
    let mut server = Command::new(env::current_exe()?.canonicalize()?.with_file_name("toyterm-server"))
        .args(["--session", session])
        .args(command)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(File::create(&place.log)?)
        .spawn()
        .map_err(|error| format!("toyterm-server didn't start: {error}"))?;
    let end = Instant::now() + PATIENCE;
    loop {
        if let Ok(stream) = UnixStream::connect(&place.socket) {
            return Ok(stream);
        }
        if gave_up(&mut server)? || Instant::now() > end {
            let said = fs::read_to_string(&place.log).unwrap_or_default();
            return Err(format!("toyterm-server didn't answer: {}", said.trim()).into());
        }
        thread::sleep(Duration::from_millis(5));
    }
}

/// It left with an error. Without one, another server was faster, and that one will answer.
fn gave_up(server: &mut Child) -> io::Result<bool> {
    Ok(server.try_wait()?.is_some_and(|status| !status.success()))
}
