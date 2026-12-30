//! Programs that start with nothing of what is open here. These have a process of their own: beside other tests, one that starts
//! a program out of turn would have a copy of what they open.

use std::{
    env, fs,
    io::Read as _,
    os::unix::{
        fs::PermissionsExt as _,
        net::{UnixListener, UnixStream},
        process::CommandExt as _,
    },
    process::{Command, Stdio},
    thread,
    time::Duration,
};

use sofya_kernel::{accept, alone, connect, output, pair, start};

/// Each of these is over at once, though programs start all the time.
fn are_over(make: impl Fn() -> (UnixStream, UnixStream)) {
    let starts = [(); 2].map(|()| {
        thread::spawn(|| {
            let sleeps = (0..100).map(|_| start(Command::new("/bin/sleep").arg("60").stdin(Stdio::null())).unwrap());
            sleeps.collect::<Vec<_>>()
        })
    });
    let mut heard = true;
    while heard && starts.iter().any(|starts| !starts.is_finished()) {
        let (mut end, other) = make();
        end.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        drop(other);
        heard = end.read_to_end(&mut vec![]).is_ok_and(|read| read == 0); // a signal may cut one read short
    }
    for mut sleep in starts.into_iter().flat_map(|starts| starts.join().unwrap()) {
        sleep.kill().unwrap();
        sleep.wait().unwrap();
    }
    assert!(heard);
}

/// On a Mac, with `UnixStream::pair` and `Command::spawn`, a `sleep` has the other end of some of these.
#[test]
fn whoever_waits_for_an_end_waits_for_no_program_that_started_meanwhile() {
    are_over(|| pair().unwrap());
}

/// The same, with `UnixListener::accept` or `UnixStream::connect`. The end that waits is made as those are: to wait for its turn
/// would leave the other with no program that starts beside it.
#[test]
fn neither_side_of_a_door_waits_for_a_program_that_started_meanwhile() {
    let door = env::temp_dir().join(format!("sofya-door-{}", std::process::id()));
    let listener = UnixListener::bind(&door).unwrap();
    are_over(|| (UnixStream::connect(&door).unwrap(), accept(&listener).unwrap()));
    listener.set_nonblocking(false).unwrap(); // or on a Mac what it lets in has no patience either
    are_over(|| {
        let outside = connect(&door).unwrap();
        (listener.accept().unwrap().0, outside)
    });
    fs::remove_file(door).unwrap();
}

/// On Linux, without the turn, some of these can't run: the file is busy.
#[test]
fn what_was_just_written_runs_though_others_start_meanwhile() {
    let path = env::temp_dir().join(format!("sofya-written-{}", std::process::id()));
    let starts = thread::spawn(|| {
        for _ in 0..100 {
            let mut slow = Command::new("/bin/echo");
            // SAFETY: a child may sleep before it becomes the program.
            unsafe {
                slow.pre_exec(|| {
                    thread::sleep(Duration::from_millis(5));
                    Ok(())
                });
            }
            output(&mut slow).unwrap();
        }
    });
    let mut ran = Ok(());
    while ran.is_ok() && !starts.is_finished() {
        let turn = alone();
        fs::write(&path, "#!/bin/sh\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        drop(turn);
        ran = Command::new(&path).output().map(drop); // as a program of others does, which knows of no turn
    }
    starts.join().unwrap();
    fs::remove_file(&path).unwrap();
    ran.unwrap();
}
