//! Whether a program says how it is by itself, and when it last printed something, for one that follows.

use std::time::{SystemTime, UNIX_EPOCH};

use sofya_wire::{DOING, PAST, Past, REPORTED};

use super::*;

/// As at the other end of an ssh: a shell that marks nothing, and an agent that takes back what it said as it leaves it.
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
    /// Whether it reports, and what it does, as soon as that is so.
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
    // One from before hears what it always did, and nothing else.
    match old.hear() {
        Reply::Details(details) => assert_eq!(details.activity, Activity::Working),
        other => panic!("{other:?}"),
    }
}

/// A key that was typed while it worked leaves its end in doubt for a moment: a shell may still run what that asked for.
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
    thread::sleep(Duration::from_millis(300)); // nothing more of that Enter is on its way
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
    /// What whoever comes now hears of what came before, and then of what goes on.
    fn past(&mut self) -> (Past, Activity) {
        let Reply::Past(past) = self.hear() else { panic!("it comes first") };
        loop {
            if let Reply::Reported { details, .. } = self.hear() {
                return (past, details.activity);
            }
        }
    }
}

/// As an app that starts while its agents are at work.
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

    // One from before this hears what it always did.
    let mut old = follow(&home, pane, DOING);
    assert!(matches!(old.hear(), Reply::Doing(_)));
}
