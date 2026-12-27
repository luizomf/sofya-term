//! Which sessions there are, and which of them a window shows. Each is a server, and what's known
//! about them is in the files that they and their windows keep.

use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, ErrorKind},
    ops::RangeInclusive,
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::Once,
    thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use sofya_wire::Place;

use crate::{
    Outcome, create,
    note::{Note, forget},
    report, tmux,
};

/// How long a server may take to start.
const PATIENCE: Duration = Duration::from_secs(5);

/// The session that has no other name.
const FIRST: &str = "main";

/// One that a window may show.
#[derive(Debug)]
pub struct Session {
    pub name: String,
    pub stream: UnixStream,
    pub claim: Claim,
    pub place: Place,
    /// Where its last tab was.
    pub note: Note,
}

/// What to start in a new session. By default the user's shell, where and as this program is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Errand {
    pub command: Vec<OsString>,
    pub folder: Option<PathBuf>,
    /// All its variables, or none for those of this program.
    pub environment: Vec<(OsString, OsString)>,
}

/// A file that a window locks while it shows a session, so that others know. It's let go of even
/// if the window crashes. What's written in it is where that window was.
#[derive(Debug)]
pub struct Claim(File);

impl Claim {
    pub fn new(place: &Place) -> io::Result<Self> {
        File::options().create(true).truncate(false).write(true).open(notes(place)).map(Self)
    }

    /// Whether the session is ours, and was nobody else's.
    pub fn hold(&self) -> bool {
        self.0.try_lock().is_ok()
    }
}

/// What a window keeps for the next one that shows the same session.
pub fn write_note(place: &Place, note: &str) {
    if let Err(error) = fs::write(notes(place), note) {
        eprintln!("where the window was is lost: {error}");
    }
}

pub fn note(place: &Place) -> String {
    fs::read_to_string(notes(place)).unwrap_or_default()
}

fn notes(place: &Place) -> PathBuf {
    place.lock.with_extension("window")
}

/// This one, which another window loses. If it isn't there it starts, with a command.
pub fn join(name: &str, command: &[OsString]) -> Outcome<Session> {
    let place = Place::new(name)?;
    let claim = Claim::new(&place)?;
    let (stream, note) = match knock(&place)? {
        Some(_) if !command.is_empty() => {
            return Err(format!("the session {name} already runs something: choose another --session").into());
        }
        Some(stream) => (stream, Note::read(&place).unwrap_or_default()),
        None => {
            let left = Note::left(&place).filter(|_| command.is_empty());
            let note = left.unwrap_or_else(|| Note { command: command.into(), ..Note::default() });
            (start(&place, name, &note, &[])?, note)
        }
    };
    claim.hold(); // or the window that has it does, until it hears that it lost it
    // None of that one's tabs come along.
    Ok(Session { name: name.into(), stream, claim, place, note: Note { window: 0, ..note } })
}

/// A new one, in the first name that nobody uses, nor will when what the Mac ended comes back.
pub fn start_new(errand: Errand) -> Outcome<Session> {
    let Errand { command, folder, environment } = errand;
    let note = Note { folder, command, ..Note::default() };
    for number in 1_u32.. {
        let name = if number == 1 { FIRST.into() } else { number.to_string() };
        let place = Place::new(&name)?;
        let claim = Claim::new(&place)?;
        if claim.hold() && Note::left(&place).is_none() && knock(&place)?.is_none() {
            let stream = start(&place, &name, &note, &environment)?;
            return Ok(Session { name, stream, claim, place, note });
        }
    }
    Err("there are too many sessions".into())
}

/// All that run and have no window.
pub fn unseen() -> Outcome<Vec<Session>> {
    names()?.iter().filter_map(|name| take(name).transpose()).collect()
}

/// Those that the Mac ended when it was turned off, each with a new shell where the old one was.
pub fn lost() -> Outcome<Vec<Session>> {
    let mut found = vec![];
    for name in names()? {
        match start_again(&name) {
            Ok(session) => found.extend(session),
            Err(error) => report(&*error), // the others come all the same, and this one may next time
        }
    }
    Ok(found)
}

fn start_again(name: &str) -> Outcome<Option<Session>> {
    let place = Place::new(name)?;
    let Some(note) = Note::left(&place) else { return Ok(None) };
    let claim = Claim::new(&place)?;
    if !claim.hold() || knock(&place)?.is_some() {
        return Ok(None); // the name has another session by now
    }
    let stream = start(&place, name, &note, &[])?;
    Ok(Some(Session { name: name.into(), stream, claim, place, note }))
}

/// This one, if it runs and has no window.
pub fn take(name: &str) -> Outcome<Option<Session>> {
    static TOLD: Once = Once::new();
    let place = Place::new(name)?;
    let claim = Claim::new(&place)?;
    if !claim.hold() {
        return Ok(None);
    }
    let Some(stream) = knock(&place)? else { return Ok(None) };
    if version(&place).is_some() {
        let note = Note::read(&place).unwrap_or_default();
        return Ok(Some(Session { name: name.into(), stream, claim, place, note }));
    }
    // It must not keep anyone from having a shell.
    TOLD.call_once(|| {
        let end = how_to_end(&place);
        let news = format!("the session {name} is from another version. To end it, and what runs in it: {end}");
        report(&*Box::<dyn std::error::Error>::from(news));
    });
    Ok(None)
}

/// Forgets the tabs of shells that ended with no window to see it.
pub fn sweep() -> Outcome<()> {
    for name in names()? {
        let place = Place::new(&name)?;
        if Note::read(&place).is_some() && Claim::new(&place)?.hold() && alive(&place).is_none() {
            forget(&place);
        }
    }
    Ok(())
}

/// A server, and whether some window shows its session.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Server {
    pub place: Place,
    pub process: u32,
    pub seen: bool,
}

/// All that run, of whatever version.
pub fn servers() -> Outcome<Vec<Server>> {
    let mut servers = vec![];
    for name in names()? {
        let place = Place::new(&name)?;
        if let Some(process) = alive(&place) {
            let seen = !Claim::new(&place)?.hold();
            servers.push(Server { place, process, seen });
        }
    }
    Ok(servers)
}

/// The process of a server that answers: one that left leaves its number, which may be another
/// program's by now. To try its lock would tell too, and make one that is just starting give up.
pub fn alive(place: &Place) -> Option<u32> {
    UnixStream::connect(&place.socket).ok().and_then(|_| server(place).0)
}

/// Where the shell of a session is, or whatever it runs instead of one.
pub fn folder(place: &Place) -> Option<PathBuf> {
    sofya_kernel::folder(sofya_kernel::child(server(place).0?)?)
}

/// Where its user is, to begin something else there: with a tmux in front, in the pane that it shows.
pub fn folder_in_sight(place: &Place) -> Option<PathBuf> {
    let shell = sofya_kernel::child(server(place).0?)?;
    sofya_kernel::front(shell).and_then(tmux::folder).or_else(|| sofya_kernel::folder(shell))
}

/// Of all that run, and of those that did when the Mac was turned off.
fn names() -> Outcome<Vec<String>> {
    let files = fs::read_dir(directory()?)?.filter_map(|entry| Some(entry.ok()?.path()));
    let files = files.filter(|path| path.extension().is_some_and(|kind| kind == "sock" || kind == "tab"));
    Ok(in_order(files.filter_map(|path| Some(path.file_stem()?.to_str()?.to_owned())).collect()))
}

/// Where the files of all the sessions are. Nobody else can enter.
pub fn directory() -> Outcome<PathBuf> {
    Ok(Place::new(FIRST)?.socket.parent().ok_or("a socket is in a directory")?.into())
}

/// By age, as far as names tell: main, 2, 3 and so on, and then those that a person chose.
fn in_order(mut names: Vec<String>) -> Vec<String> {
    names.sort_by_key(|name| {
        let number = if name == FIRST { 1 } else { name.parse().unwrap_or(u32::MAX) };
        (number, name.clone())
    });
    names.dedup();
    names
}

/// The process of a server and the versions it speaks, as it wrote them down. The first version
/// wrote nothing, and the second only itself, or not even that.
fn server(place: &Place) -> (Option<u32>, RangeInclusive<u32>) {
    let said = fs::read_to_string(&place.lock).unwrap_or_default();
    let numbers: Vec<u32> = said.split_whitespace().map_while(|word| word.parse().ok()).collect();
    match numbers[..] {
        [] => (None, 1..=1),
        [process] => (Some(process), 2..=2),
        [process, only] => (Some(process), only..=only),
        [process, oldest, newest, ..] => (Some(process), oldest..=newest),
    }
}

/// In which one to talk to the server of this session. None if it knows none of ours.
pub fn version(place: &Place) -> Option<u32> {
    sofya_wire::shared(&server(place).1)
}

/// For a server of another version, which can't be asked to.
pub fn how_to_end(place: &Place) -> String {
    server(place).0.map_or_else(|| "pkill sofya-server".into(), |process| format!("kill {process}"))
}

/// None when nobody lives there.
fn knock(place: &Place) -> io::Result<Option<UnixStream>> {
    match UnixStream::connect(&place.socket) {
        Ok(stream) => Ok(Some(stream)),
        Err(error) if [ErrorKind::NotFound, ErrorKind::ConnectionRefused].contains(&error.kind()) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Starts a server, which is beside this program, for what the note says, and waits for it to answer.
fn start(place: &Place, session: &str, note: &Note, environment: &[(OsString, OsString)]) -> Outcome<UnixStream> {
    let program = env::current_exe()?.canonicalize()?.with_file_name("sofya-server");
    // Out of the app it has no name or reasons to show in a request for permission.
    let responsible = program.parent().is_some_and(|parent| parent.ends_with("Contents/MacOS"));
    let log = create(&place.log)?;
    let spawn = |folder: Option<&Path>| {
        let mut server = Command::new(&program);
        server.args(responsible.then_some("--responsible")).args(["--session", session]).args(&note.command);
        server.stdin(Stdio::null()).stdout(Stdio::null()).stderr(log.try_clone()?);
        if let Some(folder) = folder {
            server.current_dir(folder);
        }
        if !environment.is_empty() {
            server.env_clear().envs(environment.iter().map(|(name, value)| (name, value)));
        }
        // Or macOS keeps hundreds of megabytes ready for it, for good, after an image that took them.
        server.env("MallocLargeCache", "0");
        server.spawn()
    };
    // A folder may be gone, or not ours to enter any more, and a shell elsewhere is better than none.
    let server = spawn(note.folder.as_deref()).or_else(|_| spawn(None));
    let mut server = server.map_err(|error| format!("sofya-server didn't start: {error}"))?;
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
pub mod tests {
    use std::os::unix::net::UnixListener;

    use rustix::net::{AddressFamily, SocketAddrUnix, SocketType, bind, socket};

    use super::*;

    /// Leaves a socket that nobody listens to, as a program that crashed does. Nobody ever listened to
    /// this one: a program that another test starts may get hold of a listener, and answer for it.
    pub fn abandon(path: &Path) {
        let socket = socket(AddressFamily::UNIX, SocketType::STREAM, None).unwrap();
        bind(socket, &SocketAddrUnix::new(path).unwrap()).unwrap();
    }

    #[test]
    fn sessions_come_back_in_the_order_they_were_made() {
        let names = ["notes", "10", "main", "2", "bench", "main"].map(String::from).to_vec();
        assert_eq!(in_order(names), ["main", "2", "10", "bench", "notes"]);
    }

    #[test]
    fn a_server_says_who_it_is_and_what_it_speaks() {
        let directory = env::temp_dir().join(format!("sofya-server-{}", std::process::id()));
        let place = Place::inside(&directory, "main").unwrap();
        for (said, understood) in [
            ("", (None, 1..=1)),
            ("123", (Some(123), 2..=2)),
            ("123 7", (Some(123), 7..=7)),
            ("123 2 7", (Some(123), 2..=7)),
        ] {
            fs::write(&place.lock, said).unwrap();
            assert_eq!(server(&place), understood, "{said:?}");
        }
        fs::remove_dir_all(&directory).unwrap();
    }

    #[test]
    fn a_number_counts_only_while_its_server_answers() {
        let directory = env::temp_dir().join(format!("sofya-alive-{}", std::process::id()));
        let place = Place::inside(&directory, "main").unwrap();
        fs::write(&place.lock, "123 2").unwrap();
        assert_eq!(alive(&place), None);
        abandon(&place.socket);
        assert_eq!(alive(&place), None, "it crashed, and left its socket");
        fs::remove_file(&place.socket).unwrap();
        let _listener = UnixListener::bind(&place.socket).unwrap();
        assert_eq!(alive(&place), Some(123));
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
        let end = Instant::now() + Duration::from_secs(5);
        // A process that another test starts may hold the file for a moment.
        while !second.hold() {
            assert!(Instant::now() < end, "the first window closed, or crashed");
            thread::yield_now();
        }
        fs::remove_dir_all(&directory).unwrap();
    }
}
