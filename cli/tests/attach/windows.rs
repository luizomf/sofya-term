//! From one window to another, by the keys and the commands that tmux has.

use super::*;

/// Three of them, each with a number to know it by.
fn three(home: &Home) -> [u32; 3] {
    ["one", "two", "three"].map(|name| {
        let pane = home.open("notes", &["/bin/sh", "-c", &format!("echo this is {name}; exec cat")]);
        home.list.visit(pane).unwrap();
        thread::sleep(Duration::from_millis(3)); // or nobody knows which was the last
        pane
    })
}

#[test]
fn the_keys_of_tmux_go_from_window_to_window() {
    let home = Home::new("keys2");
    three(&home);
    let mut outer = home.attach("notes", SIZE);
    outer.see("this is three");
    for (keys, wanted) in [
        ("\x02n", "one"),
        ("\x02n", "two"),
        ("\x02p", "one"),
        ("\x02l", "two"),
        ("\x02l", "one"),
        ("\x023", "three"),
        ("\x02p\x02p", "one"),
        ("\x02w2", "one"),
    ] {
        outer.say(keys.as_bytes());
        outer.until(keys, |outer| {
            outer.words().starts_with(&format!("this is {wanted}")) && !outer.words().contains("1*")
        });
    }
    outer.say(b"\x02w");
    outer.until("the list", |outer| ["1* cat", "1* busybox"].iter().any(|line| outer.text().contains(line)));
    outer.say(b" ");
    outer.until("no words over it", |outer| !outer.words().contains("1*"));
    outer.say(b"\x02>");
    outer.say(b"\x02p");
    outer.until("the one that was second", |outer| outer.words() == "this is two");
}

#[test]
fn the_list_says_in_words_how_the_agent_of_each_window_is() {
    let home = Home::new("how");
    let own = home.open("notes", &["/bin/sh", "-c", "echo here; exec cat"]);
    for state in ["working", "blocked", "done"] {
        let program = format!(r"printf '\033]7501;state={state}:app=agent\a'; echo said {state}; exec cat");
        home.open("notes", &["/bin/sh", "-c", &program]);
    }
    let mut outer = home.attach(&format!("%{own}"), SIZE);
    outer.see("here");
    let mut list = |step: &str, wanted: [&str; 4]| {
        let deadline = Instant::now() + PATIENCE;
        loop {
            outer.say(b"\x02w");
            outer.until("the list", |outer| outer.text().contains("4 "));
            let text = outer.text();
            outer.say(b" ");
            outer.until("no list", |outer| !outer.text().contains("4 "));
            // `cat` may have the name of what has it in one program with others.
            let ends =
                |line: &str, how: &str| ["cat", "busybox"].iter().any(|name| line.ends_with(&format!("{name}{how}")));
            let numbers = ["1* ", "2 ", "3 ", "4 "];
            let says = |(number, how): (&str, &str)| {
                text.lines().any(|line| line.contains(number) && ends(line.trim_end(), how))
            };
            if numbers.into_iter().zip(wanted).all(says) {
                break;
            }
            assert!(Instant::now() < deadline, "{step}:\n{text}");
        }
    };
    list("at first", ["", " works", " needs you", " answered"]);
}

#[test]
fn a_new_window_begins_and_the_last_one_is_where_its_end_leads() {
    let home = Home::new("new");
    let [_, two, three] = three(&home);
    let other = home.open("other", &["/bin/sh", "-c", "echo elsewhere; exec cat"]);
    let mut outer = home.attach(&format!("%{two}"), SIZE);
    outer.see("this is two");
    outer.say(b"\x02c");
    outer.until("a shell", |outer| outer.words().ends_with('$'));
    let panes = home.list.read().unwrap();
    assert_eq!(panes.iter().filter(|pane| pane.session == "notes").count(), 4);
    outer.say(b"exit\r");
    outer.see("this is two");
    outer.say(b"\x02&");
    outer.until("a question", |outer| outer.words().contains("y ends it"));
    outer.say(b"y");
    outer.see("this is three");
    assert!(home.list.is_gone(two));
    // Of any session, and what nobody saw yet comes last.
    outer.say(b"\x02&y");
    outer.see("this is one");
    outer.say(b"\x02&y");
    outer.see("elsewhere");
    assert!(home.list.is_gone(three) && home.list.is_awake(other));
}

#[test]
fn another_session_is_a_key_or_a_command_away() {
    let home = Home::new("sessions");
    three(&home);
    home.open("other", &[]);
    let mut outer = home.attach("other", SIZE);
    outer.until("a shell", |outer| outer.words().ends_with('$'));
    outer.say(b"\x02L");
    outer.see("this is three");
    outer.say(b"\x02L");
    outer.until("a shell", |outer| outer.words().ends_with('$'));
    // Somebody types it there, and it's this terminal that goes.
    outer.say(format!("{} attach -t notes:2\r", env!("CARGO_BIN_EXE_sofya-cli")).as_bytes());
    outer.until("the other", |outer| outer.words() == "this is two");
}

/// They are pressed without looking, and whoever put a window to sleep would have to do it again.
#[test]
fn going_back_wakes_nothing_and_says_so() {
    let home = Home::new("back");
    let [one, two, three] = three(&home);
    let other = home.open("other", &["/bin/sh", "-c", "echo elsewhere; exec cat"]);
    home.list.visit(other).unwrap();
    let mut outer = home.attach(&format!("%{three}"), SIZE);
    outer.see("this is three");
    assert!(home.list.sleep(two).unwrap());
    outer.say(b"\x02l");
    outer.see("this is one");
    assert!(home.list.sleep(three).unwrap() && home.list.sleep(other).unwrap());
    for (keys, words) in [("\x02l", "no other window"), ("\x02L", "no other session")] {
        outer.say(keys.as_bytes());
        outer.until(words, |outer| outer.words().contains(words));
        outer.say(b" ");
        outer.until("no words over it", |outer| !outer.words().contains(words));
    }
    assert!(outer.words().starts_with("this is one") && home.list.is_awake(one));
    assert!([two, three, other].iter().all(|pane| home.list.process(*pane).unwrap().is_none()));
}

#[test]
fn a_window_that_gets_another_shell_stays() {
    let home = Home::new("respawn");
    let [one, ..] = three(&home);
    let mut outer = home.attach(&format!("%{one}"), SIZE);
    outer.see("this is one");
    assert!(home.list.sleep(one).unwrap());
    let pane = home.list.read().unwrap().into_iter().find(|pane| pane.number == one).unwrap();
    home.start(&server(), &pane, &["/bin/sh", "-c", "echo another; exec cat"]);
    outer.see("another");
}

/// Whoever put it to sleep from elsewhere wants it asleep, and this goes to the last one that isn't.
#[test]
fn a_window_that_somebody_else_puts_to_sleep_is_not_woken() {
    let home = Home::new("asleep");
    let panes = three(&home);
    let mut outer = home.attach("notes", SIZE);
    outer.see("this is three");
    for (pane, next) in [(panes[2], "this is two"), (panes[1], "this is one")] {
        assert!(home.list.sleep(pane).unwrap());
        outer.see(next);
        assert!(home.list.process(pane).unwrap().is_none(), "%{pane} is awake again");
    }
    assert!(home.list.sleep(panes[0]).unwrap());
    assert_eq!(outer.end(), Some(0));
    assert!(panes.iter().all(|pane| home.list.process(*pane).unwrap().is_none()));
}

/// The app and this, or two of these: the last to come has it, in its own size, and the other says so until its user wants it back.
#[test]
fn of_two_that_show_one_window_the_last_has_it_in_its_size() {
    let home = Home::new("two");
    let sizes = "trap 'stty size > size' WINCH; stty size > size; echo there; while :; do sleep 0.02; done";
    home.open("a", &["/bin/sh", "-c", sizes]);
    let mut large = home.attach("a", [120, 40]);
    large.see("there");
    home.wait_for("size", |size| size == "40 120\n");
    // With what a hand that knows tmux adds to it.
    let mut small = home.type_with(&["a", "-d", "-t", "a"], [40, 12], |command| command);
    small.see("there");
    home.wait_for("size", |size| size == "12 40\n");
    large.until("it's told so", |outer| outer.words().contains("open in another window, Enter brings it back"));
    // Nothing that it does without being asked takes it back.
    large.resize([100, 30]);
    large.say(b"\x1b[Iq\x1b[<0;3;3M");
    large.settle();
    home.wait_for("size", |size| size == "12 40\n");
    large.say(b"\r");
    home.wait_for("size", |size| size == "30 100\n");
    small.until("it's told so", |outer| outer.words().contains(TAKEN));
}

/// Somebody types in another one, in the app or in another terminal, and nobody asked for it here.
#[test]
fn the_end_of_a_window_takes_none_that_another_terminal_shows() {
    let home = Home::new("ended");
    let [one, two, three] = three(&home);
    let mut small = home.attach(&format!("%{one}"), [40, 12]);
    small.see("this is one");
    let mut large = home.attach(&format!("%{three}"), SIZE);
    large.see("this is three");
    home.list.kill(one).unwrap();
    small.see("this is two");
    home.list.kill(two).unwrap();
    assert_eq!(small.end(), Some(0));
    large.settle();
    assert_eq!(large.words(), "this is three");
}

/// Its user is at the other one, which has it: what comes after its end is for them to say there.
#[test]
fn a_window_that_another_terminal_took_leads_nowhere_when_it_ends() {
    let home = Home::new("taken");
    let [one, two, _] = three(&home);
    let mut small = home.attach(&format!("%{one}"), [40, 12]);
    small.see("this is one");
    let mut large = home.attach(&format!("%{one}"), SIZE);
    small.until("it's told so", |outer| outer.words().contains(TAKEN));
    // One with another shell is still that window, and still there.
    assert!(home.list.sleep(one).unwrap());
    let pane = home.list.read().unwrap().into_iter().find(|pane| pane.number == one).unwrap();
    home.start(&server(), &pane, &["/bin/sh", "-c", "echo another; exec cat"]);
    large.see("another");
    small.settle();
    large.settle();
    assert_eq!(large.words(), "another");
    assert!(small.words().contains(TAKEN), "{}", small.text());
    home.list.kill(one).unwrap();
    assert_eq!(small.end(), Some(0));
    assert!(small.words().contains("ended]"), "{}", small.text());
    assert!(!home.list.status(two).unwrap().unwrap().shown || !large.words().contains(TAKEN));
}

#[test]
fn sofya_alone_shows_the_last_window_or_a_first_one() {
    let home = Home::new("alone");
    let mut outer = home.type_with(&[], SIZE, |command| command);
    outer.until("a shell", |outer| outer.words().ends_with('$'));
    assert_eq!(home.list.read().unwrap().len(), 1);
    outer.say(b"\x02d");
    assert_eq!(outer.end(), Some(0));
    three(&home);
    // And so at the machine itself, with no ssh.
    let mut outer = home.type_with(&[], SIZE, |command| command.env_remove("SSH_CONNECTION"));
    outer.see("this is three");
    outer.say(b"\x02d");
    outer.end();
    let mut outer = home.type_with(&["new", "-s", "fresh"], SIZE, |command| command.env_remove("SSH_CONNECTION"));
    outer.until("a shell", |outer| outer.words().ends_with('$'));
    outer.say(b"\x02s");
    outer.see("fresh*");
}

#[test]
fn nothing_shows_in_a_window_of_sofya_or_with_nobody_to_see_it() {
    let home = Home::new("refused");
    let [one, ..] = three(&home);
    // An agent in a window has no terminal to type in.
    let line =
        format!("{} attach -t notes:2 < /dev/null > said 2>&1; echo $? >> said", env!("CARGO_BIN_EXE_sofya-cli"));
    home.open("agent", &["/bin/sh", "-c", &line]);
    let mut outer = home.attach(&format!("%{one}"), SIZE);
    outer.see("this is one");
    let said = home.wait_for("said", |said| said.ends_with("1\n"));
    assert!(said.contains("nobody typed it"), "{said}");
    // Nor does one that lost the variable that says where it is: the terminal says it.
    let lost = format!("env -u SOFYA_PANE {} attach -t notes:2; exec cat", env!("CARGO_BIN_EXE_sofya-cli"));
    let lost = home.open("lost", &["/bin/sh", "-c", &lost]);
    let mut inside = home.attach(&format!("%{lost}"), SIZE);
    inside.until("a word of why", |outer| outer.words().contains("there's no app here to show it"));
    // This window is asked to go there, and nothing is drawn inside of it.
    let own = |command: Command| {
        command.env_remove("SSH_CONNECTION").env("SOFYA_PANE", format!("%{one}")).env("SOFYA_LIST", &home.folder)
    };
    let mut inside = home.type_with(&["attach", "-t", "notes:2"], SIZE, own);
    assert_eq!(inside.end(), Some(1));
    assert!(!inside.log.windows(8).any(|some| some == b"\x1b[?1049h"));
}
