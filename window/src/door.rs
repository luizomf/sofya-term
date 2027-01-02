//! The socket where the app hears from other `sofya` processes. For example `sofya -e COMMAND` hands its command to the
//! app that runs, which opens a tab for it.
//!
//! Whoever connects can start programs, as at the socket of a server. So this one is beside those, in a folder that
//! only the same user can open.

use std::{
    ffi::OsString,
    fs::File,
    io::{self, ErrorKind, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sofya_cli::Hop;
use sofya_panes::{List, listen};
use sofya_wire::{Inbox, pack};

use crate::{Outcome, sessions::SpawnRequest};

/// How long either side waits for something that the other has ready.
const PATIENCE: Duration = Duration::from_secs(2);
/// How long to wait after the app or the machine had no file or memory to accept a connection.
const PAUSE: Duration = Duration::from_millis(100);
/// How long a command waits for the app: enough to answer a question in one of its windows.
const LONGEST: Duration = Duration::from_secs(30);

/// The other side may be another build, so none of these ever changes, and new ones go last. One that isn't understood
/// gets no answer.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// Opens a tab that runs this.
    Open(SpawnRequest),
    /// This app has just started and wants the socket. There's no answer if the other one quits for it.
    Door,
    /// Shows this pane, in a new tab if it has none.
    Show(u32),
    /// Shows this pane in the tab that has the pane `from`, where somebody typed the command.
    Go { pane: u32, from: u32 },
    /// Shows a machine, given what ssh needs to get there: see `Hop`.
    Visit(Vec<OsString>),
    /// Whether a tab here has this pane, and no other window shows it.
    Has(u32),
    /// Shows or hides the status line in the window with this pane, or in all of them and those that open later.
    Status { pane: Option<u32>, shows: bool },
}

/// None if all went well, or else why not.
type Answer = Option<String>;

#[derive(Debug)]
pub struct Caller(UnixStream);

impl Caller {
    /// Whether it still waits. Somebody who pressed Control C, or for whom this took too long, doesn't expect it to be
    /// done later.
    pub fn waits(&mut self) -> bool {
        // It has nothing more to say, so reading only tells whether it left.
        let left = self.0.set_nonblocking(true).and_then(|()| self.0.read(&mut [0]));
        let waits = left.is_err_and(|error| error.kind() == ErrorKind::WouldBlock);
        waits && self.0.set_nonblocking(false).is_ok()
    }

    pub fn answer(mut self, answer: &Outcome<()>) {
        let answer: Answer = answer.as_ref().err().map(ToString::to_string);
        let _ = say(&mut self.0, &answer); // it may have left
    }
}

pub fn door(list: &List) -> PathBuf {
    list.state().join("door")
}

/// Asks the app that runs to show a pane, on behalf of the pane `from`. An app too old for `Go` hangs up, and then gets
/// a `Show`.
pub fn ask_to_show(door: &Path, pane: u32, from: Option<u32>) -> Option<Result<(), String>> {
    let went = from.and_then(|from| ask(door, &Ask::Go { pane, from }));
    went.or_else(|| ask(door, &Ask::Show(pane)))
}

/// Asks the app that runs. None if there's none, or it quit instead of answering.
pub fn ask(door: &Path, ask: &Ask) -> Option<Result<(), String>> {
    ask_within(door, ask, [PATIENCE, LONGEST])
}

/// The same for a machine, which may take long to answer.
pub fn ask_to_visit(door: &Path, way: Hop) -> Option<Result<(), String>> {
    ask_within(door, &Ask::Visit(way.into_words()), [LONGEST, PATIENCE])
}

/// Waits `short` in silence, then says so and waits `long`.
fn ask_within(door: &Path, ask: &Ask, [short, long]: [Duration; 2]) -> Option<Result<(), String>> {
    let mut stream = match sofya_kernel::connect(door) {
        Err(error) if is_shut(&error) => return None,
        Err(error) => return Some(Err(format!("nobody can tell whether the app runs: {error}"))),
        Ok(stream) => stream,
    };
    say(&mut stream, ask).ok()?;
    if !stirs(&stream, short) {
        sofya_cli::paint::complain("the app that runs is busy. Is there a question in one of its windows?", None);
        if !stirs(&stream, long) {
            // The app won't do it later, since it sees that nobody waits.
            return Some(Err("the app that runs doesn't answer".into()));
        }
    }
    let answer: Answer = hear(&mut stream).ok()??;
    Some(answer.map_or(Ok(()), Err))
}

/// Whether this error means that nobody listens at the socket.
fn is_shut(error: &io::Error) -> bool {
    [ErrorKind::NotFound, ErrorKind::ConnectionRefused].contains(&error.kind())
}

/// Whether the other side says something, or leaves, within this time.
fn stirs(stream: &UnixStream, within: Duration) -> bool {
    let end = Instant::now() + within;
    loop {
        let left = Timespec::try_from(end.saturating_duration_since(Instant::now())).unwrap_or_default();
        match poll(&mut [PollFd::new(stream, PollFlags::IN)], Some(&left)) {
            Err(rustix::io::Errno::INTR) => {}
            stirred => return stirred != Ok(0), // an error shows when it's read
        }
    }
}

/// Listens at the socket on a thread of its own, and calls `tell` for each request. If another app has the socket, it
/// keeps it unless it quits.
pub fn open(door: &Path, tell: impl Fn(Ask, Caller) + Send + 'static) -> io::Result<()> {
    // Two apps that start at once would both find nobody, and the second would take the socket from the first.
    let turn = File::options().create(true).truncate(false).write(true).open(door.with_file_name("door-lock"))?;
    turn.lock()?;
    let end = Instant::now() + PATIENCE;
    let there = sofya_kernel::connect(door).map(Some);
    if let Some(stream) = there.or_else(|error| if is_shut(&error) { Ok(None) } else { Err(error) })? {
        stream.set_read_timeout(Some(PATIENCE))?; // it may be waiting for its user
        if let Ok(Some(_)) = exchange::<Answer>(stream, &Ask::Door) {
            return Ok(());
        }
        while !sofya_kernel::connect(door).is_err_and(|error| is_shut(&error)) {
            if Instant::now() > end {
                return Ok(()); // it didn't quit after all
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    let listener = listen(door)?;
    drop(turn);
    thread::Builder::new().name("door".into()).spawn(move || -> ! {
        loop {
            let Ok(mut stream) = sofya_kernel::accept(&listener) else {
                thread::sleep(PAUSE); // until there are files again
                continue;
            };
            // Somebody who connects and says nothing would keep the others out.
            let heard = stream.set_read_timeout(Some(PATIENCE)).and_then(|()| hear(&mut stream));
            if let Ok(Some(ask)) = heard {
                tell(ask, Caller(stream));
            }
        }
    })?;
    Ok(())
}

fn exchange<T: DeserializeOwned>(mut stream: UnixStream, ask: &Ask) -> io::Result<Option<T>> {
    say(&mut stream, ask)?;
    hear(&mut stream)
}

fn say(stream: &mut UnixStream, message: &impl Serialize) -> io::Result<()> {
    let mut bytes = vec![];
    pack(message, &mut bytes)?;
    stream.write_all(&bytes)
}

/// None if the other side hung up.
fn hear<T: DeserializeOwned>(stream: &mut UnixStream) -> io::Result<Option<T>> {
    let mut inbox = Inbox::default();
    loop {
        if let Some(message) = inbox.take()? {
            return Ok(Some(message));
        }
        if !inbox.fill(stream)? {
            return Ok(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt, sync::mpsc};

    use super::*;
    use rustix::net::{AddressFamily, SocketAddrUnix, SocketType, bind, socket};

    use crate::folder::Folder;

    /// Leaves a socket that nobody listens to, as an app that crashed does. Nobody ever listened to this one, since a
    /// program that another test starts could inherit the listener and answer.
    fn abandon(path: &Path) {
        let socket = socket(AddressFamily::UNIX, SocketType::STREAM, None).unwrap();
        bind(socket, &SocketAddrUnix::new(path).unwrap()).unwrap();
    }

    fn place() -> (Folder, PathBuf) {
        let folder = Folder::new();
        let door = folder.join("door");
        (folder, door)
    }

    /// An app that gives this answer to all.
    fn app(door: &Path, answer: Option<Result<(), &'static str>>) -> mpsc::Receiver<Ask> {
        let (tell, told) = mpsc::channel();
        open(door, move |ask, caller| {
            tell.send(ask).unwrap_or_default();
            if let Some(answer) = answer {
                caller.answer(&answer.map_err(Into::into));
            }
        })
        .unwrap();
        told
    }

    #[test]
    fn a_command_arrives_as_it_was_typed() {
        let (_folder, door) = place();
        let odd = OsString::from_vec(vec![b'a', 0xff, b'\n']);
        let request = SpawnRequest {
            command: vec!["ssh".into(), "".into(), odd.clone()],
            folder: Some("/a folder".into()),
            environment: vec![("PATH".into(), odd)],
        };
        assert_eq!(ask(&door, &Ask::Open(request.clone())), None, "nobody is there");
        let told = app(&door, Some(Ok(())));
        assert_eq!(ask(&door, &Ask::Open(request.clone())), Some(Ok(())));
        assert_eq!(told.recv().unwrap(), Ask::Open(request));
    }

    /// Another build may be at the other side.
    #[test]
    fn what_is_asked_keeps_its_bytes() {
        let bytes = |ask: &Ask| {
            let mut bytes = vec![];
            pack(ask, &mut bytes).unwrap();
            bytes
        };
        let request = SpawnRequest {
            command: vec!["ls".into()],
            folder: Some("/a".into()),
            environment: vec![("A".into(), "b".into())],
        };
        assert_eq!(bytes(&Ask::Open(request))[4..], *b"\0\x01\0\x02ls\x01\x02/a\x01\0\x01A\0\x01b");
        assert_eq!(bytes(&Ask::Door)[4..], [1]);
        assert_eq!(bytes(&Ask::Show(300))[4..], [2, 0xac, 2]);
        assert_eq!(bytes(&Ask::Go { pane: 300, from: 5 })[4..], [3, 0xac, 2, 5]);
        assert_eq!(bytes(&Ask::Visit(vec!["box".into()]))[4..], *b"\x04\x01\0\x03box");
        assert_eq!(bytes(&Ask::Has(300))[4..], [5, 0xac, 2]);
        assert_eq!(bytes(&Ask::Status { pane: Some(5), shows: true })[4..], [6, 1, 5, 1]);
        assert_eq!(bytes(&Ask::Status { pane: None, shows: false })[4..], [6, 0, 0]);
    }

    #[test]
    fn whoever_asks_hears_what_went_wrong() {
        let (_folder, door) = place();
        app(&door, Some(Err("there are too many")));
        assert_eq!(ask(&door, &Ask::Door), Some(Err("there are too many".into())));
    }

    #[test]
    fn a_stranger_costs_nothing_but_its_own_call() {
        let (_folder, door) = place();
        let told = app(&door, Some(Ok(())));
        let mut stranger = sofya_kernel::connect(&door).unwrap();
        stranger.write_all(&[3, 0, 0, 0, 99, 99, 99]).unwrap();
        let answer: Option<Answer> = hear(&mut stranger).unwrap();
        assert_eq!(answer, None, "from a build that asks for more than this one knows");
        assert_eq!(ask(&door, &Ask::Door), Some(Ok(())));
        assert_eq!(told.recv().unwrap(), Ask::Door);
    }

    #[test]
    fn a_pane_shows_where_it_was_asked_for_unless_the_app_is_too_old_to_know() {
        let (_folder, door) = place();
        assert_eq!(ask_to_show(&door, 7, Some(5)), None, "nobody is there");
        let told = app(&door, Some(Ok(())));
        for (from, asked) in [(Some(5), Ask::Go { pane: 7, from: 5 }), (None, Ask::Show(7))] {
            assert_eq!(ask_to_show(&door, 7, from), Some(Ok(())));
            assert_eq!(told.recv().unwrap(), asked);
        }

        let (_folder, door) = place();
        let old = listen(&door).unwrap();
        let old = thread::spawn(move || {
            drop(sofya_kernel::accept(&old).unwrap());
            let mut stream = sofya_kernel::accept(&old).unwrap();
            let asked = hear::<Ask>(&mut stream).unwrap();
            Caller(stream).answer(&Ok(()));
            asked
        });
        assert_eq!(ask_to_show(&door, 7, Some(5)), Some(Ok(())));
        assert_eq!(old.join().unwrap(), Some(Ask::Show(7)));
    }

    #[test]
    fn an_app_that_stays_keeps_the_door() {
        let (_folder, door) = place();
        let first = app(&door, Some(Ok(())));
        let second = app(&door, Some(Ok(())));
        assert_eq!(first.recv().unwrap(), Ask::Door, "asked for by the second");
        ask(&door, &Ask::Open(SpawnRequest::default())).unwrap().unwrap();
        assert_eq!(first.recv().unwrap(), Ask::Open(SpawnRequest::default()));
        assert!(second.try_recv().is_err());
    }

    /// An older app with no window hangs up, and quits a moment later.
    #[test]
    fn an_app_that_leaves_gives_its_door_to_the_one_that_asked() {
        let (_folder, door) = place();
        let old = listen(&door).unwrap();
        let old = thread::spawn(move || {
            let mut stream = sofya_kernel::accept(&old).unwrap();
            let asked = hear::<Ask>(&mut stream).unwrap();
            drop(stream);
            thread::sleep(Duration::from_millis(100)); // it still listens meanwhile
            asked
        });
        let new = app(&door, Some(Ok(())));
        assert_eq!(old.join().unwrap(), Some(Ask::Door));
        ask(&door, &Ask::Open(SpawnRequest::default())).unwrap().unwrap();
        assert_eq!(new.recv().unwrap(), Ask::Open(SpawnRequest::default()));
    }

    #[test]
    fn a_command_is_for_the_caller_when_the_app_leaves_instead() {
        let (_folder, door) = place();
        app(&door, None);
        assert_eq!(ask(&door, &Ask::Open(SpawnRequest::default())), None);
    }

    #[test]
    fn a_command_that_nobody_takes_is_given_up_and_not_run_later() {
        let (_folder, door) = place();
        let (tell, told) = mpsc::channel();
        open(&door, move |ask, caller| tell.send((ask, caller)).unwrap_or_default()).unwrap();
        let moment = Duration::from_millis(50);
        let asked = ask_within(&door, &Ask::Open(SpawnRequest::default()), [moment, moment]);
        assert_eq!(asked, Some(Err("the app that runs doesn't answer".into())));
        let (_, mut caller) = told.recv().unwrap();
        let end = Instant::now() + LONGEST;
        // A process that another test starts may hold its socket for a moment.
        while caller.waits() {
            assert!(Instant::now() < end, "it left");
            thread::yield_now();
        }
        let answered = thread::scope(|scope| {
            let asks = scope.spawn(|| ask_within(&door, &Ask::Open(SpawnRequest::default()), [moment, LONGEST]));
            let (_, mut caller) = told.recv().unwrap();
            thread::sleep(3 * moment);
            assert!(caller.waits());
            caller.answer(&Ok(()));
            asks.join().unwrap()
        });
        assert_eq!(answered, Some(Ok(())));
    }

    #[test]
    fn of_those_that_start_at_once_one_has_the_door_and_all_can_reach_it() {
        let (_folder, door) = place();
        abandon(&door);
        let (tell, told) = mpsc::channel();
        thread::scope(|scope| {
            for app in 0..8 {
                let (door, tell) = (&door, tell.clone());
                scope.spawn(move || {
                    let heard = move |ask, caller: Caller| {
                        tell.send((app, ask)).unwrap_or_default();
                        caller.answer(&Ok(()));
                    };
                    open(door, heard).unwrap();
                });
            }
        });
        let asked: Vec<_> = told.try_iter().collect();
        assert_eq!(asked.len(), 7, "each of the others asked: {asked:?}");
        assert!(asked.iter().all(|(app, _)| *app == asked[0].0), "the same one: {asked:?}");
    }

    #[test]
    fn a_door_that_nobody_minds_is_taken() {
        let (_folder, door) = place();
        abandon(&door);
        let told = app(&door, Some(Ok(())));
        ask(&door, &Ask::Door).unwrap().unwrap();
        assert_eq!(told.recv().unwrap(), Ask::Door);
    }
}
