//! Puts Sofya on a machine that has none, over the user's ssh: the server and the commands for Linux, which come with
//! this copy (`tools/kits.sh`). Nothing is downloaded on either side, and a newer build is never replaced by an older
//! one.

mod visit;

use std::{
    env,
    ffi::OsString,
    fs::{self, File},
    io::{self, Write as _},
    path::PathBuf,
    process::ChildStdin,
};

use sofya_panes::{is_installed, own_program, readable};
pub use visit::longest_wait;
use visit::{TO_LEAVE, TO_TAKE, Visit};

use crate::far::Hop;

const LONGEST_NAME: usize = 64;
const LONGEST_PATH: usize = 128;
/// Another folder with kits, for tests.
const ELSEWHERE: &str = "SOFYA_KITS";
/// Removes it all, in any shell, once nothing of it runs.
pub const TO_REMOVE: &str =
    "rm -rf ~/.local/bin/sofya ~/.local/bin/sofya-server ~/.local/share/sofya ~/.local/state/sofya";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Why {
    /// The user said yes to this machine, and not to another that may answer by the same name now.
    Agreed(There),
    /// The user named the machine in a command.
    Asked,
    /// It was put there before, and this copy may be newer.
    Renews,
}

/// The programs for other machines, one file for each kind of processor, as `tools/kits.sh` makes them.
struct Kits {
    folder: PathBuf,
    /// When their commit was made, in seconds since 1970.
    date: u64,
    /// Each kind of processor, with the SHA-256 of its file.
    sums: Vec<(String, String)>,
}

impl Kits {
    /// The kits that came with this program: inside the app on a Mac, or in the package's shared folder on Linux.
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

    /// The kind of processor and the sum of the kit for this machine.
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
        // A write fails when the other side leaves, and it says why by itself.
        let _ = writeln!(to, "{} {sum}", self.date).and_then(|()| io::copy(&mut kit, &mut to));
        Ok(())
    }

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

#[must_use]
pub fn can_bring() -> bool {
    Kits::own().is_some()
}

/// A machine's name as a question can show it. The machine chooses it, so an odd space or an invisible letter could
/// make it read as a sentence. A `\`, as in `DOMAIN\user`, could break the line: the dialogs of Linux turn `\n` into a
/// new one.
fn plain(name: &str) -> String {
    let is_of_a_name = |one: &char| one.is_ascii_alphanumeric() || "._-+@$".contains(*one);
    name.chars().take(LONGEST_NAME).map(|one| if is_of_a_name(&one) { one } else { '?' }).collect()
}

/// What a machine says of itself and of the user who came in.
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
    /// A Sofya that wasn't put there by this, or that was changed since.
    Other,
    /// Put there by this, with the date of its kit.
    Brought(u64),
    /// The user can't write where it would go.
    Closed,
    Homeless,
}

impl std::fmt::Display for There {
    fn fmt(&self, to: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(to, "{}@{}", self.user, self.name)
    }
}

impl There {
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
        let [system, kind, user, name] = [system, kind, user, name].map(|word| plain(word));
        let home = readable(home).chars().take(LONGEST_PATH).collect();
        Some(Self { system, kind, has, user, name, home })
    }

    #[must_use]
    pub const fn has_one(&self) -> bool {
        matches!(self.has, Has::Other | Has::Brought(_))
    }

    /// Whether a prompt that says `user@name` means this machine. The name may be only its first part.
    #[must_use]
    pub fn is_called(&self, user: &str, name: &str) -> bool {
        let first = |name: &str| name.split('.').next().unwrap_or_default().to_lowercase();
        plain(user) == self.user && first(&plain(name)) == first(&self.name)
    }

    fn is_same(&self, other: &Self) -> bool {
        let who = |there: &Self| [&there.system, &there.kind, &there.user, &there.name, &there.home].map(Clone::clone);
        who(self) == who(other)
    }
}

/// Looks at the machine at the end of this way, and changes nothing there.
///
/// # Errors
/// When it can't be reached, in words for the user.
pub fn look_at(way: &[Hop], more: &[OsString]) -> Result<There, String> {
    let host = way.last().map_or_default(Hop::host);
    let found = Visit::begin(way, more, &[], false).and_then(|visit| {
        let there = visit.there.clone();
        visit.end(TO_LEAVE, |_| Ok(())).and_then(|()| there.ok_or_else(String::new))
    });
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

/// Puts Sofya at the end of this way, unless it has the same build or a newer one. Returns the machine, and whether
/// anything was done.
///
/// # Errors
/// When that failed, in words for the user. What was there before is untouched.
pub fn bring(way: &[Hop], more: &[OsString], first: &[OsString], why: &Why) -> Result<(There, bool), String> {
    let host = way.last().map_or_default(Hop::host);
    let kits = Kits::own().ok_or_else(|| NO_KITS.to_owned())?;
    let visit = Visit::begin(way, more, first, true).map_err(|why| format!("{host}: {why}"))?;
    let there = visit.there.clone();
    let takes = there.as_ref().map(|there| kits.takes(there, why)).transpose();
    let is_taken = matches!(takes, Ok(Some(true)));
    let limit = if is_taken { TO_TAKE } else { TO_LEAVE };
    let ended = visit.end(limit, |to| there.as_ref().filter(|_| is_taken).map_or(Ok(()), |there| kits.send(there, to)));
    let brought = takes.and(ended).and_then(|()| there.ok_or_else(String::new));
    brought.map(|there| (there, is_taken)).map_err(|why| format!("{host}: {why}"))
}

/// Updates a Sofya that was put there by this, over a connection that is open. Windows that run there keep their
/// server.
///
/// # Errors
/// As `bring`.
pub fn renew(way: &[Hop], more: &[OsString], first: &[OsString]) -> Result<(), String> {
    // A build that is only being tried updates no other machine.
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
        There::read(&format!("sofya Linux {KIND} {has} me box.example /home/of me\n")).unwrap()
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
        assert_eq!([&*there.user, &*there.name, &*there.home], ["me", "box.example", "/home/of me"]);
        for name in ["box", "box.example", "BOX"] {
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
        let blanks = "me\u{a0}there.\u{3000}Click\u{2800}Put\u{200b}It(There)";
        let hostile = There::read(&format!("sofya Linux x86_64 none {blanks} b\u{3164}x /home/me")).unwrap();
        assert_eq!([&*hostile.user, &*hostile.name], ["me?there.?Click?Put?It?There?", "b?x"]);
        let of_a_domain = There::read("sofya Linux x86_64 none me@corp.example box /home/me").unwrap();
        assert!(of_a_domain.is_called("me@corp.example", "box"));
        let lines = There::read("sofya Linux x86_64 none CORP\\me box.\\n\\nWrite.install\\tbelow /home/me").unwrap();
        assert_eq!([&*lines.user, &*lines.name], ["CORP?me", "box.?n?nWrite.install?tbelow"]);
        assert!(lines.is_called("CORP\\me", "box"));
    }
}
