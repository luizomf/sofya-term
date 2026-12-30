//! What systemd does to one program of a unit it does to all of them. A service that ends takes along whatever it
//! started, as a window that a job opened, and one program that takes all the memory ends every shell that is in the same
//! scope as it, as those of an app that the desktop started. So what is anywhere under the user's own systemd starts each server in
//! a scope of its own, which goes on when one of its programs is killed. What an ssh starts stays there when the login ends, unless
//! logind was told to end that too (`KillUserProcesses`). Then what goes on is only what the user's own systemd has, if that
//! goes on itself: for a user who lingers.

use std::{env, fs, io, path::Path, process::Command};

/// Where logind has a file for each user who lingers.
const LINGERS: &str = "/var/lib/systemd/linger";

/// Whether a server needs one here.
///
/// # Errors
/// When nobody can tell now: without one its shell could end with somebody else's program.
pub fn is_needed() -> io::Result<bool> {
    match fs::read_to_string("/proc/self/cgroup") {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        group => group.map(|group| is_of_user(&group) || is_of_login(&group) && lingers()),
    }
}

fn lingers() -> bool {
    env::var_os("USER").is_some_and(|user| !user.is_empty() && Path::new(LINGERS).join(user).exists())
}

/// Runs this program in a scope of its own. It fails where nobody makes one, as with no way to the user's bus.
pub fn command(program: &Path) -> Command {
    // It becomes the program, with the same number.
    let mut apart = Command::new("systemd-run");
    apart.args(["--user", "--scope", "--quiet", "--collect"]);
    // A shell has no fewer programs or luck than in any other terminal.
    if knows_luck() {
        apart.args(["-p", "OOMPolicy=continue"]);
    }
    apart.args(["-p", "TasksMax=infinity", "--"]).arg(program);
    apart
}

/// Whether this systemd takes that policy for a scope. One from before, as in Ubuntu 22.04, never ends a scope for want of memory,
/// and makes none when it's asked for something that it doesn't know.
fn knows_luck() -> bool {
    let said = sofya_kernel::output(Command::new("systemd-run").arg("--version")).map_or_default(|done| done.stdout);
    version(&String::from_utf8_lossy(&said)).is_none_or(|version| version >= 252)
}

/// Of `systemd 249 (249.11-0ubuntu3)`.
fn version(said: &str) -> Option<u32> {
    said.split_whitespace().nth(1)?.parse().ok()
}

/// Whether the user's own systemd has it, and can make another. That of the whole system does nothing for a user.
fn is_of_user(group: &str) -> bool {
    group.contains("/user@")
}

/// Whether it belongs to a login, and ends with it if logind says so.
fn is_of_login(group: &str) -> bool {
    group.contains("/session-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_systemd_says_its_version() {
        let said = "systemd 249 (249.11-0ubuntu3.23)\n+PAM +AUDIT\n";
        assert_eq!([said, "systemd 257.13\n", ""].map(version), [Some(249), None, None]);
    }

    #[test]
    fn whatever_the_users_own_systemd_has_leaves_for_a_scope_of_its_own() {
        let user = "0::/user.slice/user-1000.slice";
        for (group, leaves, if_they_linger) in [
            (format!("{user}/user@1000.service/app.slice/job.service\n"), true, false),
            (format!("{user}/user@1000.service/app.slice/app-sofya-12.scope\n"), true, false),
            (format!("{user}/session-9.scope\n"), false, true),
            ("0::/system.slice/cron.service\n".into(), false, false),
            ("0::/\n".into(), false, false), // a container
            (String::new(), false, false),
        ] {
            assert_eq!((is_of_user(&group), is_of_login(&group)), (leaves, if_they_linger), "{group}");
        }
    }
}
