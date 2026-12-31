//! The server and its shell keep nothing open that the program that started them had open.

use std::{
    env, fs,
    io::{Error, pipe},
    path::Path,
};

use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    io::{FdFlags, fcntl_dupfd_cloexec, fcntl_setfd},
};
use sofya_panes::{List, Pane, Start};

/// Alone in its file, since whatever another test starts meanwhile would have the pipe too.
#[test]
fn whoever_waits_for_the_end_of_a_pipe_gets_it_while_the_window_lives() {
    let server = Path::new(env!("CARGO_BIN_EXE_sofya-server"));
    // Short: a socket's path has at most 104 bytes.
    let home = Path::new("/tmp").join(format!("sofya-inherited-{}", std::process::id()));
    let list = List::at(&home).unwrap();
    // From an app it starts itself again: see `sofya_responsible`.
    let app = home.join("Contents/MacOS");
    fs::create_dir_all(&app).unwrap();
    fs::copy(server, app.join("sofya-server")).unwrap();
    for program in [server, &app.join("sofya-server")] {
        let (end, open) = pipe().unwrap();
        let far = fcntl_dupfd_cloexec(&open, 100).unwrap();
        fcntl_setfd(&open, FdFlags::empty()).unwrap();
        fcntl_setfd(&far, FdFlags::empty()).unwrap();

        let command = ["/bin/sleep".into(), "60".into()];
        // The folder of the project may be in the Desktop, and macOS would ask whether this program may use it.
        let pane = Pane { session: "docs".into(), folder: Some(home.clone()), ..Pane::default() };
        let pane = list.add(|_| Ok::<_, Error>(pane)).unwrap();
        let environment = [("SOFYA_STATE_DIR".into(), home.clone().into_os_string())];
        let how =
            Start { command: &command, environment: Some(&environment), size: Some([80, 24]), ..Start::default() };
        list.start_with(program, &pane, how).unwrap();
        drop((open, far));

        let ended = poll(&mut [PollFd::new(&end, PollFlags::IN)], Some(&Timespec { tv_sec: 5, tv_nsec: 0 })).unwrap();
        let lives = list.status(pane.number).unwrap().is_some();
        list.kill(pane.number).unwrap();
        assert!(lives, "{}", program.display());
        assert_eq!(ended, 1, "{} has it open", program.display());
    }
    fs::remove_dir_all(&home).unwrap();
}
