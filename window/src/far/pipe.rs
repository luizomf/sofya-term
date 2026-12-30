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
use serde::Serialize;
use sofya_cli::{BEAT, Greeting, hear};
use sofya_panes::readable;
use sofya_wire::{IMAGES, Inbox, OUTPUTS, Reply, Request, pack, shared};

use super::{Pace, There};
use crate::link::OLDER;

/// For a whole screen at once, in bytes, as the server has.
const ROOM: usize = 1 << 18;
/// Of a message. More than this is no message.
const LONGEST: usize = 64 << 20;
/// Of pictures that no screen shows yet, in bytes: what a server keeps for both of its own.
const MOST_PIXELS: usize = 2 * IMAGES;
/// How many messages pass in a second, not counting the pieces of a picture, which are no event for the app. A server has a
/// screen every 8 ms at most, some 125 in a second, and little else to say.
const MOST_MESSAGES: u32 = 500;
/// Of a message that is neither a screen, nor a picture, nor a text that the app asked for, in bytes: a title, a notice or a
/// link is a line or two, and each of them waits in the app for its turn.
const LONGEST_NEWS: usize = 1 << 16;

/// Of what an ssh says of what went wrong, in bytes.
const LONGEST_WORDS: u64 = 1 << 20;
/// Of its last line, as it's shown, in letters.
const LONGEST_LINE: usize = 500;

enum Kind {
    Screen,
    Pixels,
    Clipboard,
    Selected,
    Output,
    Risky,
    Asks,
    Other,
    /// The app has no use for it.
    None,
}

/// What the first byte of a message says that it is, in the order of `Reply`, which never changes.
const KINDS: [Kind; 23] = [
    Kind::Other, // Refused
    Kind::Screen,
    Kind::Pixels,
    Kind::Other, // Taken
    Kind::Other, // Status
    Kind::Clipboard,
    Kind::Selected,
    Kind::Other, // Link
    Kind::Risky,
    Kind::Other, // Bell
    Kind::Other, // Notice
    Kind::Other, // Alternate
    // What the commands hear.
    Kind::None,
    Kind::None,
    Kind::Output, // Failed
    Kind::None,
    Kind::Output, // Captured
    Kind::None,
    Kind::Asks,
    Kind::Other, // Scrolled
    Kind::None,  // Reported, for the commands too
    Kind::None,  // Doing, the same
    Kind::None,  // Past, too
];
const SCREEN: u8 = 1;
const PIXELS: u8 = 2;
/// What a shell says for a program that isn't there.
pub const NOT_FOUND: i32 = 127;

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
pub fn open(There { ssh, id, host }: There) -> io::Result<Pipe> {
    let (stream, app) = sofya_kernel::pair()?;
    let _ = set_socket_send_buffer_size(&app, ROOM); // or it's only slower
    let (tell, verdict) = mpsc::channel();
    thread::Builder::new().name("pipe".into()).spawn(move || {
        let ended = carry(ssh, &app, &id, &host);
        let _ = app.shutdown(Shutdown::Both); // it fails when the app has closed it
        // What went wrong is at this side, and the shell goes on there.
        let _ = tell.send(ended.unwrap_or_else(|error| Verdict::Cut(error.to_string())));
    })?;
    Ok(Pipe { stream, verdict })
}

fn carry(mut ssh: Command, app: &UnixStream, id: &str, host: &str) -> io::Result<Verdict> {
    let (mut near, far) = sofya_kernel::pair()?;
    let _ = set_socket_send_buffer_size(&near, ROOM);
    ssh.stdin(OwnedFd::from(far.try_clone()?)).stdout(OwnedFd::from(far)).stderr(Stdio::piped());
    let mut child = sofya_kernel::start(&mut ssh)?;
    drop(ssh); // it has the other end, and nobody would notice when the child is gone
    let Ok(Greeting { machine, versions }) = hear(&mut near) else { return Ok(verdict(&mut child, host)) };
    let version = shared(&versions).filter(|_| machine == id);
    let Some(version) = version else {
        child.kill()?;
        child.wait()?;
        let why = if machine == id { "the Sofya there is of another version" } else { "that's another machine now" };
        return Ok(Verdict::Refused(format!("{host}: {why}")));
    };
    // Both ways may have something to say to the app.
    let (to, out, guard) = (Mutex::new(near.try_clone()?), Mutex::new(app.try_clone()?), Mutex::default());
    app.set_read_timeout(Some(BEAT))?;
    thread::scope(|scope| {
        scope.spawn(|| {
            let _ = send(app, [&to, &out], &guard, version); // it fails when the other side is gone, which the other way tells
            let _ = near.shutdown(Shutdown::Write);
        });
        let _ = receive(&near, [&to, &out], &guard); // the same, or the app has closed it
        let _ = app.shutdown(Shutdown::Both);
    });
    drop((near, to, out));
    Ok(verdict(&mut child, host))
}

fn write(to: &Mutex<UnixStream>, messages: &[impl Serialize]) -> io::Result<()> {
    let mut bytes = vec![];
    messages.iter().try_for_each(|message| pack(message, &mut bytes))?;
    to.lock().unwrap_or_else(PoisonError::into_inner).write_all(&bytes)
}

/// What the app asked for. A server here is trusted, and one far away may be anybody's: it gets no more here than a program that
/// runs in an ssh, whose words pass by a server of this machine.
#[derive(Debug, Default)]
struct Guard {
    /// The window shows it.
    is_shown: bool,
    /// Answers to these are on their way.
    copies: u32,
    pastes: u32,
    selected: u32,
    outputs: u32,
    /// Of pictures, in bytes, since the last screen.
    pixels: usize,
}

impl Guard {
    const fn note(&mut self, request: &Request) {
        match request {
            Request::Attach { .. } => self.is_shown = true,
            Request::Detach => self.is_shown = false,
            Request::Copy => self.copies += 1,
            Request::Paste(_) => self.pastes += 1,
            Request::Selected => self.selected += 1,
            Request::Capture(_) => self.outputs += 1,
            _ => {}
        }
    }

    /// Whether this may pass.
    fn takes(&mut self, message: &[u8]) -> io::Result<bool> {
        let asked = |count: &mut u32| {
            let is_asked = *count > 0;
            *count = count.saturating_sub(1);
            is_asked
        };
        Ok(match message.first().copied().map(usize::from).and_then(|kind| KINDS.get(kind)) {
            Some(Kind::Screen) => {
                self.pixels = 0;
                true
            }
            Some(Kind::Pixels) => {
                self.pixels += message.len();
                if self.pixels > MOST_PIXELS {
                    return Err(io::ErrorKind::InvalidData.into());
                }
                true
            }
            Some(Kind::Clipboard) => asked(&mut self.copies) || self.is_shown,
            Some(Kind::Risky) => asked(&mut self.pastes),
            Some(Kind::Selected) => asked(&mut self.selected),
            Some(Kind::Output) => asked(&mut self.outputs),
            Some(Kind::Other) => message.len() <= LONGEST_NEWS,
            Some(Kind::Asks) => self.is_shown && message.len() <= LONGEST_NEWS,
            Some(Kind::None) | None => false, // the app has no use for the rest
        })
    }
}

/// Until the app has no more to say. What its server is too old for gets its answer here, by `out`.
fn send(
    mut app: &UnixStream,
    [to, out]: [&Mutex<UnixStream>; 2],
    guard: &Mutex<Guard>,
    version: u32,
) -> io::Result<()> {
    let mut inbox = Inbox::default();
    loop {
        match inbox.take()? {
            // `Seen` has to come before the first screen is asked for.
            Some(Request::Hello(_)) => write(to, &[Request::Hello(version), Request::Seen])?,
            Some(Request::Capture(_)) if version < OUTPUTS => write(out, &[Reply::Failed(OLDER.into())])?,
            Some(request) => {
                guard.lock().unwrap_or_else(PoisonError::into_inner).note(&request);
                write(to, &[request])?;
            }
            None => match inbox.fill(&mut app) {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                // Whoever is there has to know that there's somebody here, and one of these too many changes nothing.
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => write(to, &[Request::Seen])?,
                Err(error) => return Err(error),
            },
        }
    }
}

/// Until the server hangs up, or the way to it is gone. The messages pass as they are.
fn receive(mut near: &UnixStream, [to, out]: [&Mutex<UnixStream>; 2], guard: &Mutex<Guard>) -> io::Result<()> {
    let mut message = vec![];
    let mut pace = Pace::new(MOST_MESSAGES);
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
        let body = &message[header.len()..];
        if guard.lock().unwrap_or_else(PoisonError::into_inner).takes(body)? {
            out.lock().unwrap_or_else(PoisonError::into_inner).write_all(&message)?;
        }
        if body.first() == Some(&SCREEN) {
            write(to, &[Request::Seen])?;
        }
        // The app does something for each, whichever tab shows, and would do nothing else.
        if body.first() != Some(&PIXELS) {
            pace.wait();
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

/// The last line that it said, once it says no more, and with nothing in it that a terminal obeys: it may go to the one where
/// somebody typed `sofya --host`. Of one that never ends it's the last of the beginning.
pub fn last_words(child: &mut Child) -> String {
    let mut said = vec![];
    if let Some(mut errors) = child.stderr.take() {
        let _ = errors.by_ref().take(LONGEST_WORDS).read_to_end(&mut said); // what came before that counts
    }
    let said = String::from_utf8_lossy(&said);
    let last = said.lines().map(str::trim).rfind(|line| !line.is_empty()).unwrap_or_default();
    readable(last.trim_start_matches("ssh: ")).chars().take(LONGEST_LINE).collect()
}

#[cfg(test)]
mod tests {
    use sofya_wire::{Capture, Colors, Notice, Part, Screen, Scrolled, Size, Status};

    use super::*;

    fn takes(guard: &mut Guard, reply: &Reply) -> bool {
        let mut message = vec![];
        pack(reply, &mut message).unwrap();
        guard.takes(&message[4..]).unwrap()
    }

    #[test]
    fn an_ssh_that_never_stops_saying_what_is_wrong_takes_no_more_room_than_it_may() {
        let floods = "echo first >&2; exec yes no >&2"; // which ends once nobody reads it
        let mut child = sofya_kernel::start(Command::new("sh").args(["-c", floods]).stderr(Stdio::piped())).unwrap();
        assert!("no".starts_with(&last_words(&mut child)), "the last of them may be cut");
        child.wait().unwrap();
        let few = "echo first >&2; echo 'ssh: no way ' >&2; echo >&2";
        let mut child = sofya_kernel::start(Command::new("sh").args(["-c", few]).stderr(Stdio::piped())).unwrap();
        assert_eq!(last_words(&mut child), "no way");
        child.wait().unwrap();
        let orders = r"printf '\033]52;c;YQ==\007no \033[2Jway\n' >&2";
        let mut child = sofya_kernel::start(Command::new("sh").args(["-c", orders]).stderr(Stdio::piped())).unwrap();
        assert_eq!(last_words(&mut child), "?]52;c;YQ==?no ?[2Jway", "whoever answers there says what ssh does");
        child.wait().unwrap();
        let long = "head -c 300000 /dev/zero | tr '\\0' x >&2";
        let mut child = sofya_kernel::start(Command::new("sh").args(["-c", long]).stderr(Stdio::piped())).unwrap();
        assert_eq!(last_words(&mut child), "x".repeat(LONGEST_LINE), "it goes in a window");
        child.wait().unwrap();
    }

    /// Or a new one works in the tabs of this machine alone, and nothing says why.
    #[test]
    fn each_message_that_there_is_was_thought_of_here() {
        let is_one = |number: usize| {
            let mut bytes = [&64_u32.to_le_bytes()[..], &[0; 64]].concat(); // zeros are something to any of them
            bytes[4] = number.try_into().unwrap();
            let mut inbox = Inbox::default();
            inbox.fill(&mut bytes.as_slice()).unwrap();
            inbox.take::<Reply>().is_ok()
        };
        assert!((0..KINDS.len()).all(is_one));
        assert!(!is_one(KINDS.len()), "whether the app gets the new one from another machine is for KINDS to say");
    }

    #[test]
    fn a_machine_that_is_too_old_for_a_question_is_not_asked_and_the_app_hears_why() {
        let ((mut app, near), (mut far, to)) = (sofya_kernel::pair().unwrap(), sofya_kernel::pair().unwrap());
        let ask = Request::Capture(Capture { part: Part::Output, joined: true, colored: false });
        write(&Mutex::new(app.try_clone().unwrap()), &[Request::Hello(OUTPUTS), ask]).unwrap();
        app.shutdown(Shutdown::Write).unwrap();
        let (to, out) = (Mutex::new(to), Mutex::new(near.try_clone().unwrap()));
        send(&near, [&to, &out], &Mutex::default(), OUTPUTS - 1).unwrap();
        drop((to, out, near));
        let (mut asked, mut heard) = (Inbox::default(), Inbox::default());
        while asked.fill(&mut far).unwrap() {}
        while heard.fill(&mut app).unwrap() {}
        let asked: Vec<Request> = std::iter::from_fn(|| asked.take().unwrap()).collect();
        assert_eq!(asked, [Request::Hello(OUTPUTS - 1), Request::Seen]);
        assert_eq!(heard.take().unwrap(), Some(Reply::Failed(OLDER.into())));
    }

    #[test]
    fn another_machine_gets_no_more_here_than_a_program_in_an_ssh() {
        let guard = &mut Guard::default();
        let [clipboard, risky, selected] =
            [Reply::Clipboard, Reply::Risky, Reply::Selected].map(|reply| reply("a".into()));
        assert!(!takes(guard, &clipboard), "nobody sees it");
        assert!(!takes(guard, &risky) && !takes(guard, &selected), "nobody asked");
        for request in [Request::Paste("a".into()), Request::Selected] {
            guard.note(&request);
        }
        assert!(takes(guard, &risky) && takes(guard, &selected));
        assert!(!takes(guard, &risky) && !takes(guard, &selected), "once is enough");
        let outputs = [Reply::Captured { text: "a".into(), is_cut: false }, Reply::Failed("a".into())];
        for output in &outputs {
            assert!(!takes(guard, output), "nor for this");
            guard.note(&Request::Capture(Capture { part: Part::Output, joined: true, colored: false }));
            assert!(takes(guard, output) && !takes(guard, output));
        }
        let colors = Colors { foreground: [0; 3], background: [0; 3], cursor: [0; 3], palette: [[0; 3]; 16] };
        let size = Size { cols: 1, rows: 1, cell: [1, 1] };
        guard.note(&Request::Attach { size, colors: Box::new(colors) });
        assert!(takes(guard, &clipboard));
        guard.note(&Request::Detach);
        assert!(!takes(guard, &clipboard));
        guard.note(&Request::Copy);
        assert!(takes(guard, &clipboard), "its user went somewhere else meanwhile");
        assert!(!takes(guard, &Reply::Held), "that's for a command");
        let notice = Reply::Notice(Notice { title: "a".into(), body: "b".into() });
        for reply in [
            Reply::Refused("a".into()),
            Reply::Taken,
            Reply::Link(None),
            Reply::Bell,
            notice,
            Reply::Alternate(true),
            Reply::Scrolled(Scrolled::default()),
        ] {
            assert!(takes(guard, &reply), "{reply:?}");
        }
        let status = |title: usize| Reply::Status(Box::new(Status { title: "a".repeat(title), ..Status::default() }));
        assert!(takes(guard, &status(LONGEST_NEWS / 2)) && !takes(guard, &status(LONGEST_NEWS)), "no title is so long");

        let piece = |bytes: usize| Reply::Pixels { picture: 1, size: [1, 1], pixels: vec![0; bytes] };
        let mut message = vec![];
        pack(&piece(MOST_PIXELS / 16), &mut message).unwrap();
        let mut passed = 0;
        while guard.takes(&message[4..]).is_ok() {
            passed += 1;
        }
        assert_eq!(passed, 15);
        assert!(
            takes(guard, &Reply::Screen(Box::<Screen>::default())) && takes(guard, &piece(1)),
            "that one shows them"
        );
    }
}
