//! The way to a shell on another machine: an ssh that runs `sofya relay` there. To the app it's a socket like that of a
//! server here, and it may write to it before there's anybody at the other end.
//!
//! What's between the two says in which version to talk, which only the other machine knows, and that a screen arrived:
//! an ssh and a network keep megabytes of them on their way, all old by the time that they come.

use std::{
    io::{self, Read, Write},
    net::Shutdown,
    os::{fd::OwnedFd, unix::net::UnixStream},
    process::{Child, Command, Stdio},
    sync::{
        Mutex, PoisonError,
        mpsc::{self, Receiver},
    },
    thread,
};

use rustix::net::sockopt::set_socket_send_buffer_size;
use sofya_cli::{Greeting, hear};
use sofya_wire::{Inbox, Reply, Request, pack, shared};

/// For a whole screen at once, in bytes, as the server has.
const ROOM: usize = 1 << 18;
/// Of a message. More than this is no message.
const LONGEST: usize = 64 << 20;
/// What a shell says for a program that isn't there.
const NOT_FOUND: i32 = 127;

/// How it ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The shell there is over, or sleeps.
    Over,
    /// It may go on there, and there's no way to it. What ssh said, if anything.
    Cut(String),
    /// There's a way, and it's of no use.
    Refused(String),
}

/// The end that the app has.
pub struct Pipe {
    pub stream: UnixStream,
    /// Comes after the stream is over.
    pub verdict: Receiver<Verdict>,
}

/// Runs this, which is expected to get to the machine with this id.
pub fn open(ssh: Command, id: String, host: String) -> io::Result<Pipe> {
    let (stream, app) = UnixStream::pair()?;
    let _ = set_socket_send_buffer_size(&app, ROOM); // or it's only slower
    let (tell, verdict) = mpsc::channel();
    thread::Builder::new().name("pipe".into()).spawn(move || {
        let ended = carry(ssh, &app, &id, &host);
        let _ = app.shutdown(Shutdown::Both); // it fails when the app has closed it
        let _ = tell.send(ended.unwrap_or_else(|error| Verdict::Refused(error.to_string())));
    })?;
    Ok(Pipe { stream, verdict })
}

fn carry(mut ssh: Command, app: &UnixStream, id: &str, host: &str) -> io::Result<Verdict> {
    let (mut near, far) = UnixStream::pair()?;
    let _ = set_socket_send_buffer_size(&near, ROOM);
    ssh.stdin(OwnedFd::from(far.try_clone()?)).stdout(OwnedFd::from(far)).stderr(Stdio::piped());
    let mut child = ssh.spawn()?;
    drop(ssh); // it has the other end, and nobody would notice when the child is gone
    let Ok(Greeting { machine, versions }) = hear(&mut near) else { return Ok(verdict(&mut child, host)) };
    let version = shared(&versions).filter(|_| machine == id);
    let Some(version) = version else {
        child.kill()?;
        child.wait()?;
        let why = if machine == id { "the Sofya there is of another version" } else { "that's another machine now" };
        return Ok(Verdict::Refused(format!("{host}: {why}")));
    };
    let to = Mutex::new(near.try_clone()?);
    thread::scope(|scope| {
        scope.spawn(|| {
            let _ = send(app, &to, version); // it fails when the other side is gone, which the other way tells
            let _ = near.shutdown(Shutdown::Write);
        });
        let _ = receive(&near, app, &to); // the same, or the app has closed it
        let _ = app.shutdown(Shutdown::Both);
    });
    drop((near, to));
    Ok(verdict(&mut child, host))
}

fn write(to: &Mutex<UnixStream>, requests: &[Request]) -> io::Result<()> {
    let mut bytes = vec![];
    requests.iter().try_for_each(|request| pack(request, &mut bytes))?;
    to.lock().unwrap_or_else(PoisonError::into_inner).write_all(&bytes)
}

/// Until the app has no more to say.
fn send(mut app: &UnixStream, to: &Mutex<UnixStream>, version: u32) -> io::Result<()> {
    let mut inbox = Inbox::default();
    loop {
        match inbox.take()? {
            // `Seen` has to come before the first screen is asked for.
            Some(Request::Hello(_)) => write(to, &[Request::Hello(version), Request::Seen])?,
            Some(request) => write(to, &[request])?,
            None if inbox.fill(&mut app)? => {}
            None => return Ok(()),
        }
    }
}

/// Until the server hangs up, or the way to it is gone. The messages pass as they are.
fn receive(mut near: &UnixStream, mut app: &UnixStream, to: &Mutex<UnixStream>) -> io::Result<()> {
    let mut example = vec![];
    pack(&Reply::Screen(Box::default()), &mut example)?;
    let screen = example.get(4).copied();
    let mut message = vec![];
    loop {
        let mut header = [0; 4];
        near.read_exact(&mut header)?;
        let length = u32::from_le_bytes(header) as usize;
        if length > LONGEST {
            return Err(io::ErrorKind::InvalidData.into());
        }
        message.clear();
        message.extend(header);
        message.resize(header.len() + length, 0);
        near.read_exact(&mut message[header.len()..])?;
        app.write_all(&message)?;
        if message.get(4).copied() == screen {
            write(to, &[Request::Seen])?;
        }
    }
}

/// By how the ssh left, once it does.
fn verdict(child: &mut Child, host: &str) -> Verdict {
    let said = last_words(child);
    match child.wait().map(|status| status.code()) {
        Ok(Some(0)) => Verdict::Over,
        Ok(Some(255) | None) | Err(_) => Verdict::Cut(said),
        Ok(Some(code)) => Verdict::Refused(refusal(code, &said, host)),
    }
}

/// Why there's no use in a way that is there.
pub fn refusal(code: i32, said: &str, host: &str) -> String {
    match said {
        _ if code == NOT_FOUND => format!("there's no Sofya on {host}"),
        "" => format!("{host}: it ended with status {code}"),
        said => format!("{host}: {}", said.trim_start_matches("sofya: ")),
    }
}

/// The last line that it said, once it says no more.
pub fn last_words(child: &mut Child) -> String {
    let mut said = vec![];
    if let Some(mut errors) = child.stderr.take() {
        let _ = errors.read_to_end(&mut said); // what came before that counts
    }
    let said = String::from_utf8_lossy(&said);
    said.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or_default().trim_start_matches("ssh: ").into()
}
