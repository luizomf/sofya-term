//! `sofya --version --verbose`: what a bug report needs. Somebody pastes it in public without reading it first, so it
//! has only versions and words of ours: no path, no name of a user or of a machine, and no message of an error, which
//! may have any of those.

use std::{collections::BTreeMap, env, ffi::OsString, fmt::Write as _, fs, ops::RangeInclusive, process::Command};

use rustix::system::uname;
use sofya_panes::{List, ServerBuild, own_program};
use sofya_wire::{VERSIONS, name_and_version, shared};

/// The desktops that are named in a report. The variable that says which one this is could have anything in it.
const DESKTOPS: [&str; 10] =
    ["KDE", "GNOME", "sway", "Hyprland", "niri", "COSMIC", "XFCE", "X-Cinnamon", "river", "labwc"];

#[must_use]
pub fn asks_for_report(arguments: &[OsString]) -> bool {
    match arguments {
        [version, verbose] => ["--version", "-V", "-v"].iter().any(|one| version == one) && verbose == "--verbose",
        _ => false,
    }
}

/// One fact a line. The first is what `sofya --version` says.
#[must_use]
pub fn report() -> String {
    let mut said = name_and_version("sofya", option_env!("SOFYA_COMMIT"));
    let beside = Beside::ask();
    let _ = writeln!(said, "server: {}", beside.version);
    if let Some(library) = &beside.libghostty {
        let _ = writeln!(said, "libghostty-vt: {library}");
    }
    let _ = writeln!(said, "wire: {}-{}", VERSIONS.start(), VERSIONS.end());
    for line in running() {
        let _ = writeln!(said, "running: {line}");
    }
    let _ = writeln!(said, "system: {}", system());
    said
}

/// The server that is beside this program, which new windows get.
struct Beside {
    version: String,
    libghostty: Option<String>,
}

impl Beside {
    fn ask() -> Self {
        let Some(program) = own_program().ok().map(|own| own.with_file_name("sofya-server")).filter(|it| it.is_file())
        else {
            return Self { version: "not found beside this program".into(), libghostty: None };
        };
        let mut command = Command::new(program);
        let said = sofya_kernel::output(command.args(["--version", "--verbose"]));
        let said = said.ok().filter(|said| said.status.success());
        said.map_or_else(
            || Self { version: "didn't say its version".into(), libghostty: None },
            |said| Self::read(&String::from_utf8_lossy(&said.stdout)),
        )
    }

    /// An older server answers with its first line alone.
    fn read(said: &str) -> Self {
        let mut lines = said.lines();
        let first = lines.next().and_then(|line| line.strip_prefix("sofya-server "));
        let version = first.map_or_else(|| "didn't say its version".into(), |rest| only(rest, " .+-_()"));
        let libghostty = lines.find_map(|line| line.strip_prefix("libghostty-vt ")).map(|rest| only(rest, ".+-_"));
        Self { version, libghostty }
    }
}

/// A line for each kind of server that runs, with how many windows have it.
fn running() -> Vec<String> {
    let Ok((list, panes)) = List::open().and_then(|list| list.read_all().map(|panes| (list, panes))) else {
        return vec!["can't be read".into()];
    };
    let mut kinds = BTreeMap::new();
    for pane in panes.iter().filter(|pane| list.is_awake(pane.number)) {
        let versions = list.versions(pane.number).ok().flatten();
        *kinds.entry(kind(list.server_build(pane.number), versions.as_ref())).or_insert(0) += 1;
    }
    if kinds.is_empty() {
        return vec!["no server".into()];
    }
    let windows = |count| if count == 1 { "window" } else { "windows" };
    kinds.into_iter().map(|(kind, count)| format!("{count} {} with {kind}", windows(count))).collect()
}

fn kind(build: Option<ServerBuild>, versions: Option<&RangeInclusive<u32>>) -> String {
    let wire = versions.map_or_else(
        || "wire unknown".into(),
        |versions| {
            let none = if shared(versions).is_none() { ", none of which this one speaks" } else { "" };
            format!("wire {}-{}{none}", versions.start(), versions.end())
        },
    );
    let Some(build) = build else { return format!("a server that didn't say its version, {wire}") };
    let commit = option_env!("SOFYA_COMMIT").unwrap_or_default();
    let other = compared(&build, env!("CARGO_PKG_VERSION"), commit);
    let commit = if build.commit.is_empty() { String::new() } else { format!(" ({})", build.commit) };
    format!("server {}{commit}, libghostty-vt {}, {wire}{other}", build.version, build.libghostty)
}

/// What to add about a server, given the build of this program.
fn compared(server: &ServerBuild, version: &str, commit: &str) -> &'static str {
    if server.version != version || server.commit != commit {
        ", another build than this sofya"
    } else if commit.is_empty() || commit.ends_with("-dirty") {
        // Two builds of changed files, or with no commit, look the same.
        ", and there's no telling whether it's this build"
    } else {
        ""
    }
}

/// Never the name of the machine, nor what a kernel says of who built it.
fn system() -> String {
    let uname = uname();
    let machine = only(&uname.machine().to_string_lossy(), "_");
    if cfg!(target_os = "macos") {
        let mut command = Command::new("/usr/bin/sw_vers");
        let version = sofya_kernel::output(command.arg("-productVersion")).ok();
        let version = version.map_or_default(|said| only(&String::from_utf8_lossy(&said.stdout), "."));
        let version = if version.is_empty() { "of unknown version" } else { &version };
        return format!("macOS {version}, {machine}");
    }
    let os_release = ["/etc/os-release", "/usr/lib/os-release"].iter().find_map(|file| fs::read_to_string(file).ok());
    let distribution = distribution(&os_release.unwrap_or_default());
    let release = uname.release().to_string_lossy();
    let kernel = numbers(&release);
    let desktop = desktop(&env::var("XDG_CURRENT_DESKTOP").unwrap_or_default());
    format!("{distribution}, Linux {kernel}, {machine}, {desktop}")
}

fn distribution(os_release: &str) -> String {
    let value = |key: &str| {
        let found = os_release.lines().find_map(|line| line.strip_prefix(key)?.strip_prefix('='));
        found.map(|value| only(value, " .-_()"))
    };
    let name = value("NAME").unwrap_or_else(|| "unknown distribution".into());
    value("VERSION_ID").map_or_else(|| name.clone(), |version| format!("{name} {version}"))
}

/// The version of a kernel without what whoever built it added.
fn numbers(release: &str) -> &str {
    let end = release.find(|letter: char| !letter.is_ascii_digit() && letter != '.');
    release.get(..end.unwrap_or(release.len())).unwrap_or_default()
}

/// `said` is a list such as `ubuntu:GNOME`.
fn desktop(said: &str) -> &'static str {
    let known = said.split(':').find_map(|word| DESKTOPS.iter().find(|one| one.eq_ignore_ascii_case(word)));
    match known {
        Some(desktop) => desktop,
        None if said.is_empty() => "no desktop",
        None => "another desktop",
    }
}

/// The letters, digits and `also` of a short text from outside.
fn only(text: &str, also: &str) -> String {
    let kept = text.chars().filter(|letter| letter.is_ascii_alphanumeric() || also.contains(*letter));
    kept.take(60).collect::<String>().trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_comes_from_the_system_is_cut_to_what_a_report_needs() {
        let os_release = "PRETTY_NAME=\"x\"\nNAME=\"Fedora Linux\"\nVERSION_ID=43\nHOME_URL=\"https://fedora\"\n";
        assert_eq!(distribution(os_release), "Fedora Linux 43");
        assert_eq!(distribution("NAME=Arch\n"), "Arch");
        assert_eq!(distribution(""), "unknown distribution");
        assert_eq!(numbers("6.17.1-300.fc43.x86_64"), "6.17.1");
        assert_eq!(numbers("6.12.0+somebody"), "6.12.0");
        assert_eq!(desktop("ubuntu:GNOME"), "GNOME");
        assert_eq!(desktop("kde"), "KDE");
        assert_eq!(desktop("somebody's own"), "another desktop");
        assert_eq!(desktop(""), "no desktop");
    }

    #[test]
    fn a_server_that_says_one_line_is_read_too() {
        let old = Beside::read("sofya-server 0.1.0 (29bd557)\n");
        assert_eq!((old.version.as_str(), old.libghostty), ("0.1.0 (29bd557)", None));
        assert_eq!(Beside::read("no such thing").version, "didn't say its version");
    }

    #[test]
    fn a_server_is_taken_for_this_build_only_when_a_commit_says_so() {
        let server = |commit| ServerBuild::new("0.1.0", "1.1.0", commit);
        assert_eq!(compared(&server("29bd557"), "0.1.0", "29bd557"), "");
        for (theirs, ours) in [("29bd557", "abc1234"), ("", "abc1234")] {
            assert_eq!(compared(&server(theirs), "0.1.0", ours), ", another build than this sofya");
        }
        for same in ["", "29bd557-dirty"] {
            assert!(compared(&server(same), "0.1.0", same).contains("no telling"), "{same}");
        }
    }

    #[test]
    fn only_the_version_and_verbose_ask_for_it() {
        let asks = |line: &str| asks_for_report(&line.split_whitespace().map(OsString::from).collect::<Vec<_>>());
        assert!(["--version --verbose", "-V --verbose", "-v --verbose"].iter().all(|line| asks(line)));
        let others = ["--version", "--verbose", "--verbose --version", "-e --version --verbose", "ls --verbose"];
        assert!(!others.iter().any(|line| asks(line)));
    }
}
