//! Where the app hears from another `sofya`. One typed as `sofya -e COMMAND` leaves the command to
//! the app that runs, which opens a tab for it.
//!
//! Whoever knocks can start programs, as whoever reaches a server can: the door is a socket beside
//! theirs, which only the same user can open.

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

/// How long either side waits for what the other has ready.
const PATIENCE: Duration = Duration::from_secs(2);
/// Before it tries again to let somebody in, when the app or the machine has no more files or memory for that.
const PAUSE: Duration = Duration::from_millis(100);
/// How long a command waits for the app to take it: enough to answer a question in one of its windows.
const LONGEST: Duration = Duration::from_secs(30);

/// Another build may be at the other side: new ones go last, and none changes. One that isn't
/// understood gets no answer.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Ask {
    /// Runs this in a tab.
    Open(SpawnRequest),
    /// This app has started, and wants the door. No answer when the other leaves it.
    Door,
    /// Shows this pane, in a new tab if it has none.
    Show(u32),
    /// The same, but in the tab that has the pane `from`, where somebody typed it.
    Go { pane: u32, from: u32 },
    /// Shows a machine, by what an ssh needs to get there: see `Hop`.
    Visit(Vec<OsString>),
    /// Whether a tab here has this pane, and no other window shows it: all is well then.
    Has(u32),
}

/// None if all went well, or why it didn't.
type Answer = Option<String>;

/// Whoever asked, and waits.
#[derive(Debug)]
pub struct Caller(UnixStream);

impl Caller {
    /// Whoever gave up, with Control C or because this took too long, doesn't expect it done later.
    pub fn waits(&mut self) -> bool {
        // It has nothing more to say, so what it could send is its leaving.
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

/// Asks the app that runs to show a pane, which was asked for in the pane `from`. One from before that could be said
/// hangs up, and gives it a tab.
pub fn ask_to_show(door: &Path, pane: u32, from: Option<u32>) -> Option<Result<(), String>> {
    let went = from.and_then(|from| ask(door, &Ask::Go { pane, from }));
    went.or_else(|| ask(door, &Ask::Show(pane)))
}

/// Asks the app that runs. None if there isn't one, or it left instead of answering.
pub fn ask(door: &Path, ask: &Ask) -> Option<Result<(), String>> {
    ask_within(door, ask, [PATIENCE, LONGEST])
}

/// The same, for a machine that may take long to answer, or never do.
pub fn ask_to_visit(door: &Path, way: Hop) -> Option<Result<(), String>> {
    ask_within(door, &Ask::Visit(way.into_words()), [LONGEST, PATIENCE])
}

/// The first wait is in silence.
fn ask_within(door: &Path, ask: &Ask, [short, long]: [Duration; 2]) -> Option<Result<(), String>> {
    let mut stream = match sofya_kernel::connect(door) {
        Err(error) if is_shut(&error) => return None,
        Err(error) => return Some(Err(format!("nobody can tell whether the app runs: {error}"))),
        Ok(stream) => stream,
    };
    say(&mut stream, ask).ok()?;
    if !stirs(&stream, short) {
        eprintln!("sofya: the app that runs is busy. Is there a question in one of its windows?");
        if !stirs(&stream, long) {
            // It won't do it later: it sees that nobody waits.
            return Some(Err("the app that runs doesn't answer".into()));
        }
    }
    let answer: Answer = hear(&mut stream).ok()??;
    Some(answer.map_or(Ok(()), Err))
}

/// Whether that's what a door with nobody behind it says. Of any other error it's not known.
fn is_shut(error: &io::Error) -> bool {
    [ErrorKind::NotFound, ErrorKind::ConnectionRefused].contains(&error.kind())
}

/// Whether the other side says something, or leaves, before so long.
fn stirs(stream: &UnixStream, within: Duration) -> bool {
    let end = Instant::now() + within;
    loop {
        let left = Timespec::try_from(end.saturating_duration_since(Instant::now())).unwrap_or_default();
        match poll(&mut [PollFd::new(stream, PollFlags::IN)], Some(&left)) {
            Err(rustix::io::Errno::INTR) => {}
            stirred => return stirred != Ok(0), // what went wrong shows when it's read
        }
    }
}

/// From now on `tell` hears, on a thread of its own, of all who ask. Another app that runs keeps the
/// door, unless it leaves.
pub fn open(door: &Path, tell: impl Fn(Ask, Caller) + Send + 'static) -> io::Result<()> {
    // Two that start at once would both find nobody, and the second would shut out the first.
    let turn = File::options().create(true).truncate(false).write(true).open(door.with_file_name("door-lock"))?;
    turn.lock()?;
    let end = Instant::now() + PATIENCE;
    let there = sofya_kernel::connect(door).map(Some);
    if let Some(stream) = there.or_else(|error| if is_shut(&error) { Ok(None) } else { Err(error) })? {
        stream.set_read_timeout(Some(PATIENCE))?; // it may be waiting for its user, and so for long
        if let Ok(Some(_)) = exchange::<Answer>(stream, &Ask::Door) {
            return Ok(());
        }
        while !sofya_kernel::connect(door).is_err_and(|error| is_shut(&error)) {
            if Instant::now() > end {
                return Ok(()); // it stays after all
            }
            thread::sleep(Duration::from_millis(10));
        }
    }
    let listener = listen(door)?;
    drop(turn);
    thread::Builder::new().name("door".into()).spawn(move || -> ! {
        loop {
            let Ok(mut stream) = sofya_kernel::accept(&listener) else {
                thread::sleep(PAUSE); // whoever knocks waits until there are files again
                continue;
            };
            // Whoever connects and says nothing would keep the others out.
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

/// None if the other side hung up instead.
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

    /// Leaves a socket that nobody listens to, as a program that crashed does. Nobody ever listened to
    /// this one: a program that another test starts may get hold of a listener, and answer for it.
    fn abandon(path: &Path) {
        let socket = socket(AddressFamily::UNIX, SocketType::STREAM, None).unwrap();
        bind(socket, &SocketAddrUnix::new(path).unwrap()).unwrap();
    }

    fn place() -> (Folder, PathBuf) {
        let folder = Folder::new();
        let door = folder.join("door");
        (folder, door)
    }

    /// Opens a door whose app does as it's told.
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

    /// Another build may be at the other side, so these stay as they are.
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

    /// An old build with no window hangs up instead of answering, and is gone a moment later.
    #[test]
    fn an_app_that_leaves_gives_its_door_to_the_one_that_asked() {
        let (_folder, door) = place();
        let old = listen(&door).unwrap();
        let old = thread::spawn(move || {
            let mut stream = sofya_kernel::accept(&old).unwrap();
            let asked = hear::<Ask>(&mut stream).unwrap();
            drop(stream);
            thread::sleep(Duration::from_millis(100)); // and still listens meanwhile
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

    /// One that crashed left its door behind.
    #[test]
    fn a_door_that_nobody_minds_is_taken() {
        let (_folder, door) = place();
        abandon(&door);
        let told = app(&door, Some(Ok(())));
        ask(&door, &Ask::Door).unwrap().unwrap();
        assert_eq!(told.recv().unwrap(), Ask::Door);
    }
}
