//! Files from another machine, for a tab there that shows this one: what's pasted or dropped into it. `sofya relay --files` takes
//! them from its input, for as long as there are more: for each a line of JSON, a `Parcel`, and then its bytes. It begins by
//! saying which machine this is, in a line too, since nobody sends anything before that, and says where each file is once it's whole.
//!
//! They stay for a week, each in a folder of its own, so that none takes the place of another and each keeps its name.

use std::{
    fs::{self, DirBuilder, File},
    io::{self, ErrorKind, Read},
    os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use serde::{Deserialize, Serialize};
use sofya_panes::{List, chance, make_private};

use crate::{
    Done, Failure,
    relay::{Input, carry, hear, say},
};

/// Where they are, in the folder with all that Sofya has.
const FOLDER: &str = "files";
const WEEK: Duration = Duration::from_hours(7 * 24);
/// What a file is called until all of it is there.
const PART: &str = ".part";
/// Of a name, in bytes, on the systems that there are.
const LONGEST: usize = 255;
/// Of what's after its last dot. More than this is no ending.
const LONGEST_ENDING: usize = 16;

/// The first line that this side says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    /// See `List::machine`.
    pub ready: String,
}

/// What comes before the bytes of a file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Parcel {
    pub name: String,
    pub size: u64,
}

/// What's said after them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Landed {
    pub landed: String,
}

/// Until there are no more.
pub fn take(list: &List) -> Done {
    let folder = list.state().join(FOLDER);
    make_private(&folder)?;
    sweep(&folder);
    say(&Ready { ready: list.machine()? }, true)?;
    let mut input = Input::new()?;
    loop {
        let parcel: Parcel = match hear(&mut input) {
            Ok(parcel) => parcel,
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(None),
            Err(error) => return Err(silent(error)),
        };
        let path = land(&folder, &parcel, &mut input).map_err(silent)?;
        let landed =
            path.into_os_string().into_string().map_err(|_| "its folder has a name that isn't text".to_owned())?;
        say(&Landed { landed }, false)?;
    }
}

fn silent(error: io::Error) -> Failure {
    if error.kind() == ErrorKind::TimedOut { Failure::Silent } else { error.into() }
}

/// Puts the next bytes in a file with this name, or leaves nothing if they aren't all there. It never has that name before it's whole.
fn land(folder: &Path, Parcel { name, size }: &Parcel, from: &mut impl Read) -> io::Result<PathBuf> {
    let own = folder.join(chance()?.get(..12).unwrap_or_default()); // it's in what its user reads
    DirBuilder::new().mode(0o700).create(&own)?;
    let (part, path) = (own.join(PART), own.join(fitting(name)));
    let landed = (|| {
        let mut file = File::options().write(true).create_new(true).mode(0o600).open(&part)?;
        carry(&mut from.take(*size), &mut file)?;
        if file.metadata()?.len() != *size {
            return Err(io::Error::new(ErrorKind::UnexpectedEof, "it was cut on the way"));
        }
        fs::rename(&part, &path)
    })();
    if landed.is_err() {
        let _ = fs::remove_file(&part); // or `sweep` does, in a week
        let _ = fs::remove_dir(&own);
    }
    landed.map(|()| path)
}

/// The same name, or as much of it as a file may have here, and with no code that a terminal or a shell would obey.
fn fitting(name: &str) -> String {
    let name: String =
        name.chars().map(|letter| if letter == '/' || letter.is_control() { '_' } else { letter }).collect();
    if ["", ".", "..", PART].contains(&name.as_str()) {
        return "file".into();
    }
    if name.len() <= LONGEST {
        return name;
    }
    let ending = name.rfind('.').and_then(|dot| name.get(dot..)).filter(|ending| ending.len() <= LONGEST_ENDING);
    let ending = ending.unwrap_or_default();
    let room = name.floor_char_boundary(LONGEST - ending.len());
    format!("{}{ending}", name.get(..room).unwrap_or_default())
}

/// Takes out what came more than a week ago. What nobody can take out stays: whoever sends a file doesn't wait for that.
pub fn sweep(folder: &Path) {
    let Ok(folders) = fs::read_dir(folder) else { return };
    for own in folders.flatten() {
        // Not one that a link leads to.
        if own.file_type().is_ok_and(|kind| kind.is_dir()) {
            let _ = take_out(&own.path());
        }
    }
}

/// Only what `land` put there: a folder where somebody made another, or that has something else than files, is theirs by now.
fn take_out(own: &Path) -> io::Result<()> {
    let is_old = |changed: SystemTime| changed.elapsed().is_ok_and(|age| age > WEEK);
    if !is_old(own.symlink_metadata()?.modified()?) {
        return Ok(());
    }
    let mut files = vec![];
    for file in fs::read_dir(own)? {
        let file = file?;
        let about = file.metadata()?; // of a link, its own
        if !about.is_file() || !is_old(about.modified()?) {
            return Ok(());
        }
        files.push(file.path());
    }
    files.iter().try_for_each(fs::remove_file)?;
    fs::remove_dir(own)
}

/// The same, for the files that were sent to this machine.
pub fn sweep_all(list: &List) {
    sweep(&list.state().join(FOLDER));
}

#[cfg(test)]
mod tests {
    use std::{env, os::unix::fs::symlink, process};

    use super::*;

    /// Another build may be at the other side: what's here is only added to.
    #[test]
    fn what_a_line_says_stays_as_it_is() {
        let lines = [
            serde_json::to_string(&Ready { ready: "a1".into() }),
            serde_json::to_string(&Parcel { name: "a b.png".into(), size: 7 }),
            serde_json::to_string(&Landed { landed: "/a/b".into() }),
        ];
        let lines = lines.map(Result::unwrap);
        assert_eq!(lines, [r#"{"ready":"a1"}"#, r#"{"name":"a b.png","size":7}"#, r#"{"landed":"/a/b"}"#]);
    }

    #[test]
    fn a_file_keeps_its_name_unless_that_would_do_more_than_name_it() {
        for name in ["a b.png", "it's (1) & é.png", "Screenshot at 10.00.00\u{202f}AM.png", ".zshrc", "-rf", "🦀"] {
            assert_eq!(fitting(name), name);
        }
        assert_eq!(fitting("../../.ssh/authorized_keys"), ".._.._.ssh_authorized_keys");
        assert_eq!(fitting("a\nid\u{1b}[31m\0"), "a_id_[31m_");
        assert_eq!(["", ".", "..", ".part"].map(fitting), ["file"; 4]);
        let long = fitting(&format!("{}.png", "é".repeat(200)));
        assert!(long.len() <= LONGEST && long.len() > 250 && long.ends_with("é.png"), "{long}");
        assert_eq!(fitting(&"a.".repeat(200)).len(), LONGEST);
        assert_eq!(fitting(&format!("a.{}", "b".repeat(400))).len(), LONGEST);
    }

    #[test]
    fn a_file_is_there_whole_or_not_at_all() {
        let folder = env::temp_dir().join(format!("sofya-files-{}", process::id()));
        fs::create_dir(&folder).unwrap();
        let mut bytes = b"12345678".as_slice();
        let parcel = |size| Parcel { name: "a.png".into(), size };
        let one = land(&folder, &parcel(3), &mut bytes).unwrap();
        let other = land(&folder, &parcel(3), &mut bytes).unwrap();
        assert_eq!([&one, &other].map(|path| fs::read(path).unwrap()), [b"123", b"456"]);
        assert!(one != other && one.ends_with("a.png"));
        assert_eq!(land(&folder, &parcel(3), &mut bytes).unwrap_err().kind(), ErrorKind::UnexpectedEof);
        assert_eq!(fs::read_dir(&folder).unwrap().count(), 2, "nothing is left of that one");
        let empty = land(&folder, &parcel(0), &mut bytes).unwrap();
        assert_eq!(fs::read(empty).unwrap(), b"");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn what_came_goes_after_a_week_and_nothing_else_does() {
        let folder = env::temp_dir().join(format!("sofya-sweep-{}", process::id()));
        fs::create_dir(&folder).unwrap();
        let land = || land(&folder, &Parcel { name: "a".into(), size: 0 }, &mut io::empty()).unwrap();
        let old = SystemTime::now() - WEEK - Duration::from_mins(1);
        let age = |path: &Path| File::open(path).unwrap().set_modified(old).unwrap();
        let own = |file: &Path| file.parent().unwrap().to_owned();

        let [gone, new, edited, linked, shared] = [(); 5].map(|()| land());
        fs::create_dir(own(&shared).join("work")).unwrap();
        let precious = folder.join("precious");
        fs::write(&precious, "").unwrap();
        symlink(&precious, own(&linked).join("link")).unwrap();
        let elsewhere = folder.with_extension("elsewhere");
        fs::create_dir(&elsewhere).unwrap();
        fs::write(elsewhere.join("a"), "").unwrap();
        symlink(&elsewhere, folder.join("way")).unwrap();
        for path in [&gone, &linked, &shared, &precious, &elsewhere.join("a")] {
            age(path);
        }
        for path in [&gone, &edited, &linked, &shared].map(|path| own(path)).iter().chain([&elsewhere]) {
            age(path);
        }
        sweep(&folder);
        assert!(!own(&gone).exists());
        for path in [&new, &edited, &linked, &shared, &precious, &elsewhere.join("a")] {
            assert!(path.exists(), "{}", path.display());
        }
        fs::remove_dir_all(folder).unwrap();
        fs::remove_dir_all(elsewhere).unwrap();
    }
}
