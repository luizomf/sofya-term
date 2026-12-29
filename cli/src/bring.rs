//! Puts Sofya on a machine that has none, by the ssh of its user: the server and the commands for Linux, which came with this
//! copy of it (`tools/kits.sh`). Nothing is downloaded, neither here nor there, and what goes there is never older than what it had.

use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, BufRead as _, BufReader, Read as _, Write as _},
    path::PathBuf,
    process::{Child, ChildStdin, ChildStdout, Stdio},
};

use sofya_panes::{is_installed, own_program, readable, text::quote};

use crate::far::{Hop, through};

/// What runs there, in any shell that has POSIX's words.
const SCRIPT: &str = include_str!("bring.sh");
/// Of what a shell may print before that, in bytes.
const LONGEST_NOISE: u64 = 1 << 20;
/// Of a name that a machine says, in letters: people read it in a question.
const LONGEST_NAME: usize = 128;
/// Another folder with kits, for tests.
const ELSEWHERE: &str = "SOFYA_KITS";
/// What takes it out again, once nothing of it runs, in any shell.
pub const TO_REMOVE: &str =
    "rm -rf ~/.local/bin/sofya ~/.local/bin/sofya-server ~/.local/share/sofya ~/.local/state/sofya";

/// Who wants it there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// Its user said yes to this machine, and to no other that may answer by the same name now.
    Agreed(There),
    /// They named the machine themselves.
    Asked,
    /// It was brought there before, and this one may be newer.
    Renews,
}

/// The programs for other machines, one file for each kind, as `tools/kits.sh` makes them.
struct Kits {
    folder: PathBuf,
    /// Of the commit that they are of, in seconds since 1970.
    date: u64,
    /// Each kind of processor, with the SHA-256 of its file.
    sums: Vec<(String, String)>,
}

impl Kits {
    /// Those that came with this program: in the app of a Mac, or where Linux has what a package shares.
    fn own() -> Option<Self> {
        if let Some(folder) = env::var_os(ELSEWHERE) {
            return Self::read(folder.into());
        }
        let program = own_program().ok()?;
        let above = program.parent()?.parent()?;
        ["Resources/kits", "share/sofya-term/kits", "kits"].iter().find_map(|folder| Self::read(above.join(folder)))
    }

    fn read(folder: PathBuf) -> Option<Self> {
        let about = fs::read_to_string(folder.join("about")).ok()?;
        let mut lines = about.lines();
        let date = lines.next()?.parse().ok()?;
        let sums = lines.filter_map(|line| line.split_once(' ')).map(|(kind, sum)| (kind.into(), sum.into())).collect();
        Some(Self { folder, date, sums })
    }

    /// The kind of the one for this machine, and its sum.
    fn find(&self, there: &There) -> Option<&(String, String)> {
        let kind = match there.kind.as_str() {
            "amd64" => "x86_64",
            "arm64" => "aarch64",
            kind => kind,
        };
        self.sums.iter().find(|(one, _)| one == kind).filter(|_| there.system == "Linux")
    }

    fn send(&self, there: &There, mut to: ChildStdin) -> io::Result<()> {
        let Some((kind, sum)) = self.find(there) else { return Ok(()) }; // `takes` said no
        let mut kit = File::open(self.folder.join(format!("{kind}.tar.gz")))?;
        // It fails when the other side leaves, which says why.
        let _ = writeln!(to, "{} {sum}", self.date).and_then(|()| io::copy(&mut kit, &mut to));
        Ok(())
    }

    /// Whether to put this build there, or why that can't be.
    fn takes(&self, there: &There, why: &Why) -> Result<bool, String> {
        if let Why::Agreed(seen) = why
            && !seen.is_same(there)
        {
            return Err(format!("another machine answers now: {there}, and it was {seen}"));
        }
        let is_wanted = *why != Why::Renews;
        let no = |why: String| if is_wanted { Err(why) } else { Ok(false) };
        match there.has {
            Has::Brought(theirs) if theirs >= self.date => Ok(false),
            Has::Nothing if !is_wanted => Ok(false),
            Has::Other => no("it has a Sofya that wasn't put there by this: update it as it was installed".into()),
            _ if there.system == "Darwin" => no("it's a Mac: there it's the app that has to be in Applications".into()),
            Has::Homeless => no(format!("{} has no home there, where Sofya could go", there.user)),
            Has::Closed => no(format!("{} can't write in {}/.local there, where Sofya goes", there.user, there.home)),
            _ if self.find(there).is_none() => no(format!("there's no Sofya for {} on {}", there.system, there.kind)),
            Has::Nothing | Has::Brought(_) => Ok(true),
        }
    }
}

/// Whether this copy of Sofya has something to bring.
#[must_use]
pub fn can_bring() -> bool {
    Kits::own().is_some()
}

/// What a machine says of itself, and of who comes to it by this way.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct There {
    system: String,
    kind: String,
    has: Has,
    pub user: String,
    pub name: String,
    pub home: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Has {
    Nothing,
    /// One that nobody brought by this, or that somebody changed since.
    Other,
    /// One that was brought, of this date.
    Brought(u64),
    /// No place that its user may write in, or none that is theirs.
    Closed,
    Homeless,
}

impl std::fmt::Display for There {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(to, "{}@{}", self.user, self.name)
    }
}

impl There {
    fn hear(from: &mut BufReader<ChildStdout>) -> io::Result<Option<Self>> {
        let mut noise = from.take(LONGEST_NOISE);
        let mut line = vec![];
        while noise.read_until(b'\n', &mut line)? > 0 {
            if let Some(there) = str::from_utf8(&line).ok().and_then(Self::read) {
                return Ok(Some(there));
            }
            line.clear();
        }
        Ok(None)
    }

    fn read(line: &str) -> Option<Self> {
        let words: Vec<_> = line.trim_end_matches('\n').splitn(7, ' ').collect();
        let ["sofya", system, kind, has, user, name, home] = words.as_slice() else { return None };
        let has = match *has {
            "none" => Has::Nothing,
            "other" => Has::Other,
            "closed" => Has::Closed,
            "homeless" => Has::Homeless,
            date => Has::Brought(date.parse().ok()?),
        };
        let [system, kind, user, name, home] =
            [system, kind, user, name, home].map(|word| readable(word).chars().take(LONGEST_NAME).collect());
        Some(Self { system, kind, has, user, name, home })
    }

    /// Whether there's a Sofya, whoever put it there.
    #[must_use]
    pub const fn has_one(&self) -> bool {
        matches!(self.has, Has::Other | Has::Brought(_))
    }

    /// Whether that's what a prompt calls so: this user, on this machine, by the first part of its name or by all of it.
    #[must_use]
    pub fn is_called(&self, user: &str, name: &str) -> bool {
        let first = |name: &str| name.split('.').next().unwrap_or_default().to_lowercase();
        user == self.user && first(name) == first(&self.name)
    }

    fn is_same(&self, other: &Self) -> bool {
        let who = |there: &Self| [&there.system, &there.kind, &there.user, &there.name, &there.home].map(Clone::clone);
        who(self) == who(other)
    }
}

/// What happens at the end of a way. `more` and `first` are as in `ssh`.
struct Visit {
    child: Child,
    to: ChildStdin,
    there: Option<There>,
}

impl Visit {
    fn begin(way: &[Hop], more: &[OsString], first: &[OsString]) -> Result<Self, String> {
        // The script comes in, and not on the line: csh takes no line break between quotes. dd reads no byte more than that.
        let line = format!("eval \"$(dd bs=1 count={} 2> /dev/null)\"", SCRIPT.len());
        let mut runs = OsString::from("exec sh -c ");
        runs.push(quote(line.as_ref()));
        // A person who typed this reads what ssh says, and may have to answer.
        let errors = if more.is_empty() { Stdio::inherit() } else { Stdio::piped() };
        let mut ssh = through(way, more, first, runs);
        let mut child = ssh
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(errors)
            .spawn()
            .map_err(|error| format!("ssh: {error}"))?;
        let pipes = child.stdin.take().zip(child.stdout.take());
        let (mut to, from) = pipes.ok_or("ssh has no pipes")?;
        let _ = to.write_all(SCRIPT.as_bytes()); // it fails when there's no way, which ssh says
        let there = There::hear(&mut BufReader::new(from)).map_err(|error| error.to_string())?;
        Ok(Self { child, to, there })
    }

    /// Waits for the end, with this for it to read, and says whether that went well.
    fn end(mut self, give: impl FnOnce(ChildStdin) -> io::Result<()>) -> Result<(), String> {
        let given = give(self.to);
        let mut said = String::new();
        if let Some(mut errors) = self.child.stderr.take() {
            let _ = errors.read_to_string(&mut said); // what came before that counts
        }
        let left = self.child.wait().map_err(|error| error.to_string())?;
        given.map_err(|error| error.to_string())?;
        if left.success() && self.there.is_some() {
            return Ok(());
        }
        let last = said.lines().map(str::trim).rfind(|line| !line.is_empty()).map(readable);
        Err(last.unwrap_or_else(|| "Sofya didn't get there".into()))
    }
}

/// Looks at the machine at the end of this way, and changes nothing there.
///
/// # Errors
/// When there's no way, in words for the user.
pub fn look_at(way: &[Hop], more: &[OsString]) -> Result<There, String> {
    let host = way.last().map_or_default(Hop::host);
    let visit = Visit::begin(way, more, &[])?;
    let there = visit.there.clone();
    let found = visit.end(|_| Ok(())).and_then(|()| there.ok_or_else(String::new));
    found.map_err(|why| format!("{host}: {why}"))
}

/// Whether this can put Sofya on this machine, which has none that runs.
///
/// # Errors
/// When it can't, in words for the user.
pub fn can_go(there: &There) -> Result<(), String> {
    let kits = Kits::own().ok_or_else(|| NO_KITS.to_owned())?;
    let takes = kits.takes(there, &Why::Asked).map_err(|why| format!("{there}: {why}"))?;
    let broken = || format!("{there}: the Sofya in {}/.local/bin there doesn't run", there.home);
    takes.then_some(()).ok_or_else(broken)
}

const NO_KITS: &str = "this copy of Sofya came without the programs for other machines";

/// Puts it at the end of this way, if there's none there or an older one that was brought too. Returns that machine, and whether
/// there was something to do.
///
/// # Errors
/// When it isn't there after this, in words for the user. What was there before is as it was.
pub fn bring(way: &[Hop], more: &[OsString], first: &[OsString], why: &Why) -> Result<(There, bool), String> {
    let host = way.last().map_or_default(Hop::host);
    let kits = Kits::own().ok_or_else(|| NO_KITS.to_owned())?;
    let visit = Visit::begin(way, more, first)?;
    let there = visit.there.clone();
    let takes = there.as_ref().map(|there| kits.takes(there, why)).transpose();
    let is_taken = matches!(takes, Ok(Some(true)));
    let ended = visit.end(|to| there.as_ref().filter(|_| is_taken).map_or(Ok(()), |there| kits.send(there, to)));
    let brought = takes.and(ended).and_then(|()| there.ok_or_else(String::new));
    brought.map(|there| (there, is_taken)).map_err(|why| format!("{host}: {why}"))
}

/// Brings a newer one, by a connection that is there, to a machine that has one that was brought. What runs there keeps its own.
///
/// # Errors
/// As `bring`.
pub fn renew(way: &[Hop], more: &[OsString], first: &[OsString]) -> Result<(), String> {
    // One that somebody tries changes nothing by itself, there as here.
    if !is_installed() && env::var_os(ELSEWHERE).is_none() || !can_bring() {
        return Ok(());
    }
    bring(way, more, first, &Why::Renews).map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KIND: &str = "x86_64";

    fn there(has: &str) -> There {
        There::read(&format!("sofya Linux {KIND} {has} me box.garden /home/of me\n")).unwrap()
    }

    fn kits() -> Kits {
        Kits { folder: PathBuf::new(), date: 20, sums: vec![(KIND.into(), "a sum".into())] }
    }

    #[test]
    fn a_machine_gets_what_is_newer_than_what_was_brought_there_and_what_others_put_there_stays() {
        for (has, asked, renews) in [
            ("none", Some(true), false),
            ("other", None, false),
            ("closed", None, false),
            ("homeless", None, false),
            ("10", Some(true), true),
            ("20", Some(false), false),
            ("30", Some(false), false),
        ] {
            assert_eq!(kits().takes(&there(has), &Why::Asked).ok(), asked, "{has}");
            assert_eq!(kits().takes(&there(has), &Why::Renews), Ok(renews), "{has}");
        }
        for other in ["Darwin arm64", "Linux armv7l", "FreeBSD amd64"] {
            let there = There::read(&format!("sofya {other} none me box /home/me")).unwrap();
            assert!(kits().takes(&there, &Why::Asked).is_err(), "{other}");
        }
    }

    #[test]
    fn a_yes_is_for_the_machine_that_the_question_was_about() {
        let seen = there("none");
        let agreed = Why::Agreed(seen.clone());
        assert_eq!(kits().takes(&seen, &agreed), Ok(true));
        let others = [
            There { name: "cave".into(), ..seen.clone() },
            There { user: "root".into(), ..seen.clone() },
            There { home: "/root".into(), ..seen },
        ];
        for other in others {
            assert!(kits().takes(&other, &agreed).unwrap_err().contains("another machine"), "{other}");
        }
    }

    #[test]
    fn a_machine_says_who_it_is_in_one_line_that_nothing_else_looks_like() {
        let there = there("none");
        assert_eq!([&*there.user, &*there.name, &*there.home], ["me", "box.garden", "/home/of me"]);
        for name in ["box", "box.garden", "BOX"] {
            assert!(there.is_called("me", name), "{name}");
        }
        for (user, name) in [("me", "3f2a9c1d0b7e"), ("me", ""), ("root", "box")] {
            assert!(!there.is_called(user, name), "{user}@{name}");
        }
        for noise in ["Welcome to box", "sofya", "sofya Linux x86_64 soon me box /", "sofya Linux x86_64 none", ""] {
            assert_eq!(There::read(noise), None, "{noise}");
        }
        let hostile = There::read(&format!("sofya Linux x86_64 none me {}\u{202e} /", "a".repeat(900))).unwrap();
        assert_eq!(hostile.name, "a".repeat(LONGEST_NAME));
    }
}
