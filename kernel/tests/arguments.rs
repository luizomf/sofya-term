//! What a program was started with, read from outside. It has a process of its own, since the tests beside
//! the code look for their only child.
#![cfg(target_os = "macos")]

use std::process::{Command, Stdio};

use sofya_kernel::arguments;

#[test]
fn arguments_are_the_ones_that_were_given() {
    let given = ["-c", "read line; exit", "two words", "", "ç", ""];
    let mut shell = Command::new("/bin/sh");
    let mut shell = shell.args(given).env("SECRET", "hunter2").stdin(Stdio::piped()).spawn().expect("it starts");
    let found = arguments(shell.id()).expect("it's ours");
    assert_eq!(found[0], "/bin/sh");
    assert_eq!(found[1..], given, "and nothing of the environment");
    drop(shell.stdin.take());
    shell.wait().expect("it ends");
    assert_eq!(arguments(shell.id()), None, "it's gone");
}
