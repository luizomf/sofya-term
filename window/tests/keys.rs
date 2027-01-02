//! `sofya list-keys` of the app, which is the one that knows its keys: what is typed after the command reaches the list.
//! And what the app prints by itself, the keys and its help, has colors only in a terminal.
#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    fs,
    io::{ErrorKind, Read as _},
    os::{fd::AsFd as _, unix::fs::DirBuilderExt as _},
    path::{Path, PathBuf},
    process::{self, Command, Stdio},
    thread,
    time::Duration,
};

use rustix::fs::{OFlags, fcntl_getfl, fcntl_setfl};

/// What the app prints in a terminal, as the terminal gets it. With `plain`, for somebody who wants no color.
fn seen(home: &Path, arguments: &[&str], plain: bool) -> String {
    let (mut pty, pts) = sofya_kernel::open_pty().unwrap();
    fcntl_setfl(&pty, fcntl_getfl(&pty).unwrap() | OFlags::NONBLOCK).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_sofya"));
    command.args(arguments).env("SOFYA_STATE_DIR", home).env("HOME", home).env("TERM", "xterm-256color");
    command.env_remove("SSH_CONNECTION").env_remove("NO_COLOR");
    if plain {
        command.env("NO_COLOR", "1");
    }
    command.stdin(Stdio::null()).stdout(pts.as_fd().try_clone_to_owned().unwrap()).stderr(Stdio::null());
    let mut child = sofya_kernel::start(&mut command).unwrap();
    drop(command); // it has the terminal open too
    let (mut said, mut is_over) = (vec![], false);
    loop {
        let mut bytes = [0; 4096];
        match pty.read(&mut bytes) {
            Ok(read) if read > 0 => said.extend_from_slice(&bytes[..read]),
            Err(error) if error.kind() != ErrorKind::WouldBlock => break,
            // Once more after its end, for what it printed last.
            _ if is_over => break,
            _ => {
                is_over = child.try_wait().unwrap().is_some();
                thread::sleep(Duration::from_millis(5));
            }
        }
    }
    drop(pts);
    String::from_utf8(said).unwrap().replace("\r\n", "\n")
}

/// Without what a terminal was told to paint.
fn bare(painted: &str) -> String {
    let mut left = painted;
    let mut bare = String::new();
    while let Some((before, after)) = left.split_once("\x1b[") {
        bare.push_str(before);
        left = after.split_once('m').expect(painted).1;
    }
    bare + left
}

/// The app prints these itself, so it's the app that has to paint them, and only for whoever looks.
#[test]
fn the_app_paints_its_keys_and_its_help_in_a_terminal_and_nowhere_else() {
    let home = PathBuf::from("/tmp").join(format!("sofya-keys-seen-{}", process::id()));
    fs::DirBuilder::new().mode(0o700).create(&home).unwrap();
    let told = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sofya"));
        command.args(arguments).env("SOFYA_STATE_DIR", &home).env("HOME", &home).env_remove("SSH_CONNECTION");
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let output = sofya_kernel::output(&mut command).unwrap();
        [output.stdout, output.stderr].map(|said| String::from_utf8(said).unwrap())
    };
    let piped = |arguments: &[&str]| told(arguments)[0].clone();
    let all = [&["list-keys", "split"][..], &["--help"], &["help", "app"]].map(|arguments| {
        let plain = piped(arguments);
        (arguments, seen(&home, arguments, false), seen(&home, arguments, true), plain)
    });
    let version = (seen(&home, &["--version"], false), piped(&["--version"]));
    // The app is the only `sofya` that a Mac has, so the pages behind a word are its own too.
    let pages = [("agents", "To use another window"), ("window", "WINDOW, for -t"), ("commands", "Every command")]
        .map(|(word, begins)| (word, begins, piped(&["help", word])));
    let [_, wrong] = told(&["lss"]);
    fs::remove_dir_all(&home).unwrap();
    assert!(version.0 == version.1 && version.1.starts_with("sofya "), "one line, with nothing to paint: {version:?}");
    for (word, begins, page) in &pages {
        assert!(page.starts_with(begins), "sofya help {word}: {page}");
    }
    assert!(
        wrong.ends_with("sofya --help lists them all\n"),
        "where the commands are, and not only its own options: {wrong}"
    );
    for (arguments, painted, refused, plain) in &all {
        assert!(!plain.contains('\x1b') && plain.lines().count() > 4, "{arguments:?}: {plain}");
        assert_eq!((&bare(painted), refused), (plain, plain), "{arguments:?}: {painted:?}");
        assert!(painted.matches("\x1b[").count() >= 10, "{arguments:?}: {painted:?}");
    }
    let [(_, keys, ..), (_, help, _, plain), (_, ours, ..)] = &all;
    assert!(keys.starts_with("\x1b[2mTabs\x1b[m\n    \x1b[1m") && keys.contains("\n\x1b[2mSplits\x1b[m\n"), "{keys:?}");
    assert!(help.contains("\n  \x1b[1msofya help app\x1b[m        what the app itself takes"), "{help:?}");
    assert!(plain.lines().count() <= 34, "it fits in the screen of a new window: {}", plain.lines().count());
    assert!(ours.starts_with("\x1b[2mOf the app\x1b[m\n  \x1b[1m-e COMMAND ARGS...\x1b[m    "), "{ours:?}");
}

#[test]
fn the_app_prints_the_keys_that_answer_to_the_word_typed_after_the_command() {
    let home = PathBuf::from("/tmp").join(format!("sofya-keys-{}", process::id()));
    fs::DirBuilder::new().mode(0o700).create(&home).unwrap();
    let say = |arguments: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sofya"));
        command.args(arguments).env("SOFYA_STATE_DIR", &home).env("HOME", &home).env_remove("SSH_CONNECTION");
        command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let output = sofya_kernel::output(&mut command).unwrap();
        let [out, error] = [output.stdout, output.stderr].map(|said| String::from_utf8(said).unwrap());
        (output.status.code(), out, error)
    };
    let (all, split, none, wrong) =
        (say(&["list-keys"]), say(&["lsk", "split"]), say(&["list-keys", "xyzzy"]), say(&["list-keys", "-x"]));
    let second = say(&["list-keys", "split", "xyzzy"]);
    fs::remove_dir_all(&home).unwrap();
    let (code, said, error) = all;
    assert!(code == Some(0) && error.is_empty(), "{error}");
    assert!(
        said.starts_with("Tabs\n") && said.contains("\nSplits\n") && said.contains("\nSearch and copy\n"),
        "{said}"
    );
    let (code, said, error) = split;
    assert!(code == Some(0) && error.is_empty(), "{error}");
    assert!(said.contains("\nSplits\n") && !said.contains("a new tab") && said.lines().count() > 8, "{said}");
    let (code, said, error) = none;
    assert_eq!((code, &*said), (Some(1), ""), "{error}");
    assert!(error.starts_with("sofya: no key answers to xyzzy. The groups: Tabs, "), "{error}");
    assert_eq!(wrong.0, Some(2), "{}", wrong.2);
    assert_eq!((second.0, &*second.1), (Some(1), ""), "every word that was typed gets there: {}", second.2);
}
