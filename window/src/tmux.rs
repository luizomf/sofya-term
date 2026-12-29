//! Where the pane of a tmux is. The kernel can't tell: to it, a client of tmux stays wherever it was
//! started.

use std::{
    io::{self, Read},
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

/// A tmux answers in a few milliseconds, and a new tab waits no longer than this for one that hangs.
const PATIENCE: Duration = Duration::from_millis(300);
/// Bytes of an answer: a hundred clients in deep folders.
const MOST: u64 = 16 * 1024;

/// After each answer. A folder's name can hold a line break, and no path has two of these in a row.
const END: &str = "//\n";

/// Of the pane that this process shows, if it's a client of a tmux at the usual socket.
///
/// It asks the same file that the client runs, wherever it is, since another version may not talk to
/// its server. Any program can have that name, but this one already runs in front of the user, as the
/// user, and asking lets it do nothing that it can't do by itself.
pub fn folder(client: u32) -> Option<PathBuf> {
    let tmux = sofya_kernel::program(client).filter(|program| program.ends_with("tmux"))?;
    // It takes the one who asks for one who can't read an accent, unless told so with -u.
    ask(Command::new(tmux).args(["-u", "list-clients", "-F", "#{client_pid} #{pane_current_path}//"]), client, PATIENCE)
}

fn ask(question: &mut Command, client: u32, patience: Duration) -> Option<PathBuf> {
    let mut asked =
        sofya_kernel::start(question.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null())).ok()?;
    let answer = asked.stdout.take()?;
    let (tell, told) = mpsc::channel();
    // Past the limit it closes the pipe, which ends whatever goes on writing.
    thread::spawn(move || tell.send(io::read_to_string(answer.take(MOST))));
    let answer = told.recv_timeout(patience);
    let _ = asked.kill(); // it fails when it's done, as it should be
    let _ = asked.wait();
    find(&answer.ok()?.ok()?, client)
}

fn find(answer: &str, client: u32) -> Option<PathBuf> {
    // The limit may have cut the last one short, and half a path is another folder.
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
        // As a script would, whose own child goes on when it's killed.
        let mut flood = Command::new("/bin/sh");
        flood.args(["-c", "/usr/bin/yes '1 /one//' & wait"]);
        // How long a user waits has nothing to do with it, and two programs have to start first.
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
