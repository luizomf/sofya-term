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

    #[cfg(test)]
    pub fn idle() -> Self {
        Self { near: UnixStream::pair().unwrap().0, gone: Arc::default(), given_up: Arc::default() }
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
    /// The other side is gone, or the way to it, and the ssh knows why.
    There,
}

pub fn send(
    There { mut ssh, id, .. }: There,
    loads: Vec<Load>,
    tell: impl FnOnce(Result<Vec<String>, String>) + Send + 'static,
) -> io::Result<Courier> {
    let (near, far) = UnixStream::pair()?;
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
            let mut child = ssh.spawn().map_err(|error| format!("ssh: {error}"))?;
            drop(ssh); // it has the other end, and nobody would notice when the child is gone
            let sent = carry(&near, &id, &loads, &gone.sent);
            let _ = near.shutdown(Shutdown::Both); // or the other side waits for one more
            if given_up.load(Relaxed) || matches!(sent, Err(Trouble::Here(..) | Trouble::Elsewhere)) {
                let _ = child.kill(); // it may be over
            }
            let sent = sent.map_err(|trouble| match trouble {
                Trouble::Here(name, why) => with_name(&name, why),
                Trouble::Elsewhere => "that's another machine now".into(),
                Trouble::There => why(&mut child),
            });
            let _ = thread::Builder::new().name("last words".into()).spawn(move || child.wait()); // nobody waits for that
            sent
        })();
        tell(sent);
    })?;
    Ok(courier)
}

/// Returns where each one is there.
fn carry(mut near: &UnixStream, id: &str, loads: &[Load], sent: &AtomicU64) -> Result<Vec<String>, Trouble> {
    let there = |_: io::Error| Trouble::There;
    let Ready { ready } = hear(&mut near).map_err(there)?;
    if ready != id {
        return Err(Trouble::Elsewhere);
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
            sent.fetch_add(read as u64, Relaxed);
        }
        landed.push(hear::<Landed>(&mut near).map_err(there)?.landed);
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
        let ready = r#"echo Welcome; echo '{"ready":"a1"}'; read -r line; "#;
        let takes = format!(r#"{ready} head -c 3 > /dev/null; echo '{{"landed":"/a/picture.png"}}'; cat"#);
        assert_eq!(sent(&takes, picture()).unwrap(), ["/a/picture.png"]);
        for (script, why) in [
            (r#"echo '{"ready":"b2"}'; cat"#, "that's another machine now"),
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
        let script = r#"echo '{"ready":"b2"}'; cat"#;
        assert_eq!(sent(script, loads).unwrap_err(), "that's another machine now", "and no trouble with any of them");
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn whoever_gives_up_on_it_ends_the_ssh() {
        let mut ssh = Command::new("sh");
        ssh.args(["-c", r#"echo '{"ready":"a1"}'; head -c 1000000 > /dev/null; exec sleep 60"#]);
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
