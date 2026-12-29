//! The picture in the clipboard, which the library for it knows nothing of: `wl-paste` does, and comes with most desktops.

use std::{
    io::Read as _,
    process::{Command, Stdio},
    sync::mpsc::channel,
    thread,
    time::Duration,
};

/// How long the program that has the picture may take to give it. The window that asks stands still meanwhile.
const PATIENCE: Duration = Duration::from_secs(2);

/// As a PNG. None if there's none, if whoever has it doesn't give it, or if there's no `wl-paste`.
pub fn copied_picture() -> Option<Vec<u8>> {
    let mut paste = Command::new("wl-paste");
    paste.args(["--type", "image/png"]);
    said_in_time(paste, PATIENCE)
}

/// What a program prints until it ends well. It's ended if it takes longer than this.
fn said_in_time(mut program: Command, patience: Duration) -> Option<Vec<u8>> {
    let started = program.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn();
    let mut child = started.ok()?;
    let mut out = child.stdout.take()?;
    let (tell, told) = channel();
    thread::spawn(move || {
        let mut said = vec![];
        if out.read_to_end(&mut said).is_ok() {
            let _ = tell.send(said); // it fails when nobody waits any more
        }
    });
    let said = told.recv_timeout(patience).ok();
    if said.is_none() {
        let _ = child.kill(); // it fails when it has just left
    }
    let did_well = child.wait().is_ok_and(|status| status.success());
    said.filter(|said| did_well && !said.is_empty())
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[test]
    fn whoever_gives_nothing_is_not_waited_for() {
        let say = |script: &str| {
            let mut program = Command::new("/bin/sh");
            program.args(["-c", script]);
            said_in_time(program, Duration::from_millis(500))
        };
        assert_eq!(say("printf 'a\\0b'"), Some(b"a\0b".into()));
        assert_eq!((say("printf a; exit 1"), say("true")), (None, None));
        let start = Instant::now();
        assert_eq!(say("printf a; exec sleep 9"), None, "half of one is none");
        assert!(start.elapsed() < Duration::from_secs(3));
        assert_eq!(said_in_time(Command::new("/no/such/program"), PATIENCE), None);
    }
}
