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

/// In some places sh is a program that Sofya doesn't know, and that never ends by itself.
fn begin(home: &Home, pane: &Pane) {
    home.start_in("/bin/bash", &server(), pane, &[]);
}

/// Opens a shell that nobody gave a name to, as a new tab does.
fn open_plain(home: &Home, name: &str) -> u32 {
    let pane = Pane { session: name.into(), automatic: Some(name.into()), ..Pane::default() };
    let pane = home.list.add(|_| Ok::<_, std::io::Error>(pane.clone())).unwrap();
    begin(home, &pane);
    pane.number
}

/// It was only kept because this was there. One that somebody else wanted before goes on.
#[test]
fn closing_it_ends_a_shell_that_waits_and_that_nobody_gave_a_name_to() {
    let home = Home::new("close");
    let close = |pane: u32, prepare: &dyn Fn(&mut Outer)| {
        let mut outer = home.attach(&format!("%{pane}"), SIZE);
        outer.see("$");
        prepare(&mut outer);
        outer.say(b"\x02X");
        assert_eq!(outer.end(), Some(0));
        outer.check_clean("closing");
        outer.words()
    };
    let is_there = |pane: u32| home.list.read().unwrap().iter().any(|one| one.number == pane);

    let pane = open_plain(&home, "plain");
    let said = close(pane, &|_| ());
    assert!(said.contains("[plain:1 ended]"), "{said}");
    assert!(!is_there(pane));

    let busy = open_plain(&home, "busy");
    let said = close(busy, &|outer| {
        outer.say(b"printf 'on%s' it; cat\r");
        outer.see("onit");
    });
    assert!(said.contains("[busy:1 goes on."), "{said}");
    let is_kept = |pane: u32| home.list.read().unwrap().iter().any(|one| one.number == pane && one.kept);
    assert!(home.list.is_awake(busy) && is_kept(busy));

    let wanted = open_plain(&home, "wanted");
    let pane = home.list.read().unwrap().into_iter().find(|pane| pane.number == wanted).unwrap();
    home.list.keep(&pane).unwrap();
    assert!(close(wanted, &|_| ()).contains("[wanted:1 goes on."));

    let named = home.open("named", &[]);
    assert!(close(named, &|_| ()).contains("[named:1 goes on."));
}

/// All of it, or nothing: one shell alone isn't the window that its user had.
#[test]
fn closing_a_split_window_ends_all_its_shells_or_none() {
    let home = Home::new("close-all");
    for (name, is_busy) in [("busy", true), ("idle", false)] {
        let first = open_plain(&home, name);
        let spot = Spot { of: first, whole: false, with: None, side: Side::Right, share: 0.5 };
        let second = home.list.split(spot, |_| Pane::default()).unwrap().unwrap();
        begin(&home, &second);
        let mut outer = home.attach(&format!("%{first}"), SIZE);
        outer.see("$");
        outer.say(b"\x02\x1b[C");
        outer.see("2 of 2]");
        if is_busy {
            outer.say(b"printf 'on%s' it; cat\r");
            outer.see("onit");
        }
        outer.say(b"\x02X");
        assert_eq!(outer.end(), Some(0));
        let panes = home.list.read().unwrap();
        assert_eq!(panes.iter().filter(|pane| pane.session == name).count(), if is_busy { 2 } else { 0 }, "{name}");
    }
}

/// The shell stays for the other one. That may be there for hours, so nobody waits for it.
#[test]
fn closing_one_of_two_that_show_the_same_shell_gives_the_terminal_back_soon() {
    let home = Home::new("close-shared");
    let pane = open_plain(&home, "both");
    let [mut first, mut second] = [(); 2].map(|()| home.attach(&format!("%{pane}"), SIZE));
    first.see("$");
    second.see("$");
    let began = Instant::now();
    first.say(b"\x02X");
    assert_eq!(first.end(), Some(0));
    assert!(began.elapsed() < Duration::from_secs(8), "{:?}", began.elapsed());
    assert!(first.words().contains("[both:1 goes on."), "{}", first.words());
    assert!(home.list.is_awake(pane));
    second.say(b"\x02d");
    assert_eq!(second.end(), Some(0));
}
