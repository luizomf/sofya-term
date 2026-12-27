//! Where the pane of a tmux is. The kernel can't tell: to it, a client of tmux stays wherever it was
//! started.

use std::{
    io,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

/// A tmux answers in a few milliseconds, and a new tab waits no longer than this for one that hangs.
const PATIENCE: Duration = Duration::from_millis(300);

/// Of the pane that this process shows, if it's a client of a tmux at the usual socket.
pub fn folder(client: u32) -> Option<PathBuf> {
    let tmux = sofya_kernel::program(client).filter(|program| program.ends_with("tmux"))?;
    // It takes the one who asks for one who can't read an accent, unless told so with -u.
    ask(Command::new(tmux).args(["-u", "list-clients", "-F", "#{client_pid} #{pane_current_path}"]), client)
}

fn ask(question: &mut Command, client: u32) -> Option<PathBuf> {
    let mut asked = question.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let answer = asked.stdout.take()?;
    let (tell, told) = mpsc::channel();
    thread::spawn(move || tell.send(io::read_to_string(answer)));
    let answer = told.recv_timeout(PATIENCE);
    let _ = asked.kill(); // it fails when it's done, as it should be
    let _ = asked.wait();
    find(&answer.ok()?.ok()?, client)
}

fn find(answer: &str, client: u32) -> Option<PathBuf> {
    let folder = answer.lines().find_map(|line| line.strip_prefix(&format!("{client} ")))?;
    (!folder.is_empty()).then(|| folder.into())
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn each_client_has_its_own_folder() {
        let answer = "12 /one\n123 /with a space and ç\n1 \n";
        assert_eq!(find(answer, 123), Some("/with a space and ç".into()));
        assert_eq!(find(answer, 12), Some("/one".into()));
        assert_eq!((find(answer, 1), find(answer, 2)), (None, None));
    }

    #[test]
    fn one_that_hangs_is_not_waited_for() {
        let started = Instant::now();
        assert_eq!(ask(Command::new("/bin/sleep").arg("60"), 1), None);
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn what_is_not_tmux_is_not_asked() {
        assert_eq!(folder(std::process::id()), None);
    }
}
