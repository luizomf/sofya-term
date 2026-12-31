//! However `sofya attach` ends, the terminal is as it was before, and the window goes on.

use super::*;

/// Changes all the modes of the terminal that it can, and then repeats what is typed.
const PROGRAM: &str = "printf '\\033[?1049h\\033[?1000h\\033[?2004h\\033[?25l\\033]12;red\\007\\033[5 q\\033]2;title\\007there'; \
                       while read -r x; do echo \"$x\"; done";

fn attached(home: &Home) -> (u32, Outer) {
    let pane = home.open("a", &["/bin/sh", "-c", PROGRAM]);
    let mut outer = home.attach("a", SIZE);
    outer.see("there");
    outer.settle();
    (pane, outer)
}

#[test]
fn leaving_says_how_to_come_back() {
    let home = Home::new("leave");
    let (pane, mut outer) = attached(&home);
    outer.say(b"\x02d");
    assert_eq!(outer.end(), Some(0));
    outer.check_clean("leaving");
    assert!(
        outer.words().contains(&format!("[a:1 goes on. sofya attach -t %{pane} brings it back]")),
        "{}",
        outer.text()
    );
    assert!(home.list.is_awake(pane));
    let mut again = home.attach(&format!("%{pane}"), SIZE);
    again.see("there");
}

#[test]
fn whoever_ends_it_leaves_the_terminal_as_it_was() {
    let home = Home::new("kill");
    for signal in [Signal::TERM, Signal::HUP, Signal::INT, Signal::QUIT, Signal::KILL] {
        let (pane, mut outer) = attached(&home);
        outer.signal(signal);
        outer.end();
        outer.check_clean(&format!("{signal:?}"));
        assert!(home.list.is_awake(pane), "{signal:?}");
        home.list.kill(pane).unwrap();
    }
}

/// By then the shell is editing a line, with terminal settings of its own.
#[test]
fn a_kill_leaves_alone_what_the_shell_did_since() {
    let home = Home::new("since");
    let (_, mut outer) = attached(&home);
    outer.signal(Signal::STOP);
    let mut own = outer.before.clone();
    own.local_modes ^= rustix::termios::LocalModes::ECHO;
    rustix::termios::tcsetattr(&outer.tty, rustix::termios::OptionalActions::Now, &own).unwrap();
    outer.signal(Signal::KILL);
    outer.end();
    thread::sleep(Duration::from_millis(500));
    assert_eq!(tcgetattr(&outer.tty).unwrap().local_modes, own.local_modes);
}

/// As when a phone goes out of reach, and its ssh gives up.
#[test]
fn a_cut_link_ends_it_and_nothing_else() {
    let home = Home::new("cut");
    let (pane, mut outer) = attached(&home);
    let client = outer.client().unwrap();
    outer.pty = None;
    home.wait_until("its end", || rustix::process::test_kill_process(client).is_err());
    assert!(home.list.is_awake(pane));
    let mut again = home.attach("a", SIZE);
    again.see("there");
}

#[test]
fn it_goes_on_after_a_stop() {
    let home = Home::new("stop");
    let (pane, mut outer) = attached(&home);
    outer.signal(Signal::STOP);
    // A shell takes the terminal back like this when its job stops.
    outer.emulator.take(b"\x1b[?1049l\x1b[?25h\x1b[mthe shell was here\r\n");
    outer.signal(Signal::CONT);
    outer.until("all of it again", |outer| outer.text().starts_with("there") && !outer.text().contains("the shell"));
    home.compare(pane, &mut outer, "after it");
    outer.say(b"\x02d");
    assert_eq!(outer.end(), Some(0));
    outer.check_clean("a stop");
}

#[test]
fn the_last_window_to_end_ends_it() {
    let home = Home::new("over");
    home.open("a", &["/bin/sh", "-c", "echo there; read -r x"]);
    let mut outer = home.attach("a", SIZE);
    outer.see("there");
    outer.say(b"\r");
    assert_eq!(outer.end(), Some(0));
    outer.check_clean("the end of its window");
    assert!(outer.words().contains("[a:1 ended]"), "{}", outer.text());
}

#[test]
fn one_that_sleeps_with_no_other_awake_says_how_it_wakes() {
    let home = Home::new("sleeps");
    let (pane, mut outer) = attached(&home);
    outer.say(b"\x02x");
    outer.until("a question", |outer| outer.words().contains("y puts it to sleep"));
    outer.say(b"n");
    outer.until("a no", |outer| !outer.words().contains("y puts it"));
    outer.say(b"\x02xy");
    assert_eq!(outer.end(), Some(0));
    outer.check_clean("sleep");
    assert!(outer.words().contains(&format!("[a:1 sleeps. sofya attach -t %{pane} wakes it]")), "{}", outer.text());
}
