//! Files from another machine, for a tab there that shows this one: what's pasted or dropped into it. `sofya relay --files` takes
//! them from its input, for as long as there are more: for each a line of JSON, a `Parcel`, and then its bytes. It begins by
//! saying which machine this is, in a line too, since nobody sends anything before that, and says where each file is once it's whole.
//!
//! They stay for a week, each in a folder of its own, so that none takes the place of another and each keeps its name.

use std::{
    fs::{self, DirBuilder, File},
    io::{self, ErrorKind, Read, Write as _},
    os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _},
    path::{Path, PathBuf},
    time::{Duration, Instant, SystemTime},
};

use rustix::fs::statvfs;
#[cfg(target_os = "linux")]
use rustix::fs::{AtFlags, CWD, StatxFlags, statx};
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
/// How many letters the name of a folder of ours has, all of them of a number in base 16.
const LETTERS: usize = 12;
/// Between the last byte of a file and its name, at most.
const LANDING: Duration = Duration::from_mins(1);
/// Between a folder and the file that's made for it, at most. It takes less than a millisecond.
const BIRTH: Duration = Duration::from_secs(1);
/// What stays free on the disk: a twentieth of it, and no more than this.
const FREE: u64 = 5_000_000_000;
/// While a file comes, an empty line says so as often as this: whoever sends it may have megabytes on the way.
const BEAT: Duration = Duration::from_secs(1);
/// Of a name, in bytes, on the systems that there are.
const LONGEST: usize = 255;
/// Of what's after its last dot. More than this is no ending.
const LONGEST_ENDING: usize = 16;

/// The first line that this side says.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ready {
    /// See `List::machine`.
    pub ready: String,
    /// How many bytes may come before the disk is nearly full. Whoever doesn't say takes what there is.
    #[serde(default = "no_end")]
    pub room: u64,
}

const fn no_end() -> u64 {
    u64::MAX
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
    sweep_in(&folder);
    say(&Ready { ready: list.machine()?, room: room(&folder) }, true)?;
    let mut input = Input::new()?;
    loop {
        let parcel: Parcel = match hear(&mut input) {
            Ok(parcel) => parcel,
            Err(error) if error.kind() == ErrorKind::UnexpectedEof => return Ok(None),
            Err(error) => return Err(silent(error)),
        };
        let path = land(&folder, &parcel, &mut Told::new(&mut input)).map_err(silent)?;
        let landed =
            path.into_os_string().into_string().map_err(|_| "its folder has a name that isn't text".to_owned())?;
        say(&Landed { landed }, false)?;
    }
}

/// What nobody can tell is no reason to take nothing: the disk itself says when it's full.
fn room(folder: &Path) -> u64 {
    statvfs(folder).map_or(u64::MAX, |disk| {
        let [free, all] = [disk.f_bavail, disk.f_blocks].map(|blocks| blocks.saturating_mul(disk.f_frsize));
        free.saturating_sub(FREE.min(all / 20))
    })
}

/// What comes in, and whoever sends it hears that it does.
struct Told<'a> {
    from: &'a mut Input,
    last: Instant,
}

impl<'a> Told<'a> {
    fn new(from: &'a mut Input) -> Self {
        Self { from, last: Instant::now() }
    }
}

impl Read for Told<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let size = self.from.read(bytes)?;
        if self.last.elapsed() >= BEAT {
            self.last = Instant::now();
            let mut out = io::stdout().lock();
            out.write_all(b"\n")?;
            out.flush()?;
        }
        Ok(size)
    }
}

fn silent(error: io::Error) -> Failure {
    if error.kind() == ErrorKind::TimedOut { Failure::Silent } else { error.into() }
}

/// Puts the next bytes in a file with this name, or leaves nothing if they aren't all there. It never has that name before it's whole.
fn land(folder: &Path, Parcel { name, size }: &Parcel, from: &mut impl Read) -> io::Result<PathBuf> {
    let own = folder.join(chance()?.get(..LETTERS).unwrap_or_default()); // it's in what its user reads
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

/// Takes out what came to this machine more than a week ago. What nobody can take out stays: nobody waits for that.
pub fn sweep(list: &List) {
    sweep_in(&list.state().join(FOLDER));
}

/// Not if a link leads there, which somebody else made.
fn sweep_in(folder: &Path) {
    let is_ours = folder.symlink_metadata().is_ok_and(|about| about.is_dir());
    let Some(folders) = is_ours.then(|| fs::read_dir(folder).ok()).flatten() else { return };
    for own in folders.flatten() {
        let name = own.file_name();
        let is_number = |name: &str| {
            name.len() == LETTERS && name.bytes().all(|letter| matches!(letter, b'0'..=b'9' | b'a'..=b'f'))
        };
        if name.to_str().is_some_and(is_number) && own.file_type().is_ok_and(|kind| kind.is_dir()) {
            let _ = take_out(&own.path());
        }
    }
}

/// When this was made, since 1970. Of a link, its own.
#[cfg(not(target_os = "linux"))]
fn born(path: &Path) -> io::Result<Duration> {
    path.symlink_metadata()?.created()?.duration_since(SystemTime::UNIX_EPOCH).map_err(io::Error::other)
}

/// The same. The standard library doesn't say it where it goes with musl, as our programs do.
#[cfg(target_os = "linux")]
fn born(path: &Path) -> io::Result<Duration> {
    let about = statx(CWD, path, AtFlags::SYMLINK_NOFOLLOW, StatxFlags::BTIME)?;
    if about.stx_mask & StatxFlags::BTIME.bits() == 0 {
        return Err(ErrorKind::Unsupported.into());
    }
    let seconds = u64::try_from(about.stx_btime.tv_sec).map_err(io::Error::other)?;
    Ok(Duration::new(seconds, about.stx_btime.tv_nsec))
}

/// Only what `land` put there, as it left it: one file, and nobody has changed it or its folder since. In doubt it stays.
fn take_out(own: &Path) -> io::Result<()> {
    let mut files = fs::read_dir(own)?;
    let (Some(file), None) = (files.next().transpose()?, files.next()) else { return Ok(()) };
    let (about, folder) = (file.metadata()?, own.symlink_metadata()?); // of a link, its own
    let (written, last) = (about.modified()?, folder.modified()?);
    // One that was saved over ours is another file, by the same name. A disk that doesn't know when they were made keeps them.
    let was_born_with_it = born(&file.path())?.checked_sub(born(own)?).is_some_and(|between| between <= BIRTH);
    // The folder last changed as the file got its name, right after its last byte. One that never did is from before that.
    let is_as_it_came =
        file.file_name() == PART || last.duration_since(written).is_ok_and(|between| between <= LANDING);
    let is_old = |changed: SystemTime| changed.elapsed().is_ok_and(|age| age > WEEK);
    if about.is_file() && was_born_with_it && is_as_it_came && is_old(written) && is_old(last) {
        fs::remove_file(file.path())?;
        fs::remove_dir(own)?; // which fails if there's something else by now
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{env, os::unix::fs::symlink, process, thread};

    #[cfg(target_os = "macos")]
    use std::{fs::FileTimes, os::darwin::fs::FileTimesExt as _};

    use super::*;

    /// Another build may be at the other side: what's here is only added to.
    #[test]
    fn what_a_line_says_stays_as_it_is() {
        let lines = [
            serde_json::to_string(&Ready { ready: "a1".into(), room: 9 }),
            serde_json::to_string(&Parcel { name: "a b.png".into(), size: 7 }),
            serde_json::to_string(&Landed { landed: "/a/b".into() }),
        ];
        let lines = lines.map(Result::unwrap);
        let short: Ready = serde_json::from_str(r#"{"ready":"a1"}"#).unwrap();
        assert_eq!(short, Ready { ready: "a1".into(), room: u64::MAX });
        assert_eq!(lines, [r#"{"ready":"a1","room":9}"#, r#"{"name":"a b.png","size":7}"#, r#"{"landed":"/a/b"}"#]);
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

    /// A folder for one test, with a file that landed there, and how to have it be from long ago.
    fn landed(folder: &Path, name: &str) -> PathBuf {
        land(folder, &Parcel { name: name.into(), size: 0 }, &mut io::empty()).unwrap()
    }

    fn age(paths: &[&Path]) {
        let old = SystemTime::now() - WEEK - Duration::from_mins(5);
        for path in paths {
            let file = File::open(path).unwrap();
            #[cfg(target_os = "macos")]
            let born = file.metadata().unwrap().created().unwrap();
            file.set_modified(old).unwrap();
            // A Mac has nothing born after it changed, and forgets when it was.
            #[cfg(target_os = "macos")]
            file.set_times(FileTimes::new().set_created(born)).unwrap();
        }
    }

    #[test]
    fn what_came_goes_after_a_week_and_nothing_else_does() {
        let folder = env::temp_dir().join(format!("sofya-sweep-{}", process::id()));
        fs::create_dir(&folder).unwrap();
        let own = |file: &Path| file.parent().unwrap().to_owned();
        let age_all = |file: &Path| age(&[file, &own(file)]);
        let [gone, new, edited, beside, linked, shared, other, swapped] = [(); 8].map(|()| landed(&folder, "a.png"));
        let part = own(&landed(&folder, "b")).join(PART);
        fs::rename(part.with_file_name("b"), &part).unwrap();

        let cropped = beside.with_file_name("a-cropped.png");
        fs::write(&cropped, "work").unwrap();
        age(&[&cropped]);
        symlink(&new, own(&linked).join("link")).unwrap();
        fs::create_dir(own(&shared).join("work")).unwrap();
        // The only one there, and of somebody who put it in the place of ours.
        fs::remove_file(&swapped).unwrap();
        let work = swapped.with_file_name("work");
        fs::write(&work, "").unwrap();
        let named = folder.join("notes");
        fs::rename(own(&other), &named).unwrap();
        let other = named.join("a.png");
        for file in [&gone, &part, &beside, &linked, &shared, &other] {
            age_all(file);
        }
        age(&[&own(&edited)]);
        // As an editor saves: another file, that gets the name of the first.
        let saved = landed(&folder, "a.png");
        thread::sleep(BIRTH + Duration::from_millis(200));
        let new_one = saved.with_file_name("a.png.tmp");
        fs::write(&new_one, "work").unwrap();
        fs::rename(&new_one, &saved).unwrap();
        age_all(&saved);
        let older = SystemTime::now() - 3 * WEEK;
        File::open(&work).unwrap().set_modified(older).unwrap();
        age(&[&own(&work)]);

        sweep_in(&folder);
        assert!(!own(&gone).exists() && !own(&part).exists());
        for path in [&new, &edited, &beside, &cropped, &linked, &shared, &other, &work, &saved] {
            assert!(path.exists(), "{}", path.display());
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_folder_that_a_link_leads_to_is_of_somebody_else() {
        let state = env::temp_dir().join(format!("sofya-links-{}", process::id()));
        let [elsewhere, within] = ["elsewhere", "within"].map(|name| state.join(name));
        for folder in [&state, &elsewhere, &within] {
            fs::create_dir(folder).unwrap();
        }
        let file = landed(&elsewhere, "a");
        let own = file.parent().unwrap();
        age(&[&file, own]);
        let link = state.join(FOLDER);
        symlink(&elsewhere, &link).unwrap();
        symlink(own, within.join("0123456789ab")).unwrap();
        sweep_in(&link);
        sweep_in(&within);
        assert!(file.exists());
        sweep_in(&elsewhere);
        assert!(!own.exists(), "it was old enough");
        fs::remove_dir_all(state).unwrap();
    }

    #[test]
    fn a_disk_keeps_some_room() {
        let room = room(&env::temp_dir());
        assert!(room < u64::MAX);
        assert_eq!(super::room(Path::new("/no/such/folder")), u64::MAX);
    }
}
