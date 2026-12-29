//! When a service of systemd ends, so does all that it started, wherever it went since: a window that a job opened, or
//! an app that the desktop runs as a service. Whoever is in one starts a server in a scope of its own, which is
//! no service's. What an ssh starts needs none: it stays there when the login ends, unless logind was told to end that too.

use std::{fs, path::Path, process::Command};

/// Runs this program out of the service where this one is, if it's in one.
pub fn command(program: &Path) -> Command {
    if !fs::read_to_string("/proc/self/cgroup").is_ok_and(|group| is_service(&group)) {
        return Command::new(program);
    }
    // It becomes the program, with the same number.
    let mut apart = Command::new("systemd-run");
    apart.args(["--user", "--scope", "--quiet", "--collect", "--"]).arg(program);
    apart
}

/// Whether that's one of the user's: those of the whole system can't be left.
fn is_service(group: &str) -> bool {
    let group = group.trim_end();
    group.contains("/user@") && group.ends_with(".service")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_in_a_service_of_the_user_leaves_it() {
        let user = "0::/user.slice/user-1000.slice";
        for (group, leaves) in [
            (format!("{user}/user@1000.service/app.slice/job.service\n"), true),
            (format!("{user}/user@1000.service/app.slice/app-sofya-12.scope\n"), false),
            (format!("{user}/session-9.scope\n"), false),
            ("0::/system.slice/cron.service\n".into(), false),
            ("0::/\n".into(), false), // a container
            (String::new(), false),
        ] {
            assert_eq!(is_service(&group), leaves, "{group}");
        }
    }
}
