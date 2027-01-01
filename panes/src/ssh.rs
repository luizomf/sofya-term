//! An ssh that somebody only logs in by: it has the terminal, and a shell of another machine at its end.
//!
//! Only the window of such an ssh can go on as a tab of that machine, and only such an ssh ends with that tab. One that
//! runs a command there, or is a part of something else that runs here, is a job of this machine like any other. The
//! one command that counts as a login is `sofya` by itself, as in `ssh -t box sofya`, which asks for just that tab.
//!
//! Whatever this can't tell is no login: then the tab stays where it is, and what runs there goes on.

use std::{
    ffi::{OsStr, OsString},
    path::Path,
};

/// The options of ssh that take a value, which may be the next word.
pub const VALUED: &str = "BbcDEeFIiJLlmOoPpQRSWw";

/// The options that a login may have. The others are for an ssh that runs no shell there, has no terminal, goes to
/// the background or only asks something, and one that this doesn't know may be any of those.
const OF_A_LOGIN: &str = "46AaBbCcDEeFgIiJKkLlMmoPpqRStvwXxYy";

/// The settings that `-o` may give to a login, in small letters: where it goes, as whom, and by which keys. The others
/// may have it run a command, or take its terminal away.
const SETTINGS: [&str; 34] = [
    "addkeystoagent",
    "addressfamily",
    "batchmode",
    "certificatefile",
    "checkhostip",
    "compression",
    "connectionattempts",
    "connecttimeout",
    "controlmaster",
    "controlpath",
    "controlpersist",
    "forwardagent",
    "globalknownhostsfile",
    "hostkeyalgorithms",
    "hostkeyalias",
    "hostname",
    "identitiesonly",
    "identityagent",
    "identityfile",
    "loglevel",
    "passwordauthentication",
    "port",
    "preferredauthentications",
    "proxycommand",
    "proxyjump",
    "pubkeyauthentication",
    "sendenv",
    "serveralivecountmax",
    "serveraliveinterval",
    "setenv",
    "stricthostkeychecking",
    "tcpkeepalive",
    "user",
    "userknownhostsfile",
];

/// How far above a process to look for the one that it comes from.
const ABOVE: usize = 8;

/// Whether these are the arguments of an ssh that only logs in.
///
/// That's its options, and then the host, with nothing after it but `sofya` at most. Anything else there is a command,
/// or options that this didn't read.
#[must_use]
pub fn logs_in(arguments: &[OsString]) -> bool {
    let Some((program, words)) = arguments.split_first() else { return false };
    if Path::new(program).file_name() != Some(OsStr::new("ssh")) {
        return false;
    }
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let Some(text) = word.to_str() else { return false };
        if text == "--" {
            return words.next().is_some_and(|host| !host.is_empty()) && runs_nothing(words.as_slice());
        }
        let Some(letters) = text.strip_prefix('-') else { return !text.is_empty() && runs_nothing(words.as_slice()) };
        if letters.is_empty() {
            return false;
        }
        // `-Cp 22` is `-C -p 22`.
        for (at, letter) in letters.char_indices() {
            if !OF_A_LOGIN.contains(letter) {
                return false;
            }
            if !VALUED.contains(letter) {
                continue;
            }
            let here = letters.get(at + letter.len_utf8()..).filter(|rest| !rest.is_empty());
            let Some(value) = here.or_else(|| words.next().and_then(|next| next.to_str())) else { return false };
            if letter == 'o' && !is_of_a_login(value) {
                return false;
            }
            break;
        }
    }
    false
}

/// Whether the words after the host leave it a login: none, or the `sofya` of that machine with nothing to do.
fn runs_nothing(after: &[OsString]) -> bool {
    match after {
        [] => true,
        // One word is a whole line for the shell there: `make; ./sofya` is more than a program.
        [program] => {
            let is_path =
                |text: &str| text.chars().all(|letter| letter.is_ascii_alphanumeric() || "_.-/~".contains(letter));
            program.to_str().is_some_and(is_path) && Path::new(program).file_name() == Some(OsStr::new("sofya"))
        }
        _ => false,
    }
}

/// Whether a setting, as `User=me` or `User me`, is one of `SETTINGS`.
fn is_of_a_login(setting: &str) -> bool {
    let name = setting.split(|letter: char| letter == '=' || letter.is_whitespace()).next().unwrap_or_default();
    SETTINGS.contains(&name.to_ascii_lowercase().as_str())
}

/// The arguments of the ssh that leads this process group, if somebody only logs in by it. None if the group began
/// with something else, as a script that has an ssh in it, or if that can't be found out.
#[must_use]
pub fn login_of(group: u32) -> Option<Vec<OsString>> {
    let is_ssh = sofya_kernel::program(group).is_some_and(|program| program.file_name() == Some(OsStr::new("ssh")));
    sofya_kernel::arguments(group).filter(|arguments| is_ssh && logs_in(arguments))
}

/// The same, if nothing else is in the group: all of it is that ssh and what it started by itself, as the ssh of a
/// `ProxyJump`. In `ssh box | tee log` there is more.
#[must_use]
pub fn login_alone(group: u32) -> Option<Vec<OsString>> {
    let members = sofya_kernel::members(group);
    let comes_of_it = |process: &u32| {
        let mut above = *process;
        for _ in 0..ABOVE {
            if above == group {
                return true;
            }
            let Some(parent) = sofya_kernel::parent(above) else { return false };
            above = parent;
        }
        false
    };
    login_of(group).filter(|_| members.contains(&group) && members.iter().all(comes_of_it))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn is_login(line: &str) -> bool {
        let words: Vec<OsString> = line.split_whitespace().map(Into::into).collect();
        logs_in(&words)
    }

    #[test]
    fn an_ssh_is_a_login_when_it_was_given_nothing_to_do_there() {
        for line in [
            "ssh box",
            "/usr/bin/ssh me@box",
            "ssh ssh://me@box:2222",
            "ssh -p 2222 -i key box",
            "ssh -p2222 -oUser=me box",
            "ssh -o User=me -o port=2222 box",
            "ssh -l me -J mid -- box",
            "ssh -4Cp 22 -A -L 80:a:80 -vv box",
            "ssh -F file -S none -e none -E log box",
            "ssh -tt box",
            "ssh -t box sofya",
            "ssh -p 2222 -t -- box ~/.local/bin/sofya",
        ] {
            assert!(is_login(line), "{line}");
        }
        assert!(logs_in(&["ssh", "-o", "ConnectTimeout 5", "box"].map(Into::into)), "a setting with a space");
    }

    #[test]
    fn an_ssh_that_may_run_something_or_has_no_terminal_is_no_login() {
        for line in [
            "ssh box pg_dump db",
            "ssh box sofya ls",
            "ssh -t box sofya -e make",
            "ssh -t box sofya; make",
            "ssh -t box not-sofya",
            "ssh -t box tmux",
            "ssh -- box ls",
            "ssh box -p 2222",
            "ssh -p 2222 box -v",
            "ssh -N box",
            "ssh -fN box",
            "ssh -Cf box",
            "ssh -T box",
            "ssh -n box",
            "ssh -W box:22 mid",
            "ssh -s box sftp",
            "ssh -O check box",
            "ssh -G box",
            "ssh -Q cipher",
            "ssh -V",
            "ssh -Z box",
            "ssh -o RemoteCommand=make box",
            "ssh -oRequestTTY=no box",
            "ssh -o SessionType=none box",
            "ssh -o ForkAfterAuthentication=yes box",
            "ssh -o StdinNull=yes box",
            "ssh -o LocalCommand=make box",
            "ssh -o Unheard=1 box",
            "ssh -o",
            "ssh -p",
            "ssh -",
            "ssh --",
            "ssh",
            "ssh -p 22",
            "scp a box:b",
            "rsync -a box:data .",
            "autossh box",
        ] {
            assert!(!is_login(line), "{line}");
        }
        assert!(!logs_in(&["ssh", "-o", "RemoteCommand make", "box"].map(Into::into)));
        assert!(!logs_in(&["ssh", "-o", "", "box"].map(Into::into)));
        assert!(!logs_in(&["ssh", ""].map(Into::into)));
        for line in
            ["sofya; make", "make; ./sofya", "pg_dump db > /tmp/sofya", "cd x && ~/.local/bin/sofya", "$(make)/sofya"]
        {
            assert!(
                !logs_in(&["ssh", "-t", "box", line].map(Into::into)),
                "one word, as a shell there would read it: {line}"
            );
        }
        assert!(!logs_in(&[]));
    }

    #[test]
    fn a_group_that_no_ssh_leads_has_no_login() {
        // This test is no ssh, and neither is whatever began its group.
        assert_eq!(login_of(std::process::id()), None);
        assert_eq!(login_alone(std::process::id()), None);
    }
}
