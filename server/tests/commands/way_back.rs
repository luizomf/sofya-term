//! An agent that reports the way back to its conversation itself (OSC 7577): what is offered after it, and what never
//! is, whoever asks for it.

use std::collections::HashSet;

use rustix::process::{Pid, Signal, kill_process};

use super::{
    conversations::{Place, letter},
    *,
};

const OPTIONS: &str = "pi -t read,grep --no-extensions --session ";

impl Place {
    /// Begins one by hand, and waits until the list has it.
    fn begin(&self, hand: &mut Talk) {
        hand.ask(&Request::Text("clear; pi\r".into()));
        self.see("pi is here");
        self.say(hand, "hello");
        self.until("it was never written down", |place| place.known().is_some());
    }

    fn say(&self, hand: &mut Talk, line: &str) {
        hand.ask(&Request::Text(format!("{line}\r")));
        self.see(&format!("answer to {line}"));
    }

    /// The agent in front. Its shell is the server's only child.
    fn front(&self) -> Pid {
        let server = self.home.list.process(self.pane).unwrap().unwrap();
        let shell = sofya_kernel::child(server).unwrap().unwrap();
        Pid::from_raw(sofya_kernel::foreground(shell).unwrap().try_into().unwrap()).unwrap()
    }

    fn line(&self) -> String {
        self.see("--session ");
        thread::sleep(Duration::from_millis(600)); // an Enter has to count
        let screen = self.screen();
        assert_eq!(screen.matches("--session").count(), 1, "{screen}");
        screen.trim_end().rsplit_once("% ").unwrap().1.to_owned()
    }

    fn has_no_line(&self) {
        self.see("%"); // the shell is there, and could have had one
        thread::sleep(Duration::from_millis(500));
        let screen = self.screen();
        assert!(!screen.contains("--session"), "{screen}");
    }
}

#[test]
fn it_is_one_enter_away_and_nothing_runs_before_that() {
    let place = Place::new("reported");
    place.begin(&mut place.go());
    assert_eq!(fs::read_to_string(place.home.folder.join("token")).unwrap(), "32\n");
    let kept = fs::read_to_string(place.home.list.place(place.pane).file).unwrap();
    assert!(kept.contains(r#""agent": "pi""#), "{kept}");
    place.sleep();
    drop(place.go());
    let line = place.line();
    assert!(line.starts_with(OPTIONS), "{line}");
    place.sleep();
    let mut hand = place.go();
    assert_eq!(place.line(), line, "however often somebody looks");
    assert_eq!(place.started().len(), 1, "nobody pressed Enter");
    let asleep = place.known();
    hand.ask(&Request::Key(enter()));
    place.see("pi is here");
    assert_eq!(format!("pi {}", place.started()[1]), line);
    place.say(&mut hand, "hello");
    // The list has the one from before all along, but of a process that is gone.
    place.until("it was forgotten", |place| place.has_another(asleep.as_ref()));
}

#[test]
fn whoever_quits_it_is_done_with_it_and_whoever_kills_it_is_not() {
    let place = Place::new("reported-end");
    let mut hand = place.go();
    place.begin(&mut hand);
    hand.ask(&Request::Text("quit\r".into()));
    place.until("it's still there", |place| place.known().is_none());
    place.begin(&mut hand);
    // It ends well, and says nothing of it. The machine may be going down, a program at a time.
    kill_process(place.front(), Signal::TERM).unwrap();
    thread::sleep(Duration::from_millis(500));
    assert!(place.known().is_some());
    place.sleep();
    let mut hand = place.go();
    assert!(place.line().starts_with(OPTIONS));
    hand.ask(&letter('x'));
    hand.ask(&Request::Text("\x15true\r".into()));
    place.until("they went on to something else", |place| place.known().is_none());
    // After a crash too, once somebody goes on in that shell.
    place.begin(&mut hand);
    hand.ask(&Request::Text("crash\r".into()));
    thread::sleep(Duration::from_millis(500));
    assert!(place.known().is_some());
    hand.ask(&Request::Text("true\r".into()));
    place.until("they went on after the crash", |place| place.known().is_none());
    place.sleep();
    drop(place.go());
    place.has_no_line();
}

/// Whatever prints there can try, such as the far end of an `ssh`.
#[test]
fn what_is_not_signed_here_and_now_by_the_one_in_front_changes_nothing() {
    let place = Place::new("reported-forged");
    let mut hand = place.go();
    place.begin(&mut hand);
    let known = place.known();
    for word in ["forged", "forged-end", "late", "before", "foreign", "foreign-end", "foreign-ahead"] {
        place.say(&mut hand, word);
        thread::sleep(Duration::from_millis(300));
        assert_eq!(place.known(), known, "{word}");
    }
    // That one didn't make the word of the true one come too late either.
    // The same from a file, with no agent there. It's signed here, and a moment ago.
    hand.ask(&Request::Text("quit\r".into()));
    place.until("it's still there", |place| place.known().is_none());
    hand.ask(&Request::Text("clear; echo hello | pi > recorded; cat recorded; echo so it is\r".into()));
    place.see("\nso it is");
    let recorded = fs::read_to_string(place.home.folder.join("recorded")).unwrap();
    assert!(recorded.contains("]7577;pid="), "{recorded}");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(place.known(), None, "whoever signed it is gone");
}

/// The folder is of the home that the server has, which is the one that its shell begins with.
#[test]
fn one_with_its_own_skills_and_no_others_comes_back_with_them() {
    let place = Place::new("reported-skills");
    let mut hand = place.go();
    place.begin(&mut hand);
    let before = place.known();
    place.say(&mut hand, "skills");
    place.until("it has them still", |place| place.has_another(before.as_ref()));
    place.sleep();
    let mut hand = place.go();
    let line = place.line();
    assert!(line.starts_with(&format!("pi -ns --skill {}/.pi/agent/skills --session ", place.home.folder.display())));
    hand.ask(&Request::Key(enter()));
    place.see("pi is here");
    assert_eq!(format!("pi {}", place.started()[1]), line);
}

#[test]
fn one_that_cannot_be_typed_as_it_is_leaves_none() {
    let place = Place::new("reported-unknown");
    for word in ["unknown", "other-skills", "another", "elsewhere"] {
        let mut hand = place.go();
        place.begin(&mut hand);
        place.say(&mut hand, word);
        // It isn't what it was before either.
        place.until(word, |place| place.known().is_none());
        place.sleep();
        drop(place.go());
        place.has_no_line();
    }
}

/// Whoever got the token far from here, as by an `ssh` that sends it along, cannot see which process is in front.
#[test]
fn whoever_tries_every_process_is_heard_no_more() {
    let place = Place::new("reported-guessed");
    let mut hand = place.go();
    place.begin(&mut hand);
    let known = place.known();
    place.say(&mut hand, "guess");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(place.known(), known);
}

/// An agent whose way back was refused still says that it's over, perhaps when it's no longer in front. That is no guess
/// at who is there, and it changes nothing anyway.
#[test]
fn one_that_only_says_that_it_is_over_is_never_too_many() {
    let place = Place::new("reported-over");
    let mut hand = place.go();
    hand.ask(&Request::Text("clear; pi\r".into()));
    place.see("pi is here");
    for _ in 0..20 {
        hand.ask(&Request::Text("foreign-end\r".into()));
    }
    place.say(&mut hand, "hello");
    place.until("it was heard no more", |place| place.known().is_some());
}

/// The shell is in front at its prompt, and what it left running behind has the token. A word about the shell would stay
/// through every command, since the shell never ends before its window does.
#[test]
fn nobody_speaks_for_the_shell() {
    let place = Place::new("reported-shell");
    let mut hand = place.go();
    hand.ask(&Request::Text("clear; SPEAKS_FOR=$$ pi > /dev/tty &\r".into()));
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        assert_eq!(place.known(), None);
        thread::sleep(Duration::from_millis(5));
    }
}

/// An agent that doesn't know of the token leaves it to whatever it runs, and that names the process in front.
#[test]
fn what_an_agent_that_tells_by_its_files_runs_cannot_speak_for_it() {
    let place = Place::new("reported-under");
    let mut hand = place.go();
    hand.ask(&Request::Text("clear; claude\r".into()));
    place.see("claude is here");
    place.say(&mut hand, "hello");
    place.until("it was never written down", |place| place.known().is_some());
    let known = place.known();
    hand.ask(&Request::Text("tool\r".into()));
    let end = Instant::now() + Duration::from_millis(1500);
    while Instant::now() < end {
        assert_eq!(place.known(), known);
        thread::sleep(Duration::from_millis(5));
    }
    place.see("answer to tool");
}

/// The window that it was in knows only the process that is gone.
#[test]
fn one_that_goes_on_in_another_window_is_not_offered() {
    let mut place = Place::new("reported-twice");
    place.begin(&mut place.go());
    let before = place.known();
    place.sleep();
    let mut hand = place.go();
    place.line();
    hand.ask(&Request::Key(enter()));
    place.see("pi is here");
    place.say(&mut hand, "hello");
    place.until("it has another process", |place| place.has_another(before.as_ref()));
    let pane = Pane { session: "b".into(), folder: Some(place.home.folder.clone()), ..Pane::default() };
    let pane = Pane { conversation: before, ..pane };
    place.pane = place.home.list.add(|_| Ok::<_, std::io::Error>(pane)).unwrap().number;
    drop(place.go());
    place.until("it still waits", |place| place.known().is_none());
    place.has_no_line();
}

/// Another start is another terminal.
#[test]
fn no_two_starts_have_the_same_token() {
    let place = Place::new("reported-token");
    let mut tokens = HashSet::new();
    for _ in 0..2 {
        let mut hand = place.go();
        hand.ask(&Request::Text("clear; echo \"$OSC7577_TOKEN\" | tee here\r".into()));
        place.until("it has none", |place| place.home.folder.join("here").metadata().is_ok_and(|here| here.len() > 0));
        tokens.insert(fs::read_to_string(place.home.folder.join("here")).unwrap());
        fs::remove_file(place.home.folder.join("here")).unwrap();
        place.sleep();
    }
    assert!(tokens.len() == 2 && tokens.iter().all(|token| token.trim().len() == 32));
}

/// Starts this, and goes back to it after its shell has ended too. None if there was nothing to go back to. The list is
/// written a moment after the server knows, so what `comes` is waited for, and only what doesn't is given a while.
fn comes_back(name: &str, command: &str, comes: bool) -> Option<String> {
    const ID: &str = "00000000-0000-7000-8000-";
    let place = Place::new(name);
    let agent = command.split(' ').next().unwrap();
    let mut hand = place.go();
    hand.ask(&Request::Text(format!("{command}\r")));
    place.see(&format!("{agent} is here"));
    place.say(&mut hand, "hello");
    if comes {
        place.until("it was never written down", |place| place.known().is_some());
    } else {
        thread::sleep(Duration::from_millis(300));
    }
    place.known()?;
    place.sleep();
    let mut hand = place.go();
    place.see(ID);
    thread::sleep(Duration::from_millis(600));
    let line = place.screen().trim_end().rsplit_once("% ").unwrap().1.to_owned();
    let asleep = place.known();
    hand.ask(&Request::Key(enter()));
    place.see(&format!("{agent} is here"));
    assert_eq!(format!("{agent} {}", place.started()[1]), line.replace('\'', ""));
    place.say(&mut hand, "hello");
    place.until("it was forgotten", |place| place.has_another(asleep.as_ref()));
    let (before, id) = line.split_at(line.find(ID).unwrap());
    assert_eq!(id.len(), 36, "{line}");
    Some(format!("{before}ID"))
}

#[test]
fn each_of_the_others_says_it_in_its_own_words() {
    for (name, command, line) in [
        ("crush", "crush", Some("crush --session ID")),
        ("crush-yolo", "crush --yolo", Some("crush --session ID")),
        ("crush-normal", "crush --normal", None),
        ("kimi", "kimi", Some("kimi -r session_ID")),
        ("copilot", "copilot", Some("copilot --resume=ID")),
        (
            "copilot-rules",
            "copilot '--deny-tool=shell(git push)'",
            Some("copilot '--deny-tool=shell(git push)' --resume=ID"),
        ),
        ("copilot-folder", "copilot --add-dir=/tmp", None),
        ("codex", "codex", Some("codex resume ID")),
        ("codex-daemon", "codex --no-daemon", Some("codex --no-daemon resume ID")),
    ] {
        assert_eq!(comes_back(name, command, line.is_some()).as_deref(), line, "{command}");
    }
}
