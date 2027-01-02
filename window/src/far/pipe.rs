//! The connection to a shell on another machine: an ssh that runs `sofya relay` there. To the app it's a socket like
//! that of a local server, and it can write to it before the other end is ready.
//!
//! The code in between says which version to speak, which only the other machine knows. It also reports the screens
//! that arrived, since ssh and the network could otherwise hold megabytes of old ones.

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
use sofya_wire::{AHEAD, IMAGES, Inbox, OUTPUTS, PATHS, Reply, Request, pack, shared};

use super::{Pace, There};
use crate::link::{OLDER, trusted};

/// Room for a whole screen, in bytes, as in the server.
const ROOM: usize = 1 << 18;
/// The longest message, in bytes.
const LONGEST: usize = 64 << 20;
/// The most bytes of pictures that no screen shows yet: what a server keeps for both of its screens.
const MOST_PIXELS: usize = 2 * IMAGES;
/// The most messages in a second, without the pieces of pictures, which cause no event in the app. A server sends some
/// 125 screens in a second at most, and little else.
const MOST_MESSAGES: u32 = 500;
/// The longest message that isn't a screen, a picture or a text that the app asked for, in bytes. Titles, notifications
/// and links are short, and each waits in the app for its turn.
const LONGEST_NEWS: usize = 1 << 16;
/// The longest message with rows ahead of time, in bytes: a large screen, where each cell has colors of its own.
const LONGEST_ROWS: usize = 1 << 22;

/// How much to read of what an ssh says when it fails, in bytes.
const LONGEST_WORDS: u64 = 1 << 20;
/// The longest last line of that to show, in letters.
const LONGEST_LINE: usize = 500;

enum Kind {
    Screen,
    Pixels,
    Clipboard,
    Selected,
    Output,
    Risky,
    Asks,
    Rows,
    Other,
    /// The app has no use for it.
    None,
}

/// The kind of each message, by its first byte, in the order of `Reply`, which never changes.
const KINDS: [Kind; 27] = [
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
    // The answers to commands.
    Kind::None,
    Kind::None,
    Kind::Output, // Failed
    Kind::None,
    Kind::Output, // Captured
    Kind::None,
    Kind::Asks,
    Kind::Other, // Scrolled
    Kind::None,  // Reported
    Kind::None,  // Doing
    Kind::None,  // Past
    Kind::Other, // Direct
    Kind::None,  // Touched
    Kind::Other, // Stands
    Kind::Rows,
];
const SCREEN: u8 = 1;
const PIXELS: u8 = 2;
const ROWS: u8 = 26;
const LINK: u8 = 7;
/// The exit code of a shell that found no such command.
pub const NOT_FOUND: i32 = 127;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The shell there has ended, or sleeps.
    Over,
    /// The connection was lost, and the shell may go on. Has what ssh said, if anything.
    Cut(String),
    /// The connection works, but what is there is of no use.
    Refused(String),
}

/// The app's end.
pub struct Pipe {
    pub stream: UnixStream,
    /// Comes after the end of the stream.
    pub verdict: Receiver<Verdict>,
}

/// Runs this command, which should reach the machine with this id.
pub fn open(There { ssh, id, host }: There) -> io::Result<Pipe> {
    let (stream, app) = sofya_kernel::pair()?;
    let _ = set_socket_send_buffer_size(&app, ROOM); // if this fails, it's only slower
    let (tell, verdict) = mpsc::channel();
    thread::Builder::new().name("pipe".into()).spawn(move || {
        let ended = carry(ssh, &app, &id, &host);
        let _ = app.shutdown(Shutdown::Both); // it fails when the app has closed it
        // The problem is on this side, and the shell there goes on.
        let _ = tell.send(ended.unwrap_or_else(|error| Verdict::Cut(error.to_string())));
    })?;
    Ok(Pipe { stream, verdict })
}

fn carry(mut ssh: Command, app: &UnixStream, id: &str, host: &str) -> io::Result<Verdict> {
    let (mut near, far) = sofya_kernel::pair()?;
    let _ = set_socket_send_buffer_size(&near, ROOM);
    ssh.stdin(OwnedFd::from(far.try_clone()?)).stdout(OwnedFd::from(far)).stderr(Stdio::piped());
    let mut child = sofya_kernel::start(&mut ssh)?;
    drop(ssh); // it has a copy of the other end, and would hide that the child is gone
    let Ok(Greeting { machine, versions }) = hear(&mut near) else { return Ok(verdict(&mut child, host)) };
    let version = shared(&versions).filter(|_| machine == id);
    let Some(version) = version else {
        child.kill()?;
        child.wait()?;
        let why = if machine == id { "the Sofya there is of another version" } else { "that's another machine now" };
        return Ok(Verdict::Refused(format!("{host}: {why}")));
    };
    // Both directions may have something to say to the app.
    let (to, out, guard) = (Mutex::new(near.try_clone()?), Mutex::new(app.try_clone()?), Mutex::default());
    app.set_read_timeout(Some(BEAT))?;
    thread::scope(|scope| {
        scope.spawn(|| {
            let _ = send(app, [&to, &out], &guard, version); // an error means that the other side is gone, and the other direction notices too
            let _ = near.shutdown(Shutdown::Write);
        });
        let _ = receive(&near, [&to, &out], &guard, version); // the same, or the app has closed it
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

/// Checks what comes from the other machine against what the app asked for. A server on this machine is trusted, but
/// another machine may have been taken over. It can do no more here than a program that runs in an ssh.
#[derive(Debug, Default)]
struct Guard {
    is_shown: bool,
    /// How many answers to these are on their way.
    copies: u32,
    pastes: u32,
    selected: u32,
    outputs: u32,
    /// Bytes of pictures since the last screen.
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

    /// Whether this message may pass.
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
            Some(Kind::Rows) => self.is_shown && message.len() <= LONGEST_ROWS,
            Some(Kind::Other) => message.len() <= LONGEST_NEWS,
            Some(Kind::Asks) => self.is_shown && message.len() <= LONGEST_NEWS,
            Some(Kind::None) | None => false, // the app has no use for it
        })
    }
}

/// Until the app hangs up. Requests that the server is too old for are answered here, to `out`.
fn send(
    mut app: &UnixStream,
    [to, out]: [&Mutex<UnixStream>; 2],
    guard: &Mutex<Guard>,
    version: u32,
) -> io::Result<()> {
    let mut inbox = Inbox::default();
    loop {
        match inbox.take()? {
            // `Seen` has to come before the first request for a screen.
            Some(Request::Hello(_)) if version < AHEAD => write(to, &[Request::Hello(version), Request::Seen])?,
            Some(Request::Hello(_)) => write(to, &[Request::Hello(version), Request::Seen, Request::Ahead])?,
            Some(Request::FindAny(at)) if version < PATHS => write(to, &[Request::Find(at)])?,
            Some(Request::Capture(_)) if version < OUTPUTS => write(out, &[Reply::Failed(OLDER.into())])?,
            Some(request) => {
                guard.lock().unwrap_or_else(PoisonError::into_inner).note(&request);
                write(to, &[request])?;
            }
            None => match inbox.fill(&mut app) {
                Ok(true) => {}
                Ok(false) => return Ok(()),
                // Shows the other side that somebody is still here. One `Seen` too many changes nothing.
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => write(to, &[Request::Seen])?,
                Err(error) => return Err(error),
            },
        }
    }
}

/// Until the server hangs up, or the connection is lost. The messages pass unchanged, but for a link of an old server.
fn receive(
    mut near: &UnixStream,
    [to, out]: [&Mutex<UnixStream>; 2],
    guard: &Mutex<Guard>,
    version: u32,
) -> io::Result<()> {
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
            if version < PATHS && body.first() == Some(&LINK) {
                let mut inbox = Inbox::default();
                inbox.fill(&mut message.as_slice())?;
                let Some(Reply::Link(link)) = inbox.take()? else { return Err(io::ErrorKind::InvalidData.into()) };
                write(out, &[Reply::Link(trusted(link, version))])?;
            } else {
                out.lock().unwrap_or_else(PoisonError::into_inner).write_all(&message)?;
            }
        }
        if matches!(body.first(), Some(&(SCREEN | ROWS))) {
            write(to, &[Request::Seen])?;
        }
        // The app does some work for each message, even of a tab in the background, so a flood would keep it from
        // anything else.
        if body.first() != Some(&PIXELS) {
            pace.wait();
        }
    }
}

/// Decides by the exit code of the ssh.
fn verdict(child: &mut Child, host: &str) -> Verdict {
    let said = last_words(child);
    match child.wait().map(|status| status.code()) {
        Ok(Some(0)) => Verdict::Over,
        Ok(Some(255) | None) | Err(_) => Verdict::Cut(said),
        Ok(Some(code)) => Verdict::Refused(refusal(code, &said, host)),
    }
}

/// Why a machine that can be reached is of no use.
pub fn refusal(code: i32, said: &str, host: &str) -> String {
    match said {
        _ if code == NOT_FOUND => format!("there's no Sofya on {host}"),
        "" => format!("{host}: it ended with status {code}"),
        said => format!("{host}: {}", said.trim_start_matches("sofya: ")),
    }
}

/// The last line that the ssh printed, without control characters, since it may go to the terminal where somebody typed
/// `sofya --host`. If it never stops printing, that's the last line of the beginning.
pub fn last_words(child: &mut Child) -> String {
    let mut said = vec![];
    if let Some(mut errors) = child.stderr.take() {
        let _ = errors.by_ref().take(LONGEST_WORDS).read_to_end(&mut said); // what came before an error still counts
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
        let floods = "echo first >&2; exec yes no >&2"; // `yes` ends once nobody reads it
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

    /// Otherwise a new message wouldn't work for other machines, and nothing would say why.
    #[test]
    fn each_message_that_there_is_was_thought_of_here() {
        let is_one = |number: usize| {
            let mut bytes = [&64_u32.to_le_bytes()[..], &[0; 64]].concat(); // zeros are valid for all of them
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
        write(&Mutex::new(app.try_clone().unwrap()), &[Request::Hello(OUTPUTS), ask, Request::FindAny([1, 2])])
            .unwrap();
        app.shutdown(Shutdown::Write).unwrap();
        let (to, out) = (Mutex::new(to), Mutex::new(near.try_clone().unwrap()));
        send(&near, [&to, &out], &Mutex::default(), OUTPUTS - 1).unwrap();
        drop((to, out, near));
        let (mut asked, mut heard) = (Inbox::default(), Inbox::default());
        while asked.fill(&mut far).unwrap() {}
        while heard.fill(&mut app).unwrap() {}
        let asked: Vec<Request> = std::iter::from_fn(|| asked.take().unwrap()).collect();
        // A machine that knows sites and no paths is asked for a site.
        assert_eq!(asked, [Request::Hello(OUTPUTS - 1), Request::Seen, Request::Find([1, 2])]);
        assert_eq!(heard.take().unwrap(), Some(Reply::Failed(OLDER.into())));
    }

    /// The app takes this for an answer of its own version.
    #[test]
    fn a_file_counts_only_from_a_machine_that_looked_for_it() {
        let link = |address: &str| Some(sofya_wire::Link { address: address.into(), start: [0, 0], cells: 1 });
        let (file, site) = (Reply::Link(link("file://other/a")), Reply::Link(link("https://a.b")));
        for (version, first) in [(PATHS - 1, Reply::Link(None)), (PATHS, file.clone())] {
            let ((mut app, out), (far, near)) = (sofya_kernel::pair().unwrap(), sofya_kernel::pair().unwrap());
            write(&Mutex::new(far.try_clone().unwrap()), &[file.clone(), site.clone()]).unwrap();
            far.shutdown(Shutdown::Write).unwrap();
            let (to, out) = (Mutex::new(near.try_clone().unwrap()), Mutex::new(out));
            receive(&near, [&to, &out], &Mutex::default(), version).unwrap_err(); // it hung up
            drop(out);
            let mut heard = Inbox::default();
            while heard.fill(&mut app).unwrap() {}
            let heard: Vec<Reply> = std::iter::from_fn(|| heard.take().unwrap()).collect();
            assert_eq!(heard, [first, site.clone()], "version {version}");
        }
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
            Reply::Direct(true),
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
