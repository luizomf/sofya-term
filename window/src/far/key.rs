//! Finds out the host key of the machine at the end of an ssh. A machine says its id, which is no secret, so another
//! one could say the same. No other has its key.
//!
//! ssh tells the key to a command that may add known hosts (`KnownHostsCommand`, since OpenSSH 8.5). Here that command
//! adds none, and writes the key to a file. ssh also calls it for a key that it then rejects, so the file only counts
//! once the machine has said something. If the user has such a command of their own, that one stays, and the key isn't
//! known.

use std::{ffi::OsString, fs, path::Path, process::Command, sync::OnceLock};

use sofya_cli::Hop;

/// The first OpenSSH with that option.
const FIRST: (u32, u32) = (8, 5);
/// The longest key with its type, in bytes. The longest that ssh makes has some 3000.
const LONGEST: usize = 1 << 13;

/// The options for this hop. None if ssh is too old, or if its user has such a command already.
pub fn ask(hop: &Hop, file: &Path) -> Option<Vec<OsString>> {
    static TELLS: OnceLock<bool> = OnceLock::new();
    let asks = line(file)?;
    let said = |ssh: &mut Command| sofya_kernel::output(ssh).ok();
    let tells = || {
        said(Command::new("ssh").arg("-V")).is_some_and(|said| is_new_enough(&String::from_utf8_lossy(&said.stderr)))
    };
    if !*TELLS.get_or_init(tells) {
        return None;
    }
    let set = said(Command::new("ssh").arg("-G").args(hop.clone().into_words())).filter(|set| set.status.success())?;
    (!has_own(&String::from_utf8_lossy(&set.stdout))).then(|| vec!["-o".into(), asks.into()])
}

/// The key that was written there, with its type first.
pub fn read(file: &Path) -> Option<String> {
    let said = fs::read_to_string(file).ok()?;
    let is_key = |key: &&str| {
        key.len() <= LONGEST
            && key.split(' ').count() == 2
            && key.chars().all(|one| one.is_ascii_graphic() || one == ' ')
    };
    Some(said.trim_end()).filter(is_key).map(Into::into)
}

/// The option. The command only acts when ssh asks for the key of the machine by its name.
///
/// Only the first key is written. ssh asks again when keys are exchanged later, before it has checked that the machine
/// really owns the key that it shows then. So a machine that was taken over could show the key of another after its id.
/// The command always succeeds, even if it can't write, or ssh wouldn't connect at all.
///
/// None if ssh or a shell would misread the path of the file.
fn line(file: &Path) -> Option<String> {
    let file = file.to_str().filter(|file| !file.contains(['\'', '$', '"', '%', '\\', '\n']))?;
    Some(format!("KnownHostsCommand=/bin/sh -c \"set -C; if test %I = HOSTNAME; then echo %t %K > '{file}' || :; fi\""))
}

/// From the output of `ssh -V`, such as `OpenSSH_9.6p1, LibreSSL 3.3.6`.
fn is_new_enough(said: &str) -> bool {
    let version = said.split_once("OpenSSH_").map_or("", |(_, version)| version);
    let mut numbers = version.split(|one: char| !one.is_ascii_digit()).map(str::parse::<u32>);
    matches!((numbers.next(), numbers.next()), (Some(Ok(major)), Some(Ok(minor))) if (major, minor) >= FIRST)
}

/// From the output of `ssh -G`: whether its user has set such a command for this host.
fn has_own(set: &str) -> bool {
    set.lines().filter_map(|line| line.strip_prefix("knownhostscommand ")).any(|own| own.trim() != "none")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::folder::Folder;

    #[test]
    fn only_an_ssh_that_can_is_asked_for_the_key_and_not_where_its_user_has_a_command_for_it() {
        for (said, is_new) in [
            ("OpenSSH_9.6p1, LibreSSL 3.3.6", true),
            ("OpenSSH_8.5p1 Ubuntu-1, OpenSSL 1.1.1", true),
            ("OpenSSH_10.0p2, OpenSSL 3.5.0", true),
            ("OpenSSH_8.4p1 Debian-5, OpenSSL 1.1.1", false),
            ("OpenSSH_7.9, LibreSSL 2.7.3", false),
            ("Dropbear v2022.83", false),
            ("", false),
        ] {
            assert_eq!(is_new_enough(said), is_new, "{said}");
        }
        assert!(has_own("host box\nknownhostscommand /usr/bin/keys %H\nport 22\n"));
        assert!(
            !has_own("host box\nknownhostscommand none\nuserknownhostsfile ~/.ssh/known_hosts\n")
                && !has_own("port 22\n")
        );
        let asks = line(Path::new("/a b/key")).unwrap();
        let sh = "set -C; if test %I = HOSTNAME; then echo %t %K > '/a b/key' || :; fi";
        assert_eq!(asks, format!("KnownHostsCommand=/bin/sh -c \"{sh}\""));
        for odd in ["/a'b", "/a\"b", "/a%b", "/a\\b", "/a${b}"] {
            assert_eq!(line(Path::new(odd)), None, "{odd}");
        }
    }

    /// A machine can show the key of another the second time that ssh asks. And if the command fails, ssh ends the
    /// connection.
    #[test]
    fn only_the_first_key_is_written_and_it_goes_well_though_none_can_be() {
        let folder = Folder::new();
        let ask = |file: &Path, why: &str, key: &str| {
            let asks = line(file).unwrap().replace("%I", why).replace("%t", "ssh-ed25519").replace("%K", key);
            let sh = asks.strip_prefix("KnownHostsCommand=/bin/sh -c \"").and_then(|sh| sh.strip_suffix('"')).unwrap();
            sofya_kernel::output(Command::new("/bin/sh").args(["-c", sh])).unwrap().status.success()
        };
        let file = folder.join("key");
        assert!(ask(&file, "ORDER", "AAAA") && !file.exists());
        assert!(ask(&file, "HOSTNAME", "AAAA") && ask(&file, "HOSTNAME", "BBBB") && ask(&file, "ADDRESS", "CCCC"));
        assert_eq!(read(&file).as_deref(), Some("ssh-ed25519 AAAA"));
        assert!(ask(&folder.join("none/key"), "HOSTNAME", "AAAA"), "there's nowhere to write it");
    }

    #[test]
    fn a_key_is_a_kind_and_a_key_and_nothing_else() {
        let folder = Folder::new();
        let file = folder.join("key");
        assert_eq!(read(&file), None, "ssh asked nobody");
        for (said, key) in [
            ("ssh-ed25519 AAAAC3Nz+/a=\n", Some("ssh-ed25519 AAAAC3Nz+/a=")),
            ("ssh-ed25519\n", None),
            ("ssh-ed25519 AAAA\nssh-rsa BBBB\n", None),
            ("", None),
        ] {
            fs::write(&file, said).unwrap();
            assert_eq!(read(&file).as_deref(), key, "{said:?}");
        }
        fs::write(&file, format!("ssh-rsa {}", "A".repeat(LONGEST))).unwrap();
        assert_eq!(read(&file), None);
    }
}
