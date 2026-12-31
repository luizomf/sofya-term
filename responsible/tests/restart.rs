//! This call is private to macOS, and may change without notice.
#![cfg(target_os = "macos")]

use std::{env, fs, process::Command};

unsafe extern "C" {
    safe fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
}

/// Runs one of the two steps below. They're only tests so that they have a program to run in.
const fn step(name: &str) -> [&str; 4] {
    ["--ignored", "--exact", "--nocapture", name]
}

#[test]
fn a_program_that_restarts_answers_for_itself() {
    // The project may be on the Desktop or in the Documents, where the program would need permission to read its own
    // file, and wait for somebody to give it.
    let place = env::temp_dir().join(format!("sofya-restart-{}", std::process::id()));
    fs::create_dir(&place).unwrap();
    let program = place.join("restart");
    fs::copy(env::current_exe().unwrap(), &program).unwrap();
    let run = |name| {
        let output = Command::new(&program).args(step(name)).current_dir(&place).output().unwrap();
        String::from_utf8(output.stdout).unwrap()
    };
    let (before, after) = (run("second_step"), run("first_step"));
    fs::remove_dir_all(&place).unwrap();
    if before.contains("itself: true") {
        // Whoever started the tests is gone, as with nohup, and then every program is responsible for itself.
        return println!("nothing to see from here");
    }
    assert!(before.contains("itself: false"), "{before}");
    assert!(after.contains("itself: true"));
}

#[test]
#[ignore = "a step of the other"]
fn first_step() {
    panic!("{}", sofya_responsible::restart(step("second_step").map(Into::into)));
}

#[test]
#[ignore = "a step of the other"]
fn second_step() {
    let own = std::process::id().cast_signed();
    println!("itself: {}", responsibility_get_pid_responsible_for_pid(own) == own);
}
