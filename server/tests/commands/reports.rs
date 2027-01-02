//! What a follower hears: whether a program reports how it is, and when it last printed.

use std::time::{SystemTime, UNIX_EPOCH};

use sofya_wire::{Act, Button, DOING, PAST, Past, Pointer, REPORTED, TOUCHED};

use super::*;

/// As the other side of an ssh: a shell with no marks, and an agent that takes its reports back as it leaves.
const LEAVES: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
say 'state=working:app=agent'; echo began; read -r _
say 'state=done'; read -r _
say 'state=clear'; echo left; read -r _; sleep 60
"#;

fn follow(home: &Home, pane: u32, version: u32) -> Talk {
    let mut talk = home.talk(pane);
    talk.ask(&Request::Hello(version));
    talk.ask(&Request::Follow);
    talk
}

fn since_1970() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis().try_into().unwrap()
}

impl Talk {
    fn until_reported(&mut self, wanted: (bool, &Activity)) -> u64 {
        let end = Instant::now() + PATIENCE;
        loop {
            match self.hear() {
                Reply::Reported { details, reports, printed } if (reports, &details.activity) == wanted => {
                    return printed;
                }
                other => assert!(Instant::now() < end, "it never came to {wanted:?}: {other:?}"),
            }
        }
    }
}

#[test]
fn whoever_follows_hears_that_an_agent_left_though_nothing_says_what_goes_on() {
    let home = Home::new("agent-left");
    let pane = home.open(&["/bin/sh", "-c", LEAVES]);
    let (mut new, mut old) = (follow(&home, pane, REPORTED), follow(&home, pane, REPORTED - 1));
    new.until_reported((true, &Activity::Working));
    let enter = || drop(home.talk(pane).write(Typing { awaited: false, anyway: true, ..line_of("") }));
    enter();
    let done = Activity::Stopped(Stop::Done(String::new()));
    new.until_reported((true, &done));
    old.details("the end", |details| details.activity == done);
    enter();
    new.until_reported((false, &Activity::Working));
    match old.hear() {
        Reply::Details(details) => assert_eq!(details.activity, Activity::Working),
        other => panic!("{other:?}"),
    }
}

/// A key typed while it worked leaves the end in doubt for a moment, since a shell may still run what was asked.
#[test]
fn an_agent_that_dies_at_work_did_not_leave_before_it_ended() {
    let home = Home::new("agent-dies");
    let pane = home.open(&[]);
    let mut talk = follow(&home, pane, REPORTED);
    let script = r"printf '\033]7501;state=working:app=agent\a'; read -r _; echo $$ > process; exec sleep 60";
    fs::write(home.folder.join("agent"), script).unwrap();
    home.talk(pane).write(Typing { awaited: false, ..line_of("/bin/sh agent; (exit 137)") });
    talk.until_reported((true, &Activity::Working));
    home.talk(pane).write(Typing { awaited: false, anyway: true, ..line_of("") });
    let end = Instant::now() + PATIENCE;
    let process = || fs::read_to_string(home.folder.join("process")).ok()?.trim().parse().ok();
    let agent: i32 = loop {
        if let Some(agent) = process() {
            break agent;
        }
        assert!(Instant::now() < end, "it's not there");
        thread::sleep(Duration::from_millis(10));
    };
    thread::sleep(Duration::from_millis(300)); // until nothing of that Enter is on its way
    let agent = rustix::process::Pid::from_raw(agent).unwrap();
    rustix::process::kill_process(agent, rustix::process::Signal::KILL).unwrap();
    loop {
        match talk.hear() {
            Reply::Reported { details, reports: false, .. } => {
                assert_eq!(
                    details.activity,
                    Activity::Stopped(Stop::Ended(137)),
                    "before that it only seemed to leave"
                );
                break;
            }
            other => assert!(Instant::now() < end, "it never ended: {other:?}"),
        }
    }
}

/// Some agents say how they are only in the title of their window, in either screen. Anything that prints can set a
/// title, so the same titles say nothing when a program of another name sets them. And once the agent's own title says
/// nothing, what it said before doesn't stand.
#[test]
fn a_title_is_a_report_only_of_the_agent_that_speaks_so() {
    const TITLES: &str = r#"
say() { printf '\033]0;%-80s\a' "$1"; echo "$2"; read -r _; }
say '◇  Ready (work)' rests; printf '\033[?1049h'; say '✦  Working… (work)' works
say '✋  Action Required (work)' asks; say '✦  Thinking of something (work)' thinks; say '◇  Ready (work)' ended
printf '\033]0;\a'; echo blank; read -r _
say '✦  Working… (work)' again; say 'Gemini CLI (work)' silent; sleep 60
"#;
    let home = Home::new("titled");
    let program = |name: &str| {
        let path = home.folder.join(name);
        std::os::unix::fs::symlink("/bin/bash", &path).unwrap();
        path.into_os_string().into_string().unwrap()
    };
    let pane = home.open(&[&program("gemini"), "-c", TITLES]);
    let mut talk = follow(&home, pane, REPORTED);
    let enter = |pane: u32, shown: &str| {
        home.wait_to_see(pane, shown);
        drop(home.talk(pane).write(Typing { awaited: false, anyway: true, ..line_of("") }));
    };
    talk.until_reported((true, &Activity::Stopped(Stop::Idle)));
    enter(pane, "rests");
    talk.until_reported((true, &Activity::Working));
    enter(pane, "works");
    talk.until_reported((true, &Activity::Stopped(Stop::Blocked { kind: String::new(), why: String::new() })));
    enter(pane, "asks");
    talk.until_reported((true, &Activity::Working));
    thread::sleep(Duration::from_millis(400)); // long enough to be an answer
    enter(pane, "thinks");
    talk.until_reported((true, &Activity::Stopped(Stop::Done(String::new()))));
    enter(pane, "ended");
    home.wait_to_see(pane, "blank");
    thread::sleep(Duration::from_millis(100));
    let still_reports = loop {
        if let Reply::Reported { reports, .. } = follow(&home, pane, REPORTED).hear() {
            break reports;
        }
    };
    assert!(still_reports, "an empty title is what it leaves as it starts itself again");
    enter(pane, "blank");
    talk.until_reported((true, &Activity::Working));
    enter(pane, "again");
    talk.until_reported((false, &Activity::Working));

    let pane = home.open(&[&program("other"), "-c", TITLES]);
    enter(pane, "rests");
    enter(pane, "works");
    home.wait_to_see(pane, "asks");
    thread::sleep(Duration::from_millis(100));
    follow(&home, pane, REPORTED).until_reported((false, &Activity::Working));
}

/// Shells set one at each prompt, and so do agents that say how they are by OSC 7501. And an editor that an agent opens
/// does, while that one still waits behind it.
#[test]
fn a_plain_title_takes_back_no_report_but_that_of_the_title_before_it() {
    // Somebody's editor, which is no shell. With nothing between the last braces mawk reads nothing, and ends.
    const PLAIN: &str = r#"awk 'BEGIN { printf "\033]0;a plain title\007titled\n"; fflush() } { next }'"#;
    let home = Home::new("plain-title");
    let gemini = home.folder.join("gemini");
    std::os::unix::fs::symlink("/bin/bash", &gemini).unwrap();
    let says = format!(r"printf '\033]7501;state=working:app=agent\a'; read -r _; {PLAIN}; :");
    let titled = format!(r"set -m; printf '\033]0;%-80s\a' '✦  Working… (work)'; read -r _; {PLAIN}; :");
    // With `set -m`, what it opens is a job of its own and has the terminal.
    for command in [["/bin/sh", "-c", &says], [gemini.to_str().unwrap(), "-c", &titled]] {
        let pane = home.open(&command);
        follow(&home, pane, REPORTED).until_reported((true, &Activity::Working));
        home.talk(pane).write(Typing { awaited: false, anyway: true, ..line_of("") });
        home.wait_to_see(pane, "titled");
        thread::sleep(Duration::from_millis(100));
        let reports = loop {
            if let Reply::Reported { reports, .. } = follow(&home, pane, REPORTED).hear() {
                break reports;
            }
        };
        assert!(reports, "{command:?} still works");
    }
}

#[test]
fn when_something_was_last_printed_can_be_asked() {
    let home = Home::new("last-print");
    let before = since_1970();
    let pane = home.open(&["/bin/sh", "-c", "echo ready; read -r _; echo more; sleep 60"]);
    home.wait_to_see(pane, "ready");
    let first = home.list.printed(pane).unwrap().unwrap();
    assert!((before..=since_1970()).contains(&first), "{first}");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(home.list.printed(pane).unwrap(), Some(first), "to ask prints nothing");
    let before = since_1970();
    home.talk(pane).write(Typing { awaited: false, ..line_of("go") });
    home.wait_to_see(pane, "more");
    let last = home.list.printed(pane).unwrap().unwrap();
    assert!((before..=since_1970()).contains(&last), "{last}");
}

impl Talk {
    /// What a new client hears first: what came before it, and what goes on.
    fn past(&mut self) -> (Past, Activity) {
        let Reply::Past(past) = self.hear() else { panic!("it comes first") };
        loop {
            if let Reply::Reported { details, .. } = self.hear() {
                return (past, details.activity);
            }
        }
    }
}

/// Some agents say that they're idle at the end of each turn, and not that they're done. One that was told to stop has no
/// answer, and neither has a command of its own such as `/clear`, of which it only says that it's idle.
#[test]
fn an_agent_that_rests_after_its_work_has_answered_unless_a_key_stopped_it() {
    const RESTS: &str = r#"
say() { printf '\033]7501;state=%s:app=agent\a' "$1"; }
stty raw -echo; say idle
while key=$(dd bs=1 count=1 2>/dev/null); do
    case $key in
        w) say working; echo began >> log ;;
        r | "$(printf '\033')" | "$(printf '\003')") say idle ;;
    esac
done
"#;
    let home = Home::new("rests");
    fs::write(home.folder.join("agent"), RESTS).unwrap();
    let pane = home.open(&["/bin/sh", "agent"]);
    let (idle, done) = (Activity::Stopped(Stop::Idle), Activity::Stopped(Stop::Done(String::new())));
    let mut talk = follow(&home, pane, REPORTED);
    talk.until_reported((true, &idle));
    let mut window = home.talk(pane);
    window.attach(SIZE);
    let escape = Key { code: "Escape".into(), ..enter() };
    let control_c = Key { code: "KeyC".into(), ctrl: true, plain: Some('c'), text: Some("c".into()), ..enter() };
    for (key, wanted) in [(None, &done), (Some(escape), &idle), (None, &done), (Some(control_c), &idle)] {
        window.ask(&Request::Key(enter()));
        window.ask(&Request::Text("w".into()));
        talk.until_reported((true, &Activity::Working));
        thread::sleep(Duration::from_millis(400)); // work that is much shorter has no answer
        window.ask(&key.map_or_else(|| Request::Text("r".into()), Request::Key));
        talk.until_reported((true, wanted));
    }
}

/// An agent may go on by itself and be done again before anybody is told that it worked. Whoever follows hears the
/// same end once more, after another time: that is all that says that a turn passed.
#[test]
fn a_turn_too_short_to_be_told_leaves_the_same_end_since_another_time() {
    const SHORT: &str = r#"
say() { printf '\033]7501;state=%s:app=agent\a' "$1"; }
stty raw -echo; say done
while key=$(dd bs=1 count=1 2>/dev/null); do
    case $key in
        w) printf '\033]7501;state=working:app=agent\a\033]7501;state=done:app=agent\a' ;;
        d) say done; echo again ;;
    esac
done
"#;
    let home = Home::new("short");
    fs::write(home.folder.join("agent"), SHORT).unwrap();
    let pane = home.open(&["/bin/sh", "agent"]);
    let done = Activity::Stopped(Stop::Done(String::new()));
    let mut talk = follow(&home, pane, *VERSIONS.end());
    // The time that came last before the details, and whether anything else was said of how it is on the way.
    let until_done = |talk: &mut Talk| {
        let (end, mut since, mut others) = (Instant::now() + PATIENCE, None, vec![]);
        loop {
            match talk.hear() {
                Reply::Doing(doing) => since = Some(doing.since),
                Reply::Reported { details, .. } if details.activity == done => return (since, others),
                Reply::Reported { details, .. } => others.push(details.activity),
                other => assert!(Instant::now() < end, "it never said that it was done: {other:?}"),
            }
        }
    };
    let (first, _) = until_done(&mut talk);
    let mut window = home.talk(pane);
    window.attach(SIZE);
    thread::sleep(Duration::from_millis(5)); // or both ends could be of one millisecond
    window.ask(&Request::Text("w".into()));
    let (second, others) = until_done(&mut talk);
    assert_eq!(others, [], "the work was over before anybody could be told of it");
    assert!(second > first && first.is_some(), "{first:?} and then {second:?}");
    // Said again with no work before it, it's the same end: nothing more is told of it.
    window.ask(&Request::Text("d".into()));
    home.wait_to_see(pane, "again");
    thread::sleep(Duration::from_millis(300));
    let before = since_1970();
    window.ask(&Request::Text("w".into()));
    let (third, others) = until_done(&mut talk);
    assert!(third >= Some(before) && others.is_empty(), "{third:?} after {before}, and {others:?}");
}

/// As an app that starts while its agents work.
#[test]
fn whoever_comes_later_hears_whose_the_work_is_and_whether_a_window_showed_how_it_ended() {
    let home = Home::new("past");
    let pane = agent(&home);
    let done = Activity::Stopped(Stop::Done(String::new()));
    let until = |wanted: Past, activity: &Activity| {
        let end = Instant::now() + PATIENCE;
        loop {
            let (past, is) = follow(&home, pane, PAST).past();
            if (past, &is) == (wanted, activity) {
                return;
            }
            assert!(Instant::now() < end, "{past:?} and {is:?}, and not {wanted:?} and {activity:?}");
            thread::sleep(Duration::from_millis(20));
        }
    };
    until(Past { by_hand: false, seen: false }, &Activity::Stopped(Stop::Idle));
    home.talk(pane).write(Typing { awaited: false, ..line_of("one") });
    until(Past { by_hand: false, seen: false }, &done);

    let mut window = home.talk(pane);
    window.attach(SIZE);
    until(Past { by_hand: false, seen: true }, &done);
    window.ask(&Request::Text("two".into()));
    window.ask(&Request::Key(enter()));
    until(Past { by_hand: true, seen: true }, &done);
    drop(window);
    until(Past { by_hand: true, seen: true }, &done);
    home.talk(pane).write(Typing { awaited: false, ..line_of("ask") });
    let asks = Activity::Stopped(Stop::Blocked { kind: "permission".into(), why: "let me".into() });
    until(Past { by_hand: true, seen: false }, &asks);

    let mut old = follow(&home, pane, DOING);
    assert!(matches!(old.hear(), Reply::Doing(_)));
}

/// It asks the terminal for something, and for the focus and the mouse, and has a prompt.
const ASKS: &str = r"printf '\033[c\033[?1000h\033[?1004h\033]133;A\a$ '; exec sleep 60";

#[test]
fn whoever_follows_hears_whether_anybody_gave_the_shell_anything() {
    let press = Pointer { act: Act::Press(Button::Left), at: [5, 5], shift: false, ctrl: false, alt: false };
    for request in [
        Request::Key(enter()),
        Request::Text("a".into()),
        Request::Paste("a".into()),
        Request::Pointer(press),
        Request::Clear,
        Request::Type(Box::new(Typing { awaited: false, anyway: true, ..line_of("a") })),
    ] {
        let home = Home::new("touched");
        let pane = home.open(&["/bin/sh", "-c", ASKS]);
        home.wait_to_see(pane, "$");
        let mut window = home.talk(pane);
        window.attach(SIZE);
        window.ask(&Request::Focus(false));
        window.ask(&Request::Focus(true));
        window.ask(&Request::SelectAll);
        thread::sleep(Duration::from_millis(200)); // for the server to hear that, and the program its answers
        let mut follower = follow(&home, pane, TOUCHED);
        assert_eq!(follower.hear(), Reply::Touched(false), "before {request:?}");
        window.ask(&request);
        let end = Instant::now() + PATIENCE;
        while follower.hear() != Reply::Touched(true) {
            assert!(Instant::now() < end, "it never heard of {request:?}");
        }
        assert!(matches!(follow(&home, pane, TOUCHED - 1).hear(), Reply::Past(_)), "an older one isn't told");
    }
}
