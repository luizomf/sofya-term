//! What `sofya candle` leaves behind, in a terminal and out of one.

use std::process::{Command, Stdio};

use super::*;

impl Home {
    fn light(&self) -> Outer {
        let mut outer = self.type_with(&["candle"], SIZE, |command| command.env("COLORTERM", "truecolor"));
        outer.see("\u{1fb0b}"); // one of the characters that only a drawing has
        outer
    }
}

#[test]
fn it_burns_until_a_key_and_says_how_the_terminal_did() {
    let home = Home::new("candle");
    for key in ["q", "\x03", "\x1b", "\x1b[A"] {
        let mut outer = home.light();
        outer.say(key.as_bytes());
        assert_eq!(outer.end(), Some(0), "{key:?}");
        outer.check_clean(key);
        let said = outer.words();
        assert!(said.contains(" frames, the slowest in ") && said.contains(" ms"), "{key:?}: {said}");
    }
}

#[test]
fn it_follows_the_size_of_the_terminal() {
    let home = Home::new("candle-size");
    let mut outer = home.light();
    let is_drawn = |letter: char| ('\u{1fb00}'..='\u{1fb3b}').contains(&letter);
    let is_past = |outer: &Outer| outer.text().lines().any(|line| line.chars().skip(60).any(is_drawn));
    assert!(!is_past(&outer), "it's in the middle");
    outer.resize([140, 40]);
    outer.until("it's in the middle again", is_past);
    outer.say(b"q");
    outer.end();
    outer.check_clean("another size");
}

#[test]
fn whoever_ends_it_finds_the_terminal_as_it_was() {
    let home = Home::new("candle-kill");
    for signal in [Signal::TERM, Signal::HUP, Signal::INT, Signal::KILL] {
        let mut outer = home.light();
        outer.signal(signal);
        outer.end();
        outer.check_clean(&format!("{signal:?}"));
    }
}

/// As one at the other side of a link that is gone: hours of frames would wait in memory.
#[test]
fn a_terminal_that_takes_nothing_is_owed_one_frame() {
    let home = Home::new("candle-still");
    let mut outer = home.type_with(&["candle"], [200, 60], |command| command.env("COLORTERM", "truecolor"));
    outer.see("\u{1fb0b}");
    let before = outer.log.len();
    thread::sleep(Duration::from_secs(12)); // it gives up on an answer after five
    outer.say(b"q");
    outer.end();
    let frames = outer.log[before..].windows(4).filter(|some| some == b"\x1b[5n").count();
    assert!(frames <= 2, "{frames} of them");
    outer.check_clean("a wait");
}

#[test]
fn it_says_nothing_in_a_pipe_and_with_more_words_there_is_no_such_thing() {
    let run = |words: &[&str]| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_sofya-cli"));
        let done = command.args(words).stdin(Stdio::null()).output().unwrap();
        (done.status.code(), String::from_utf8([done.stdout, done.stderr].concat()).unwrap())
    };
    assert_eq!(run(&["candle"]), (Some(0), String::new()));
    let (code, said) = run(&["candle", "--help"]);
    assert!(code == Some(2) && said.starts_with("sofya: there's no command candle;"), "{said}");
}
