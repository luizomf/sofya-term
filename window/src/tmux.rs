//! Finds the folder of the pane that a tmux client shows. The kernel can't tell: for it, the client stays where it was
//! started.

use std::{
    io::{self, Read},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

/// How long a new tab waits for a tmux that hangs. A healthy one answers in a few milliseconds.
const PATIENCE: Duration = Duration::from_millis(300);
/// The longest answer, in bytes: a hundred clients in deep folders.
const MOST: u64 = 16 * 1024;

/// Comes after each answer. The name of a folder may have a line break in it, but no path has two slashes in a row.
const END: &str = "//\n";

/// The folder of the pane that this process shows, if it's a client of a tmux at the usual socket.
///
/// This runs the same file as the client, since another version may not be able to talk to its server. Any program
/// could have that name, but this one already runs as the user, so it gains nothing by being run again.
pub fn folder(client: u32) -> Option<PathBuf> {
    let tmux = sofya_kernel::program(client).filter(|program| program.ends_with("tmux"))?;
    // Without -u, tmux would replace accents in the output.
    ask(Command::new(tmux).args(["-u", "list-clients", "-F", "#{client_pid} #{pane_current_path}//"]), client, PATIENCE)
}

fn ask(question: &mut Command, client: u32, patience: Duration) -> Option<PathBuf> {
    let mut asked =
        sofya_kernel::start(question.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())).ok()?;
    let answer = asked.stdout.take()?;
    let (tell, told) = mpsc::channel();
    // Past the limit this closes the pipe, which ends a program that goes on writing.
    thread::spawn(move || tell.send(io::read_to_string(answer.take(MOST))));
    let answer = told.recv_timeout(patience);
    let _ = asked.kill(); // it fails if it's done already
    let _ = asked.wait();
    find(&answer.ok()?.ok()?, client)
}

fn find(answer: &str, client: u32) -> Option<PathBuf> {
    // The last one may be cut by the limit, and half of a path is another folder.
    let mut clients = answer.split_inclusive(END).filter_map(|one| one.strip_suffix(END));
    let folder = clients.find_map(|one| one.strip_prefix(&format!("{client} ")))?;
    (!folder.is_empty()).then(|| folder.into())
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn each_client_has_its_own_folder() {
        let answer = "12 /one//\n123 /with a space and ç//\n1 //\n4 ///\n5 /two\n12 lines/\n6 /six//\n";
        assert_eq!(find(answer, 123), Some("/with a space and ç".into()));
        assert_eq!(find(answer, 12), Some("/one".into()));
        assert_eq!((find(answer, 1), find(answer, 2)), (None, None));
        assert_eq!(find(answer, 4), Some("/".into()));
        assert_eq!(find(answer, 5), Some("/two\n12 lines/\n6 /six".into()), "a name can have line breaks");
        assert_eq!(find("12 /one//\n123 /tw", 123), None, "it was cut short");
    }

    #[test]
    fn one_that_never_ends_its_answer_is_read_only_so_far() {
        // A script whose own child goes on when the script is killed.
        let mut flood = Command::new("/bin/sh");
        flood.args(["-c", "/usr/bin/yes '1 /one//' & wait"]);
        // This waits longer, since two programs have to start first and that isn't what is tested.
        assert_eq!(ask(&mut flood, 1, Duration::from_secs(20)), Some("/one".into()));
    }

    #[test]
    fn one_that_hangs_is_not_waited_for() {
        let started = Instant::now();
        assert_eq!(ask(Command::new("/bin/sleep").arg("60"), 1, PATIENCE), None);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn what_is_not_tmux_is_not_asked() {
        assert_eq!(folder(std::process::id()), None);
    }
}
