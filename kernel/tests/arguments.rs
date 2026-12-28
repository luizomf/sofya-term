//! What a program was started with, read from outside. It has a process of its own, since the tests beside
//! the code look for their only child.

use std::{
    io::Read,
    process::{Command, Stdio},
};

use sofya_kernel::arguments;

#[test]
fn arguments_are_the_ones_that_were_given() {
    let given = ["-c", "echo; read line; exit", "two words", "", "ç", ""];
    let mut shell = Command::new("/bin/sh");
    let shell = shell.args(given).env("SECRET", "hunter2").stdin(Stdio::piped()).stdout(Stdio::piped());
    let mut shell = shell.spawn().expect("it starts");
    // On Linux a program that's just taking the place of the one before has none for a moment.
    shell.stdout.take().expect("it's piped").read_exact(&mut [0]).expect("it's there");
    let found = arguments(shell.id()).expect("it's ours");
    assert_eq!(found[0], "/bin/sh");
    assert_eq!(found[1..], given, "and nothing of the environment");
    drop(shell.stdin.take());
    shell.wait().expect("it ends");
    assert_eq!(arguments(shell.id()), None, "it's gone");
}
