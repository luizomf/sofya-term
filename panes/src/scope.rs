//! What systemd does to one program of a unit it does to all of them. A service that ends takes along whatever it
//! started, as a window that a job opened, and one program that takes all the memory ends every shell that is in the same
//! scope as it, as those of an app that the desktop started. So what is anywhere under the user's own systemd starts each server in
//! a scope of its own, which goes on when one of its programs is killed. What an ssh starts needs none: it stays there when
//! the login ends, unless logind was told to end that too.

use std::{fs, path::Path, process::Command};

/// Whether a server needs one here.
pub fn is_needed() -> bool {
    fs::read_to_string("/proc/self/cgroup").is_ok_and(|group| is_of_user(&group))
}

/// Runs this program in a scope of its own. It fails where nobody makes one, as with no way to the user's bus.
pub fn command(program: &Path) -> Command {
    // It becomes the program, with the same number.
    let mut apart = Command::new("systemd-run");
    apart.args(["--user", "--scope", "--quiet", "--collect"]);
    // A shell has no fewer programs or luck than in any other terminal.
    apart.args(["-p", "OOMPolicy=continue", "-p", "TasksMax=infinity", "--"]).arg(program);
    apart
}

/// Whether the user's own systemd has it, and can make another. That of the whole system does nothing for a user.
fn is_of_user(group: &str) -> bool {
    group.contains("/user@")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whatever_the_users_own_systemd_has_leaves_for_a_scope_of_its_own() {
        let user = "0::/user.slice/user-1000.slice";
        for (group, leaves) in [
            (format!("{user}/user@1000.service/app.slice/job.service\n"), true),
            (format!("{user}/user@1000.service/app.slice/app-sofya-12.scope\n"), true),
            (format!("{user}/session-9.scope\n"), false),
            ("0::/system.slice/cron.service\n".into(), false),
            ("0::/\n".into(), false), // a container
            (String::new(), false),
        ] {
            assert_eq!(is_of_user(&group), leaves, "{group}");
        }
    }
}
