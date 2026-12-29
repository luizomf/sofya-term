//! Files on their way to another machine, by an ssh of their own that runs `sofya relay --files` there. Where each one lands is
//! for that side to say, once it's whole. The other side never asks for one: what goes is what somebody pasted or dropped, and only
//! to the machine that the tab is of.

use std::{
    fs::File,
    io::{self, Read, Write},
    net::Shutdown,
    os::{fd::OwnedFd, unix::net::UnixStream},
    path::{Path, PathBuf},
    process::{Child, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread,
};

use sofya_cli::{Landed, Parcel, Ready, hear};

use super::{
    There,
    pipe::{NOT_FOUND, last_words},
};

/// How a `sofya` leaves that was asked for what it doesn't know.
const WRONG_USAGE: i32 = 2;
/// How ssh does when the way there is gone.
const CUT: i32 = 255;

/// Of all that goes at once, in bytes. More than this is a film, and nobody waits for that before they type.
const MOST: u64 = 1_000_000_000;

/// What Claude Code takes for a picture, by the end of its name.
const PICTURES: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

/// Something to send.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Load {
    File(PathBuf),
    /// The PNG that was in the clipboard.
    Picture(Vec<u8>),
}

impl Load {
    pub fn name(&self) -> String {
        match self {
            Self::File(path) => path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned(),
            Self::Picture(_) => "picture.png".into(),
        }
    }

    pub fn is_picture(&self) -> bool {
        match self {
            Self::File(path) => path
                .extension()
                .and_then(|ending| ending.to_str())
                .is_some_and(|ending| PICTURES.iter().any(|one| one.eq_ignore_ascii_case(ending))),
            Self::Picture(_) => true,
        }
    }

    /// Its bytes, and how many they are.
    fn open(&self) -> Result<(Box<dyn Read + '_>, u64), String> {
        match self {
            Self::File(path) => {
                let (file, size) = open(path)?;
                Ok((Box::new(file), size))
            }
            Self::Picture(bytes) => Ok((Box::new(bytes.as_slice()), bytes.len() as u64)),
        }
    }
}

fn open(path: &Path) -> Result<(File, u64), String> {
    // Before it's open, which something else than a file could hold forever.
    let about = path.metadata().map_err(|error| error.to_string())?;
    if about.is_dir() {
        return Err("it's a folder, and only files go there".into());
    }
    if !about.is_file() {
        return Err("it isn't a file".into());
    }
    let file = File::open(path).map_err(|error| error.to_string())?;
    let size = file.metadata().map_err(|error| error.to_string())?.len();
    Ok((file, size))
}

/// How many bytes are on their way, of how many.
#[derive(Default)]
struct Gone {
    sent: AtomicU64,
    all: AtomicU64,
    /// Each time that something went or came.
    stirs: AtomicU64,
    /// It's known how it went, and whoever waits is about to hear.
    is_over: AtomicBool,
}

/// What the other side says.
struct Heard<'a>(&'a UnixStream, &'a AtomicU64);

impl Read for Heard<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let size = self.0.read(bytes)?;
        self.1.fetch_add(1, Relaxed);
        Ok(size)
    }
}

/// Whoever drops it gives up on what it carries, and the other side keeps nothing of a file that isn't whole.
pub struct Courier {
    near: UnixStream,
    gone: Arc<Gone>,
    given_up: Arc<AtomicBool>,
}

impl Courier {
    /// How much of it has left, in hundredths.
    pub fn progress(&self) -> u64 {
        let [sent, all] = [&self.gone.sent, &self.gone.all].map(|count| count.load(Relaxed));
        sent.saturating_mul(100).checked_div(all).unwrap_or(0)
    }

    /// Another number whenever something moved. The way may be gone with nobody to say so, or whoever is there be stuck: see
    /// `sending.rs`.
    pub fn stirs(&self) -> u64 {
        self.gone.stirs.load(Relaxed)
    }

    /// Whether how it went is on its way to the app, which may have been busy with something else since.
    pub fn is_over(&self) -> bool {
        self.gone.is_over.load(Relaxed)
    }

    #[cfg(test)]
    pub fn finish(&self) {
        self.gone.is_over.store(true, Relaxed);
    }

    #[cfg(test)]
    pub fn idle() -> Self {
        Self { near: sofya_kernel::pair().unwrap().0, gone: Arc::default(), given_up: Arc::default() }
    }
}

impl Drop for Courier {
    fn drop(&mut self) {
        self.given_up.store(true, Relaxed);
        let _ = self.near.shutdown(Shutdown::Both); // it fails when all of it has arrived
    }
}

/// Why it stopped.
enum Trouble {
    /// Something with the file of this name, here.
    Here(String, String),
    /// Somebody else answered.
    Elsewhere,
    /// The disk there has no room for it.
    Full,
    /// The other side is gone, or the way to it, and the ssh knows why.
    There,
}

pub fn send(
    There { mut ssh, id, .. }: There,
    loads: Vec<Load>,
    tell: impl FnOnce(Result<Vec<String>, String>) + Send + 'static,
) -> io::Result<Courier> {
    let (near, far) = sofya_kernel::pair()?;
    let courier = Courier { near: near.try_clone()?, gone: Arc::default(), given_up: Arc::default() };
    let (gone, given_up) = (Arc::clone(&courier.gone), Arc::clone(&courier.given_up));
    ssh.stdin(OwnedFd::from(far.try_clone()?)).stdout(OwnedFd::from(far)).stderr(Stdio::piped());
    thread::Builder::new().name("courier".into()).spawn(move || {
        let sent = (|| {
            // All of them before any goes: half of what was dropped is of no use. And none stays open, as they may be many.
            let is_one = loads.len() == 1; // and its user knows which
            let with_name = |name: &str, why: String| if is_one { why } else { format!("{name}: {why}") };
            for load in &loads {
                let (_, size) = load.open().map_err(|why| with_name(&load.name(), why))?;
                gone.all.fetch_add(size, Relaxed);
            }
            let size = gone.all.load(Relaxed);
            if size > MOST {
                let what = if is_one { "it has" } else { "together they have" };
                return Err(format!("{what} more than 1 GB, which is the most that goes at once"));
            }
            let mut child = sofya_kernel::start(&mut ssh).map_err(|error| format!("ssh: {error}"))?;
            drop(ssh); // it has the other end, and nobody would notice when the child is gone
            let sent = carry(&near, &id, &loads, &gone);
            let _ = near.shutdown(Shutdown::Both); // or the other side waits for one more
            if given_up.load(Relaxed) || matches!(sent, Err(Trouble::Here(..) | Trouble::Elsewhere | Trouble::Full)) {
                let _ = child.kill(); // it may be over
            }
            let sent = sent.map_err(|trouble| match trouble {
                Trouble::Here(name, why) => with_name(&name, why),
                Trouble::Elsewhere => "that's another machine now".into(),
                Trouble::Full => "the disk there would be nearly full".into(),
                // Its last words may never end: what it started can hold on to them after it's gone.
                Trouble::There if given_up.load(Relaxed) => "nobody waits for it".into(),
                Trouble::There => why(&mut child),
            });
            let _ = thread::Builder::new().name("last words".into()).spawn(move || child.wait()); // nobody waits for that
            sent
        })();
        gone.is_over.store(true, Relaxed);
        tell(sent);
    })?;
    Ok(courier)
}

/// Returns where each one is there.
fn carry(mut near: &UnixStream, id: &str, loads: &[Load], gone: &Gone) -> Result<Vec<String>, Trouble> {
    let there = |_: io::Error| Trouble::There;
    let mut heard = Heard(near, &gone.stirs);
    let Ready { ready, room } = hear(&mut heard).map_err(there)?;
    if ready != id {
        return Err(Trouble::Elsewhere);
    }
    if gone.all.load(Relaxed) > room {
        return Err(Trouble::Full);
    }
    let mut bytes = vec![0; 1 << 16];
    let mut landed = vec![];
    for load in loads {
        let name = load.name();
        let (from, size) = load.open().map_err(|why| Trouble::Here(name.clone(), why))?;
        let parcel = Parcel { name: name.clone(), size };
        let mut line = serde_json::to_vec(&parcel).map_err(|error| there(error.into()))?;
        line.push(b'\n');
        near.write_all(&line).map_err(there)?;
        let mut from = from.take(size);
        while from.limit() > 0 {
            let read = from.read(&mut bytes).map_err(|error| Trouble::Here(name.clone(), error.to_string()))?;
            if read == 0 {
                return Err(Trouble::Here(name, "it got shorter on the way".into()));
            }
            near.write_all(&bytes[..read]).map_err(there)?;
            gone.sent.fetch_add(read as u64, Relaxed);
            gone.stirs.fetch_add(1, Relaxed);
        }
        landed.push(hear::<Landed>(&mut heard).map_err(there)?.landed);
    }
    Ok(landed)
}

fn why(child: &mut Child) -> String {
    let said = last_words(child);
    let said = said.trim_start_matches("sofya: ");
    match child.wait().map(|status| status.code()) {
        Ok(Some(NOT_FOUND)) => "there's no Sofya there".into(),
        Ok(Some(WRONG_USAGE)) => "the Sofya there is older, and takes no files".into(),
        Ok(Some(CUT) | None) | Err(_) if said.is_empty() => "the way there was cut".into(),
        Ok(Some(CUT) | None) | Err(_) => format!("the way there was cut: {said}"),
        Ok(Some(code)) if said.is_empty() => format!("it ended with status {code}"),
        Ok(Some(_)) => said.into(),
    }
}

#[cfg(test)]
mod tests {
    use std::{env, process::Command, sync::mpsc, time::Duration};

    use super::*;

    /// What comes of a load when the other side is this script.
    fn sent(script: &str, loads: Vec<Load>) -> Result<Vec<String>, String> {
        let mut ssh = Command::new("sh");
        ssh.args(["-c", script]);
        let there = There { ssh, id: "a1".into(), host: "studio".into() };
        let (tell, told) = mpsc::channel();
        let _courier = send(there, loads, move |how| tell.send(how).unwrap()).unwrap();
        told.recv_timeout(Duration::from_secs(10)).unwrap()
    }

    #[test]
    fn whoever_sent_something_hears_where_it_is_or_why_it_is_nowhere() {
        let picture = || vec![Load::Picture(b"123".to_vec())];
        let ready = r#"echo Welcome; echo '{"ready":"a1","room":5000000}'; read -r line; "#;
        let takes = format!(r#"{ready} head -c 3 > /dev/null; echo '{{"landed":"/a/picture.png"}}'; cat"#);
        assert_eq!(sent(&takes, picture()).unwrap(), ["/a/picture.png"]);
        for (script, why) in [
            (r#"echo '{"ready":"b2","room":5000000}'; cat"#, "that's another machine now"),
            ("echo 'sofya: relay takes nothing' >&2; exit 2", "the Sofya there is older, and takes no files"),
            ("exit 127", "there's no Sofya there"),
            ("exit 255", "the way there was cut"),
            ("echo 'ssh: no route' >&2; exit 255", "the way there was cut: no route"),
            (&format!("{ready} echo 'sofya: No space left' >&2; exit 1"), "No space left"),
        ] {
            assert_eq!(sent(script, picture()).unwrap_err(), why, "{script}");
        }
    }

    #[test]
    fn what_is_too_large_goes_nowhere() {
        let full = r#"echo '{"ready":"a1","room":2}'; cat"#;
        assert_eq!(sent(full, vec![Load::Picture(vec![1; 3])]).unwrap_err(), "the disk there would be nearly full");
        let path = env::temp_dir().join(format!("sofya-large-{}", std::process::id()));
        let film = |size| File::create(&path).unwrap().set_len(size).unwrap(); // it takes no room
        let asked = "echo asked >&2; exit 3";
        film(MOST + 1);
        let most = "more than 1 GB, which is the most that goes at once";
        assert_eq!(sent(asked, vec![Load::File(path.clone())]).unwrap_err(), format!("it has {most}"));
        film(MOST / 2 + 1);
        let two = vec![Load::File(path.clone()); 2];
        assert_eq!(sent(asked, two).unwrap_err(), format!("together they have {most}"));
        assert_eq!(sent(asked, vec![Load::File(path.clone())]).unwrap_err(), "asked", "that one may go");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn a_picture_is_told_by_its_name() {
        let is_picture = |name: &str| Load::File(name.into()).is_picture();
        assert!(is_picture("/a/b.png") && is_picture("/a b.JPEG") && Load::Picture(vec![]).is_picture());
        assert!(!is_picture("/a/keys.txt") && !is_picture("/a/png") && !is_picture("/a.png/b"));
    }

    #[test]
    fn what_is_no_file_goes_nowhere() {
        let gone = env::temp_dir().join("sofya-no-such-file");
        for (path, why) in [
            (env::temp_dir(), "it's a folder, and only files go there"),
            ("/dev/null".into(), "it isn't a file"),
            (gone, "No such file or directory (os error 2)"),
        ] {
            let load = Load::File(path);
            let name = load.name();
            assert_eq!(sent("exit 3", vec![load.clone()]).unwrap_err(), why);
            // Not even the one that could.
            let said = sent("echo asked >&2; exit 3", vec![Load::Picture(vec![1]), load]).unwrap_err();
            assert_eq!(said, format!("{name}: {why}"));
        }
    }

    /// An app has 256 files open at most, unless somebody says otherwise.
    #[test]
    fn many_files_at_once_are_open_one_at_a_time() {
        let path = env::temp_dir().join(format!("sofya-many-{}", std::process::id()));
        std::fs::write(&path, "123").unwrap();
        let loads = vec![Load::File(path.clone()); 30_000];
        let script = r#"echo '{"ready":"b2","room":5000000}'; cat"#;
        assert_eq!(sent(script, loads).unwrap_err(), "that's another machine now", "and no trouble with any of them");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn whoever_gives_up_on_it_ends_the_ssh() {
        let mut ssh = Command::new("sh");
        ssh.args(["-c", r#"echo '{"ready":"a1","room":5000000}'; head -c 1000000 > /dev/null; exec sleep 60"#]);
        let there = There { ssh, id: "a1".into(), host: "studio".into() };
        let (tell, told) = mpsc::channel();
        let courier = send(there, vec![Load::Picture(vec![0; 1 << 22])], move |how| tell.send(how).unwrap()).unwrap();
        while courier.progress() == 0 {
            thread::sleep(Duration::from_millis(5));
        }
        assert!(told.try_recv().is_err() && courier.progress() < 100);
        drop(courier);
        assert!(told.recv_timeout(Duration::from_secs(10)).unwrap().is_err());
    }
}
