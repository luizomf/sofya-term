//! macOS has this call only for itself, and may change it without a word.
#![cfg(target_os = "macos")]

use std::{env, fs, process::Command};

unsafe extern "C" {
    safe fn responsibility_get_pid_responsible_for_pid(pid: libc::pid_t) -> libc::pid_t;
}

/// Runs one of the two steps below, which are tests only to have a program to be in.
const fn step(name: &str) -> [&str; 4] {
    ["--ignored", "--exact", "--nocapture", name]
}

#[test]
fn a_program_that_restarts_answers_for_itself() {
    // From the Desktop or the Documents, where the project may be, it would need permission to read
    // its own file, and wait for somebody to give it.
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
        // Whoever started the tests is gone, as nohup leaves them, and then every program does.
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
