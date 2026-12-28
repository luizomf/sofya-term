//! `wait-for NAME` and `wait-for -S NAME`: how one script tells another that it may go on.
//!
//! Nobody is in charge of them: whoever waits leaves a file and holds it, and whoever tells takes away the files of all
//! that wait. With nobody waiting it leaves a mark, and the next one to wait takes it.

use std::{
    ffi::OsString,
    fs::{self, File, TryLockError},
    io::{self, ErrorKind},
    path::{Path, PathBuf},
    process, thread,
    time::{Duration, Instant},
};

use sofya_panes::{List, make_private};

use crate::{Done, Failure, parse_with};

const PACE: Duration = Duration::from_millis(20);

pub fn wait_for(list: &List, arguments: &[OsString]) -> Done {
    let given = parse_with("wait-for", arguments, "S", "", &["timeout="])?;
    let [name] = given.rest.as_slice() else {
        return Err(Failure::Usage("wait-for takes one name".into()));
    };
    if name.is_empty() {
        return Err(Failure::Usage("wait-for needs a name".into()));
    }
    let late = given.seconds("timeout").map_err(Failure::Usage)?.map(|timeout| Instant::now() + timeout);
    let channel = Channel::open(&list.state().join("channels"), &name.to_string_lossy())?;
    if given.has('S') {
        channel.tell()?;
        return Ok(None);
    }
    if channel.wait(late)? { Ok(None) } else { Err(Failure::Late) }
}

struct Channel {
    folder: PathBuf,
    /// A name with anything in it, as the beginning of one for a file.
    name: String,
}

impl Channel {
    fn open(folder: &Path, name: &str) -> io::Result<Self> {
        make_private(folder)?;
        let plain = |byte: u8| byte.is_ascii_alphanumeric() || b"-_".contains(&byte);
        let name = name.bytes().map(|byte| if plain(byte) { char::from(byte).into() } else { format!("%{byte:02x}") });
        Ok(Self { folder: folder.into(), name: name.collect() })
    }

    /// Nobody else comes or goes while this is held.
    fn turn(&self) -> io::Result<File> {
        let turn = File::options().create(true).truncate(false).write(true).open(self.folder.join(".lock"))?;
        turn.lock()?;
        Ok(turn)
    }

    fn mark(&self) -> PathBuf {
        self.folder.join(format!("{}.told", self.name))
    }

    fn tell(&self) -> io::Result<()> {
        let _turn = self.turn()?;
        let mut waited = false;
        for file in fs::read_dir(&self.folder)? {
            let path = file?.path();
            let is_its = path.file_stem().is_some_and(|stem| *stem == *self.name);
            if !is_its || path == self.mark() {
                continue;
            }
            // One that left without a word holds nothing.
            waited |= matches!(File::open(&path)?.try_lock(), Err(TryLockError::WouldBlock));
            fs::remove_file(path)?;
        }
        if !waited {
            File::create(self.mark())?;
        }
        Ok(())
    }

    /// False when the time is up.
    fn wait(&self, late: Option<Instant>) -> io::Result<bool> {
        let file = self.folder.join(format!("{}.{}", self.name, process::id()));
        let held = {
            let _turn = self.turn()?;
            if fs::remove_file(self.mark()).is_ok() {
                return Ok(true);
            }
            let held = File::create(&file)?;
            held.lock()?;
            held
        };
        while file.exists() {
            if late.is_some_and(|late| Instant::now() >= late) {
                let _turn = self.turn()?;
                // Unless it was told just now.
                return match fs::remove_file(&file) {
                    Err(error) if error.kind() == ErrorKind::NotFound => Ok(true),
                    removed => removed.map(|()| false),
                };
            }
            thread::sleep(PACE);
        }
        drop(held);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_word_reaches_who_waits_or_who_comes_next() {
        let folder = std::env::temp_dir().join(format!("sofya-channels-{}", process::id()));
        let channel = |name| Channel::open(&folder, name).unwrap();
        let soon = || Some(Instant::now() + Duration::from_millis(50));
        assert!(!channel("a/b").wait(soon()).unwrap(), "nobody told");
        channel("a/b").tell().unwrap();
        channel("a/b").tell().unwrap();
        assert!(!channel("a").wait(soon()).unwrap(), "that was another");
        assert!(channel("a/b").wait(soon()).unwrap(), "it was told before");
        assert!(!channel("a/b").wait(soon()).unwrap(), "once, however many times it was told");
        thread::scope(|scope| {
            let waits = scope.spawn(|| channel("a").wait(None).unwrap());
            while !folder.join(format!("a.{}", process::id())).exists() {
                thread::sleep(PACE);
            }
            channel("a").tell().unwrap();
            assert!(waits.join().unwrap());
        });
        assert!(!channel("a").wait(soon()).unwrap(), "who waited took it");
        fs::remove_dir_all(folder).unwrap();
    }
}
