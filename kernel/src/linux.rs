//! The questions as Linux takes them: all of it is in `/proc`.

use std::{
    ffi::{OsStr, OsString},
    fs::{self, File},
    io,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
};

/// What's in the `stat` of a process, as far as anyone asks.
struct Stat {
    parent: u32,
    group: u32,
    /// Of its terminal.
    foreground: Option<u32>,
}

fn stat(pid: u32) -> Option<Stat> {
    parse(&fs::read_to_string(format!("/proc/{pid}/stat")).ok()?)
}

/// The second part is a name in parentheses, which may have some of its own, and spaces.
fn parse(stat: &str) -> Option<Stat> {
    let mut rest = stat.rsplit_once(')')?.1.split_whitespace().skip(1); // whether it sleeps
    let parent = rest.next()?.parse().ok()?;
    let group = rest.next()?.parse().ok()?;
    let foreground = rest.nth(2)?.parse().ok().filter(|group| *group > 0); // past its session and its terminal
    Some(Stat { parent, group, foreground })
}

/// All that run, the oldest first unless the numbers began again.
fn processes() -> Vec<u32> {
    let Ok(entries) = fs::read_dir("/proc") else { return vec![] };
    let mut found: Vec<_> = entries.filter_map(|entry| entry.ok()?.file_name().to_str()?.parse().ok()).collect();
    found.sort_unstable();
    found
}

/// The PID of a child of a process that still runs, or None if it has none.
#[must_use]
pub fn child(pid: u32) -> Option<u32> {
    children(pid).into_iter().next()
}

/// The PIDs of all of them.
#[must_use]
pub fn children(pid: u32) -> Vec<u32> {
    processes().into_iter().filter(|child| stat(*child).is_some_and(|stat| stat.parent == pid)).collect()
}

/// The foreground process group (`tcgetpgrp`) of the terminal of a process: what its user sees, and types to.
#[must_use]
pub fn foreground(pid: u32) -> Option<u32> {
    stat(pid)?.foreground
}

/// The processes of a process group.
#[must_use]
pub fn members(group: u32) -> Vec<u32> {
    processes().into_iter().filter(|process| stat(*process).is_some_and(|stat| stat.group == group)).collect()
}

/// The arguments (`argv`) that a process of this user was started with, its own name first.
#[must_use]
pub fn arguments(pid: u32) -> Option<Vec<OsString>> {
    let said = fs::read(format!("/proc/{pid}/cmdline")).ok()?;
    let said = said.strip_suffix(&[0])?; // one that's gone, or of the kernel, says nothing
    Some(said.split(|byte| *byte == 0).map(|one| OsString::from_vec(one.into())).collect())
}

/// The path of the executable that a process runs.
#[must_use]
pub fn program(pid: u32) -> Option<PathBuf> {
    let path = fs::read_link(format!("/proc/{pid}/exe")).ok()?.into_os_string();
    let path = path.as_bytes();
    // Another took its place on the disk.
    Some(OsStr::from_bytes(path.strip_suffix(b" (deleted)").unwrap_or(path)).into())
}

/// The current working directory of a process of this user.
#[must_use]
pub fn cwd(pid: u32) -> Option<PathBuf> {
    fs::read_link(format!("/proc/{pid}/cwd")).ok()
}

/// Has what was written to this file reach the disk before anything that's written later, to any file.
///
/// # Errors
/// When the disk refuses.
pub fn write_before(file: &File) -> io::Result<()> {
    file.sync_all()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_can_have_anything_in_it() {
        let Stat { parent, group, foreground } = parse("12 (a) b (c d) S 3 4 5 34816 6 4194560 1").unwrap();
        assert_eq!((parent, group, foreground), (3, 4, Some(6)));
        assert_eq!(parse("12 (sh) S 3 4 5 0 -1 4194560 1").unwrap().foreground, None, "it has no terminal");
        assert!(parse("").is_none() && parse("12 (sh) S 3").is_none());
    }
}
