//! Keys reach the program as they would in any terminal.

use super::*;

/// Writes every byte that it gets in a file, as it comes.
const LISTENS: &str = "stty raw -echo; printf ready; : > listens; exec cat > typed";

fn heard(home: &Home, outer: &mut Outer, typed: &[u8], wanted: &[u8]) {
    let before = fs::read(home.folder.join("typed")).unwrap_or_default().len();
    outer.say(typed);
    let end = Instant::now() + PATIENCE;
    loop {
        outer.pump();
        let all = fs::read(home.folder.join("typed")).unwrap_or_default();
        if all[before..].len() >= wanted.len() {
            assert_eq!(all[before..].escape_ascii().to_string(), wanted.escape_ascii().to_string());
            return;
        }
        assert!(Instant::now() < end, "{}: {}", typed.escape_ascii(), all[before..].escape_ascii());
        thread::sleep(MOMENT);
    }
}

#[test]
fn a_program_gets_the_keys_that_were_pressed() {
    let home = Home::new("keys");
    home.open("a", &["/bin/sh", "-c", LISTENS]);
    let mut outer = home.attach("a", SIZE);
    outer.see("ready");
    // Keys in the encoding of old terminals, and in the one of new ones.
    for (typed, wanted) in [
        ("ls -la|~{}\\\"'", "ls -la|~{}\\\"'"),
        ("\r\t\x7f\x03\x04\x1a\x00", "\r\t\x7f\x03\x04\x1a\x00"),
        ("ação ü ñ 日本 👋", "ação ü ñ 日本 👋"),
        ("\x1b[A\x1b[B\x1b[C\x1b[D\x1b[H\x1b[F", "\x1b[A\x1b[B\x1b[C\x1b[D\x1b[H\x1b[F"),
        ("\x1b[5~\x1b[6~\x1b[3~\x1bOP\x1b[15~\x1b[24~", "\x1b[5~\x1b[6~\x1b[3~\x1bOP\x1b[15~\x1b[24~"),
        ("\x1b[1;5C\x1b[1;2A\x1b[Z", "\x1b[1;5C\x1b[1;2A\x1b[Z"),
        ("\x1bb\x1b\x7f\x1bf", "\x1bb\x1b\x7f\x1bf"),
        ("\x1b[99;5u\x1b[97;1u\x1b[13u", "\x03a\r"),
        ("\x02\x02", "\x02"),
        ("\x1b[98;5u\x1b[98;5u", "\x02"),
        ("\x1b[200~one\r\ntwo\x1b[201~", ""),
    ] {
        heard(&home, &mut outer, typed.as_bytes(), wanted.as_bytes());
    }
    outer.until("a question", |outer| outer.words().contains("y pastes"));
    heard(&home, &mut outer, b"y", b"one\rtwo");
    heard(&home, &mut outer, b"\x1b", b"\x1b"); // an Escape alone goes on once it's clear that nothing follows it
}

/// A paste and the keys after it arrive at once. That Enter was for the line, and doesn't say yes to the question.
#[test]
fn no_key_typed_before_the_question_answers_it() {
    let home = Home::new("paste");
    home.open("a", &["/bin/sh", "-c", LISTENS]);
    let mut outer = home.attach("a", SIZE);
    outer.see("ready");
    outer.say(b"\x1b[200~rm one\nrm two\n\x1b[201~y");
    outer.until("why nothing came of it", |outer| outer.words().contains("nothing was pasted"));
    outer.say(b" z");
    assert_eq!(
        home.wait_for("typed", |said| said.ends_with('z')),
        "y z",
        "nobody asked for the words, and none is lost"
    );
}

/// The window ends by itself while somebody types, and any key may be a yes in the next one.
#[test]
fn what_was_typed_for_a_window_that_ended_is_not_for_the_next() {
    let home = Home::new("next");
    home.open("a", &["/bin/sh", "-c", LISTENS]);
    home.wait_until("it listens", || home.folder.join("listens").exists());
    let pane = home.open("b", &["/bin/sh", "-c", "echo there; exec cat"]);
    home.list.visit(1).unwrap();
    let mut outer = home.attach("b", SIZE);
    outer.see("there");
    assert!(home.list.sleep(pane).unwrap());
    outer.say(b"yes\r");
    outer.see("ready");
    outer.say(b"z");
    assert_eq!(home.wait_for("typed", |said| said.ends_with('z')), "z");
}

#[test]
fn what_is_typed_while_it_begins_is_not_lost() {
    let home = Home::new("early");
    home.open("a", &["/bin/sh", "-c", LISTENS]);
    home.wait_until("it listens", || home.folder.join("listens").exists());
    let mut outer = home.attach("a", SIZE);
    outer.say(b"early");
    outer.until("the program has it", |_| fs::read(home.folder.join("typed")).is_ok_and(|typed| typed == b"early"));
}

#[test]
fn the_mouse_goes_to_who_asked_for_it_and_selects_for_the_others() {
    let home = Home::new("mouse");
    let line = "printf '\\033[?1002h\\033[?1006h'; ".to_owned() + LISTENS;
    home.open("a", &["/bin/sh", "-c", &line]);
    let mut outer = home.attach("a", SIZE);
    outer.see("ready");
    heard(&home, &mut outer, b"\x1b[<0;3;4M\x1b[<0;3;4m", b"\x1b[<0;3;4M\x1b[<0;3;4m");
    let text = home.open("b", &["/bin/sh", "-c", "echo some words here; read -r x"]);
    let mut other = home.attach(&format!("%{text}"), SIZE);
    other.see("some words here");
    other.say(b"\x1b[<0;6;1M\x1b[<32;9;1M\x1b[<32;10;1M\x1b[<0;10;1m");
    other.until("the clipboard has it", |outer| outer.log.windows(14).any(|some| some == b"\x1b]52;c;d29yZHM"));
}

#[test]
fn a_look_back_says_how_far_it_is_and_ends_as_in_tmux() {
    let home = Home::new("back");
    let pane = home.open("a", &["/bin/sh", "-c", "seq 1 200; exec cat"]);
    let mut outer = home.attach("a", SIZE);
    outer.see("200");
    outer.say(b"\x02\x1b[5~");
    outer.see("[24/");
    outer.say(b"\x1b[5~");
    outer.see("[48/");
    assert!(!outer.text().contains("200"));
    outer.say(b"q");
    outer.until("the end", |outer| outer.text().contains("200") && !outer.text().contains("/1"));
    outer.say(b"\x1b[<64;5;5M");
    outer.see("[3/");
    outer.say(b"\x1b[6~");
    outer.see("200");
    home.compare(pane, &mut outer, "back at the end");
}
