//! What systemd does to one program of a unit, it does to all of them. When a service ends, so does all that it
//! started, such as a window that a job opened. And if one program takes all the memory, every shell in the same scope
//! ends with it, as with an app that the desktop started.
//!
//! So under the user's own systemd each server starts in a scope of its own, which goes on when one of its programs is
//! killed. What an ssh starts belongs to a login, and survives that unless logind has `KillUserProcesses` set. Then
//! only what is under the user's own systemd goes on, and only for a user who lingers.

use std::{env, fs, io, path::Path, process::Command};

/// Where logind has a file for each user who lingers.
const LINGERS: &str = "/var/lib/systemd/linger";

/// Whether a server needs its own scope here.
///
///  # Errors
///  When it can't be found out now. Without a scope its shell might end with another program.
pub fn is_needed() -> io::Result<bool> {
    match fs::read_to_string("/proc/self/cgroup") {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        group => group.map(|group| is_of_user(&group) || is_of_login(&group) && lingers()),
    }
}

fn lingers() -> bool {
    env::var_os("USER").is_some_and(|user| !user.is_empty() && Path::new(LINGERS).join(user).exists())
}

/// Runs this program in its own scope. It fails if there's no user bus to ask for one.
pub fn command(program: &Path) -> Command {
    // systemd-run becomes the program, with the same PID.
    let mut apart = Command::new("systemd-run");
    apart.args(["--user", "--scope", "--quiet", "--collect"]);
    // A shell gets the same limits as in any other terminal.
    if knows_luck() {
        apart.args(["-p", "OOMPolicy=continue"]);
    }
    apart.args(["-p", "TasksMax=infinity", "--"]).arg(program);
    apart
}

/// Whether this systemd knows that policy for scopes. An older one, as in Ubuntu 22.04, never ends a scope because of
/// memory, and makes none if it's given an unknown property.
fn knows_luck() -> bool {
    let said = sofya_kernel::output(Command::new("systemd-run").arg("--version")).map_or_default(|done| done.stdout);
    version(&String::from_utf8_lossy(&said)).is_none_or(|version| version >= 252)
}

/// From `systemd 249 (249.11-0ubuntu3)`.
fn version(said: &str) -> Option<u32> {
    said.split_whitespace().nth(1)?.parse().ok()
}

/// Whether it's under the user's own systemd, which can make another scope. The one of the system does nothing for a
/// user.
fn is_of_user(group: &str) -> bool {
    group.contains("/user@")
}

/// Whether it belongs to a login, and may end with it.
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
