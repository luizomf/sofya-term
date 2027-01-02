//! An agent that ended with its shell: the line that goes on with its conversation is at the prompt of the next shell,
//! only for somebody who goes there.

use rustix::process::{Pid, Signal, kill_process, test_kill_process};
use sofya_panes::Conversation;

use super::*;

const AGENTS: [(&str, &str); 8] = [
    ("claude", include_str!("claude.sh")),
    ("pi", include_str!("pi.sh")),
    ("qwen", include_str!("qwen.sh")),
    ("grok", include_str!("grok.sh")),
    ("crush", include_str!("pi.sh")),
    ("kimi", include_str!("pi.sh")),
    ("copilot", include_str!("pi.sh")),
    ("codex", include_str!("pi.sh")),
];

const TOLD: &str = "claude --dangerously-skip-permissions --effort high --resume ";

pub struct Place {
    pub home: Home,
    pub pane: u32,
    shell: &'static str,
}

impl Place {
    pub fn new(name: &str) -> Self {
        Self::with(name, "/bin/zsh", Pane::default())
    }

    fn with(name: &str, shell: &'static str, pane: Pane) -> Self {
        use std::os::unix::fs::PermissionsExt as _;
        let home = Home::new(&format!("talk-{name}"));
        fs::create_dir(home.folder.join("bin")).unwrap();
        for (name, script) in AGENTS {
            let file = home.folder.join("bin").join(name);
            let turn = sofya_kernel::alone();
            fs::write(&file, script).unwrap();
            drop(turn);
            fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
        }
        // Some systems set a `PATH` of their own in a login shell.
        let path = "PATH=$HOME/bin:$PATH\n";
        fs::write(home.folder.join(".bash_profile"), format!("{path}PS1='% '\nunset HISTFILE\n")).unwrap();
        fs::write(home.folder.join(".zprofile"), path).unwrap();
        fs::create_dir_all(home.folder.join(".config/fish")).unwrap();
        let fish = "function fish_prompt; echo -n '% '; end\nset -g fish_greeting\n";
        fs::write(home.folder.join(".config/fish/config.fish"), fish).unwrap();
        let pane = Pane { session: "a".into(), folder: Some(home.folder.clone()), ..pane };
        let pane = home.list.add(|_| Ok::<_, std::io::Error>(pane)).unwrap().number;
        Self { home, pane, shell }
    }

    fn wake(&self, size: Option<[u16; 2]>) {
        let folder = self.home.folder.display();
        let variables = [
            ("HOME", folder.to_string()),
            ("SHELL", self.shell.into()),
            ("PATH", format!("{folder}/bin:/usr/bin:/bin")),
            ("SOFYA_STATE_DIR", folder.to_string()),
        ];
        let environment = variables.map(|(name, value)| (name.into(), value.into()));
        let pane = self.home.list.read().unwrap().into_iter().find(|pane| pane.number == self.pane).unwrap();
        let how = Start { command: pane.runs(), environment: Some(&environment), size, from_afar: false };
        self.home.list.start_with(Path::new(env!("CARGO_BIN_EXE_sofya-server")), &pane, how).unwrap();
    }

    pub fn go(&self) -> Talk {
        if self.home.list.process(self.pane).unwrap().is_none() {
            self.wake(None);
        }
        let mut hand = self.home.talk(self.pane);
        hand.attach(SIZE);
        self.see("%");
        hand
    }

    pub fn see(&self, text: &str) {
        self.home.wait_to_see(self.pane, text);
    }

    pub fn screen(&self) -> String {
        self.home.talk(self.pane).capture(Part::Rows([None, None]))
    }

    pub fn sleep(&self) {
        assert!(self.home.list.sleep(self.pane).unwrap());
    }

    pub fn started(&self) -> Vec<String> {
        let started = fs::read_to_string(self.home.folder.join("started")).unwrap_or_default();
        started.lines().map(ToOwned::to_owned).collect()
    }

    pub fn known(&self) -> Option<Conversation> {
        self.home.list.conversation(self.pane)
    }

    pub fn until(&self, what: &str, done: impl Fn(&Self) -> bool) {
        let end = Instant::now() + PATIENCE;
        while !done(self) {
            assert!(Instant::now() < end, "{what}: {:?}\n{}", self.known(), self.screen());
            thread::sleep(Duration::from_millis(5));
        }
    }

    /// Whether the list has a conversation, and another than this one. It reads the list once: between two reads a
    /// conversation may go, and none would pass for another.
    pub fn has_another(&self, before: Option<&Conversation>) -> bool {
        self.known().is_some_and(|known| Some(&known) != before)
    }

    /// Begins a conversation by hand, and waits until the list has it.
    fn converse(&self, hand: &mut Talk, line: &str) {
        hand.ask(&Request::Text(format!("{line}\r")));
        self.see("claude is here");
        hand.ask(&Request::Text("hello\r".into()));
        self.see("answer to hello");
        self.until("it was never written down", |place| place.known().is_some());
    }

    /// Whether the server still has the conversation once it has looked at the agent that goes on with it. After an
    /// Enter on the line the list has it all along, so only time tells that the server has looked, and has written down
    /// what it found.
    pub fn goes_on(&self) -> bool {
        thread::sleep(Duration::from_secs(1));
        self.known().is_some()
    }

    /// Has the agent begin another conversation, and waits for the list to have that one: then the server has seen the
    /// agent, which the conversation from before doesn't tell.
    fn begin_another(&self, hand: &mut Talk) {
        let before = self.known();
        hand.ask(&Request::Text("/clear\r".into()));
        hand.ask(&Request::Text("more\r".into()));
        self.until("it has the one from before", |place| place.has_another(before.as_ref()));
    }

    fn agent(&self) -> Pid {
        let files = fs::read_dir(self.home.folder.join(".claude/sessions")).unwrap().flatten();
        let mut processes = files.filter_map(|file| Pid::from_raw(file.path().file_stem()?.to_str()?.parse().ok()?));
        processes.find(|process| test_kill_process(*process).is_ok()).unwrap()
    }

    fn offered(&self) -> String {
        self.see("--resume ");
        thread::sleep(Duration::from_millis(600)); // a second one may come, and an Enter has to count
        let screen = self.screen();
        assert_eq!(screen.matches("--resume").count(), 1, "{screen}");
        let line = screen.lines().rfind(|line| line.contains("--resume")).unwrap();
        line.trim_start_matches("% ").trim_end().to_owned()
    }

    fn has_no_offer(&self) {
        thread::sleep(Duration::from_millis(500));
        let screen = self.screen();
        assert!(!screen.contains("--resume"), "{screen}");
    }
}

pub fn letter(letter: char) -> Request {
    let code = format!("Key{}", letter.to_ascii_uppercase());
    Request::Key(Key { code, plain: Some(letter), text: Some(letter.into()), ..enter() })
}

const TYPED: &str = "claude --dangerously-skip-permissions --effort high";

#[test]
fn it_is_one_enter_away_after_a_sleep_and_nothing_runs_before_that() {
    let place = Place::new("back");
    place.converse(&mut place.go(), TYPED);
    place.sleep();
    // It stays, however often somebody looks and leaves.
    for _ in 0..2 {
        drop(place.go());
        assert!(place.offered().starts_with(TOLD));
        place.sleep();
    }
    assert_eq!(place.started().len(), 1, "nobody pressed Enter");
    let mut hand = place.go();
    let line = place.offered();
    hand.ask(&Request::Key(enter()));
    place.see("claude is here");
    let started = place.started();
    assert_eq!(format!("claude {}", started[1]), line);
    // The same conversation, though nobody said anything since, and even if it never got an answer.
    let id = line.rsplit(' ').next().unwrap();
    fs::write(place.home.folder.join(format!(".claude/projects/here/{id}.jsonl")), "{}\n").unwrap();
    assert!(place.goes_on(), "it was forgotten");
    place.sleep();
    drop(place.go());
    assert_eq!(place.offered(), line);
    place.sleep();
    let mut hand = place.go();
    place.offered();
    hand.ask(&Request::Key(enter()));
    place.see("claude is here");
    assert!(place.goes_on(), "it was forgotten the second time");
}

#[test]
fn it_waits_for_an_agent_that_takes_a_moment_to_leave() {
    let place = Place::new("leaves");
    place.converse(&mut place.go(), "claude");
    let busy = place.home.folder.join("busy");
    fs::write(&busy, "").unwrap();
    place.sleep();
    drop(place.go());
    place.has_no_offer();
    fs::remove_file(busy).unwrap();
    assert!(place.offered().starts_with("claude --resume "));
}

#[test]
fn it_is_there_after_a_crash_and_after_a_mac_that_ends_one_program_after_another() {
    let place = Place::new("crash");
    let server = |place: &Place| {
        Pid::from_raw(place.home.list.process(place.pane).unwrap().unwrap().try_into().unwrap()).unwrap()
    };
    place.converse(&mut place.go(), "claude");
    for pause in [None, Some(0), Some(50), Some(500), Some(4000)] {
        if let Some(pause) = pause {
            kill_process(place.agent(), Signal::TERM).unwrap();
            thread::sleep(Duration::from_millis(pause));
        }
        kill_process(server(&place), if pause.is_some() { Signal::TERM } else { Signal::KILL }).unwrap();
        place.until("it's still there", |place| place.home.list.process(place.pane).unwrap().is_none());
        let mut hand = place.go();
        assert!(place.offered().starts_with("claude --resume "), "{pause:?}");
        hand.ask(&Request::Key(enter()));
        place.see("claude is here");
        place.begin_another(&mut hand);
    }
}

/// The agent takes a moment to be there, and until then nothing but the list says that somebody has a conversation.
#[test]
fn it_is_there_if_the_server_ends_before_the_agent_that_goes_on_with_it_is_seen() {
    let place = Place::new("enter");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    for signal in [Signal::KILL, Signal::TERM] {
        let mut hand = place.go();
        assert!(place.offered().starts_with("claude --resume "));
        hand.ask(&Request::Key(enter()));
        place.see("claude is here");
        let server = place.home.list.process(place.pane).unwrap().unwrap();
        kill_process(Pid::from_raw(server.try_into().unwrap()).unwrap(), signal).unwrap();
        place.until("it's still there", |place| place.home.list.process(place.pane).unwrap().is_none());
        assert!(place.known().is_some(), "{signal:?}");
    }
    drop(place.go());
    assert!(place.offered().starts_with("claude --resume "));
}

/// What the line ran left well before any agent was seen, as one does that is quit at once. That's over, as it is
/// when an agent that was seen is quit, and the next shell has no line.
#[test]
fn what_the_line_ran_is_over_if_it_ends_well_before_an_agent_is_seen() {
    let place = Place::new("left");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    let mut hand = place.go();
    assert!(place.offered().starts_with("claude --resume "));
    let turn = sofya_kernel::alone();
    fs::write(place.home.folder.join("bin/claude"), "#!/bin/sh\necho left well\n").unwrap();
    drop(turn);
    hand.ask(&Request::Key(enter()));
    place.see("\nleft well");
    place.until("it's still there", |place| place.known().is_none());
    place.sleep();
    drop(place.go());
    place.has_no_offer();
}

/// The line went on with nothing, as when its program is gone. It isn't forgotten for that, but the next line is
/// another thing.
#[test]
fn whoever_sends_another_line_before_an_agent_is_there_is_done_with_it() {
    let place = Place::new("other");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    let mut hand = place.go();
    place.offered();
    fs::remove_file(place.home.folder.join("bin/claude")).unwrap();
    hand.ask(&Request::Key(enter()));
    place.see("not found");
    assert!(place.known().is_some(), "nobody sent another line");
    hand.ask(&Request::Text("true\r".into()));
    place.until("it's still there", |place| place.known().is_none());
}

#[test]
fn whoever_quits_is_done_with_it() {
    let place = Place::new("quit");
    let mut hand = place.go();
    // At once, and not with the next look: a tab that is closed right then would leave a window behind. A busy machine
    // may be late, but not each time.
    let is_fast = (0..5).any(|_| {
        place.converse(&mut hand, "clear; claude");
        hand.ask(&Request::Text("quit\r".into()));
        let quit = Instant::now();
        place.until("it's still there", |place| place.known().is_none());
        quit.elapsed() < Duration::from_millis(500)
    });
    assert!(is_fast);
    place.sleep();
    drop(place.go());
    place.has_no_offer();
}

#[test]
fn another_one_takes_its_place_and_an_empty_one_is_none() {
    let place = Place::new("clear");
    let mut hand = place.go();
    place.converse(&mut hand, "claude");
    let first = place.known().unwrap();
    hand.ask(&Request::Text("/clear\r".into()));
    place.until("the first is still there", |place| place.known().is_none());
    hand.ask(&Request::Text("more\r".into()));
    place.until("the second is not there", |place| place.known().is_some());
    let second = place.known().unwrap();
    assert_ne!(first, second);
    hand.ask(&Request::Text("quit\r".into()));
    place.until("the second is still there", |place| place.known().is_none());
    hand.ask(&Request::Text("clear; claude --model 'any[1m]' --settings '{\"key\":\"secret\"}' tell me\r".into()));
    place.see("claude is here");
    hand.ask(&Request::Text("hello\r".into()));
    place.until("the third is not there", |place| place.known().is_some());
    let kept = fs::read_to_string(place.home.list.place(place.pane).file).unwrap();
    assert!(!kept.contains("secret") && !kept.contains("tell"), "{kept}");
    place.sleep();
    drop(place.go());
    assert!(place.offered().starts_with("claude --model 'any[1m]' --resume "));
}

#[test]
fn what_a_command_types_there_is_not_held_nor_mixed_with_it() {
    let place = Place::new("type");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    let _hand = place.go();
    let line = place.offered();
    let began = Instant::now();
    assert_eq!(place.home.talk(place.pane).give("print only > there"), Stop::Ended(0));
    assert!(began.elapsed() < Duration::from_secs(5), "it was held");
    assert_eq!(fs::read_to_string(place.home.folder.join("there")).unwrap(), "only\n");
    place.sleep();
    let _hand = place.go();
    assert_eq!(place.offered(), line, "it's still what somebody was at there");
    let press = Typing { steps: vec![Step::Key(enter())], patience: None, anyway: true, awaited: false };
    assert!(matches!(place.home.talk(place.pane).write(press), Reply::Typed(_)));
    thread::sleep(Duration::from_millis(300));
    assert_eq!(place.started().len(), 1);
}

#[test]
fn a_window_that_a_command_wakes_has_only_what_the_command_types() {
    let place = Place::new("agent");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    place.wake(Some([80, 24]));
    place.see("%");
    place.has_no_offer();
    assert_eq!(place.home.talk(place.pane).give("print only > there"), Stop::Ended(0));
    let mut hand = place.go();
    place.has_no_offer();
    hand.ask(&Request::Text("print by-hand\r".into()));
    place.see("\nby-hand");
    place.sleep();
    drop(place.go());
    place.offered();
}

#[test]
fn whoever_types_something_else_types_only_that() {
    let place = Place::new("else");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    let mut hand = place.go();
    place.offered();
    for key in "pwd".chars() {
        hand.ask(&letter(key));
    }
    place.until("it's still there", |place| place.screen().trim_end().ends_with("% pwd"));
    assert!(place.known().is_some(), "nothing was sent yet");
    hand.ask(&Request::Key(enter()));
    place.until("they went on to something else", |place| place.known().is_none());
    // A paste too. And a space adds to the line.
    place.converse(&mut hand, "clear; claude");
    place.sleep();
    let mut hand = place.go();
    let line = place.offered();
    hand.ask(&Request::Paste("pwd".into()));
    place.until("it's still there", |place| place.screen().trim_end().ends_with("% pwd"));
    place.sleep();
    let mut hand = place.go();
    place.offered();
    hand.ask(&Request::Text(" --model opus".into()));
    place.see(&format!("{line} --model opus"));
    // It's now a draft like any other.
    let held = Typing { patience: Some(100), ..line_of("print no > there") };
    assert!(matches!(place.home.talk(place.pane).write(held), Reply::Held));
}

#[test]
fn whoever_taps_enter_while_the_shell_opens_runs_nothing() {
    let place = Place::new("taps");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    let slow = "PS1='%% '\nunset HISTFILE\nzmodload zsh/zselect\n\
                late() { while [[ ! -e go ]] zselect -t 5 }\nprecmd_functions+=(late)\n";
    fs::write(place.home.folder.join(".zshrc"), slow).unwrap();
    place.wake(None);
    let mut hand = place.home.talk(place.pane);
    hand.attach(SIZE);
    // The answer to another client tells that the server has done what came before it.
    let mut other = place.home.talk(place.pane);
    let mut tap = || {
        hand.ask(&Request::Key(enter()));
        thread::sleep(Duration::from_millis(50));
        other.capture(Part::Rows([None, None]));
    };
    (0..3).for_each(|_| tap());
    let mut last = Instant::now();
    fs::write(place.home.folder.join("go"), "").unwrap();
    place.see("--resume");
    for _ in 0..8 {
        let before = Instant::now();
        tap();
        // On a machine this slow it's an Enter like any other. `Talk::is_too_soon` has a test without a clock.
        if last.elapsed() >= Duration::from_millis(400) {
            return;
        }
        last = before;
    }
    place.offered();
    assert_eq!(place.started().len(), 1);
    tap();
    place.until("one that is for it does nothing", |place| place.started().len() == 2);
}

#[test]
fn a_paste_takes_the_place_of_the_line_however_it_begins() {
    let place = Place::new("paste");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    for text in [" print pasted", "\nprint pasted", "print pasted"] {
        let mut hand = place.go();
        place.offered();
        hand.ask(&Request::Paste(text.into()));
        place.see("print pasted");
        place.has_no_offer();
        place.sleep();
    }
}

#[test]
fn whoever_lets_go_of_the_line_is_done_with_it() {
    let place = Place::new("let-go");
    for key in ['c', 'u'] {
        place.converse(&mut place.go(), "clear; claude");
        place.sleep();
        let mut hand = place.go();
        place.offered();
        let Request::Key(held) = letter(key) else { panic!() };
        hand.ask(&Request::Key(Key { ctrl: true, text: None, ..held }));
        place.until("it's still there", |place| place.known().is_none());
        place.sleep();
        drop(place.go());
        place.has_no_offer();
    }
}

#[test]
fn whoever_types_before_the_prompt_has_no_line_in_the_way() {
    let place = Place::new("early");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    fs::write(place.home.folder.join(".zprofile"), "sleep 0.5\n").unwrap();
    place.wake(None);
    let mut hand = place.home.talk(place.pane);
    hand.attach(SIZE);
    hand.ask(&Request::Text("pwd".into()));
    place.see("% pwd");
    place.has_no_offer();
    // They never saw the line, so sending another one doesn't drop it.
    hand.ask(&Request::Key(enter()));
    place.see(&place.home.folder.display().to_string());
    place.sleep();
    // Except for an Enter, which may be the second of somebody who woke it with the first.
    place.wake(None);
    let mut hand = place.home.talk(place.pane);
    hand.attach(SIZE);
    for _ in 0..3 {
        hand.ask(&Request::Key(enter()));
        thread::sleep(Duration::from_millis(100));
    }
    place.offered();
    assert_eq!(place.started().len(), 1);
}

/// What is typed before the shell reads is shown by the terminal, and then again by the shell.
#[test]
fn it_is_there_once_however_long_the_shell_takes_to_read() {
    let place = Place::new("slow");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    let slow =
        "PS1=$'\\n%% '\nunset HISTFILE\nzmodload zsh/zselect\nlate() { zselect -t 70 }\nprecmd_functions+=(late)\n";
    fs::write(place.home.folder.join(".zshrc"), slow).unwrap();
    place.wake(None);
    let mut hand = place.home.talk(place.pane);
    hand.attach(SIZE);
    hand.ask(&Request::Key(enter()));
    place.offered();
}

/// On a busy machine it may have read an Enter from before its prompt, and take a while until it shows that.
#[test]
fn it_is_there_once_though_the_shell_takes_long_over_an_early_enter() {
    let place = Place::new("late-enter");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    let slow = "PS1=$'\\n%% '\nunset HISTFILE\nzmodload zsh/zselect\nlate() { zselect -t 30 }\nprecmd_functions+=(late)\n\
                accept-line() { zselect -t 20; zle .accept-line }\nzle -N accept-line\n";
    fs::write(place.home.folder.join(".zshrc"), slow).unwrap();
    place.wake(None);
    let mut hand = place.home.talk(place.pane);
    hand.attach(SIZE);
    hand.ask(&Request::Key(enter()));
    place.offered();
}

#[test]
fn one_that_is_stopped_is_still_there() {
    let place = Place::new("stopped");
    let mut hand = place.go();
    place.converse(&mut hand, "claude");
    hand.ask(&Request::Text("\x1a".into()));
    hand.ask(&Request::Text("clear; true\r".into()));
    thread::sleep(Duration::from_millis(300));
    place.sleep();
    drop(place.go());
    place.offered();
}

#[test]
fn a_bash_has_it_though_it_marks_nothing() {
    has_it("bash", "/bin/bash");
}

/// Nothing tells when it has read that Enter.
#[test]
fn a_bash_has_it_after_an_early_enter_too() {
    let place = Place::with("bash-early", "/bin/bash", Pane::default());
    place.converse(&mut place.go(), "claude");
    place.sleep();
    place.wake(None);
    let mut hand = place.home.talk(place.pane);
    hand.attach(SIZE);
    hand.ask(&Request::Key(enter()));
    place.see("--resume ");
}

#[test]
fn a_fish_has_it() {
    if Path::new("/usr/bin/fish").exists() {
        has_it("fish", "/usr/bin/fish"); // where the tests for Linux run
    }
}

fn has_it(name: &str, shell: &'static str) {
    let place = Place::with(name, shell, Pane::default());
    let mut hand = place.go();
    place.converse(&mut hand, "claude");
    kill_process(place.agent(), Signal::TERM).unwrap();
    thread::sleep(Duration::from_millis(500));
    place.sleep();
    let mut hand = place.go();
    place.offered();
    hand.ask(&Request::Key(enter()));
    place.see("claude is here");
    assert!(place.goes_on(), "it was forgotten");
    hand.ask(&Request::Text("quit\r".into()));
    place.until("they quit a while ago", |place| place.known().is_none());
}

#[test]
fn one_that_goes_on_elsewhere_or_with_the_model_of_another_is_not_offered() {
    let place = Place::new("elsewhere");
    place.converse(&mut place.go(), "claude");
    place.sleep();
    let mut hand = place.go();
    let line = place.offered();
    hand.ask(&Request::Key(enter()));
    place.see("claude is here");
    assert!(place.goes_on(), "it was forgotten");
    let pane = Pane { session: "b".into(), conversation: place.known(), ..Pane::default() };
    let other = Place { pane: place.home.list.add(|_| Ok::<_, std::io::Error>(pane)).unwrap().number, ..place };
    drop(other.go());
    other.has_no_offer();
    let hers = Place { pane: other.pane - 1, ..other };
    hers.sleep();
    let id = line.rsplit(' ').next().unwrap();
    let file = hers.home.folder.join(format!(".claude/projects/here/{id}.jsonl"));
    fs::remove_file(file).unwrap();
    drop(hers.go());
    hers.has_no_offer();
    hers.sleep();

    let place = Place::new("model");
    place.converse(&mut place.go(), "STANDS_FOR=other claude");
    place.sleep();
    drop(place.go());
    place.has_no_offer();
}

/// What `sofya -e claude` opened runs again when it wakes, and would begin a new conversation.
#[test]
fn a_command_that_runs_again_gives_way_to_it() {
    let command = vec!["claude".into(), "--effort".into(), "high".into()];
    let place = Place::with("again", "/bin/zsh", Pane { command, rerun: true, ..Pane::default() });
    place.wake(None);
    let mut hand = place.home.talk(place.pane);
    hand.attach(SIZE);
    place.see("claude is here");
    hand.ask(&Request::Text("hello\r".into()));
    place.until("it was never written down", |place| place.known().is_some());
    place.sleep();
    drop(place.go());
    assert!(place.offered().starts_with("claude --effort high --resume "));
    assert_eq!(place.started().len(), 1);
}

#[test]
fn a_plain_window_that_has_one_stays_when_its_tab_is_closed() {
    let pane = Pane { automatic: Some("a".into()), ..Pane::default() };
    let place = Place::with("closed", "/bin/zsh", pane);
    let mut hand = place.go();
    place.converse(&mut hand, "claude");
    place.sleep();
    assert!(!place.home.list.close_plain(place.pane).unwrap() && place.home.list.has(place.pane).unwrap());
    let mut hand = place.go();
    place.offered();
    hand.ask(&letter('x'));
    hand.ask(&Request::Text("\x15true\r".into()));
    place.until("they went on to something else", |place| place.known().is_none());
    place.sleep();
    assert!(place.home.list.close_plain(place.pane).unwrap(), "there's nothing to lose by now");
}

/// Begins a conversation by hand with this agent, and waits for the answer.
fn talk_with(agent: &str, name: &str, options: &str) -> (Place, Talk) {
    let place = Place::new(name);
    let mut hand = place.go();
    hand.ask(&Request::Text(format!("{agent} {options}\r")));
    place.see(&format!("{agent} is here"));
    thread::sleep(Duration::from_millis(600));
    assert_eq!(place.known(), None, "nobody has said anything");
    hand.ask(&Request::Text("hello\r".into()));
    place.see("answer to hello");
    (place, hand)
}

#[test]
fn qwen_comes_back_to_what_is_open_there() {
    let (place, mut hand) = talk_with("qwen", "qwen", "--approval-mode plan");
    place.until("it was never written down", |place| place.known().is_some());
    let first = place.known();
    hand.ask(&Request::Text("/clear\r".into()));
    place.until("the first is still there", |place| place.known().is_none());
    hand.ask(&Request::Text("more\r".into()));
    place.until("the second is not there", |place| place.known().is_some());
    assert_ne!(place.known(), first);
    let kept = fs::read_to_string(place.home.list.place(place.pane).file).unwrap();
    assert!(kept.contains("qwen-code") && !kept.contains("secret"), "{kept}");
    place.sleep();
    let mut hand = place.go();
    let line = place.offered();
    assert!(line.starts_with("qwen --approval-mode plan --resume "), "{line}");
    hand.ask(&Request::Key(enter()));
    place.see("qwen is here");
    assert_eq!(format!("qwen {}", place.started()[1]), line);
    assert!(place.goes_on(), "it was forgotten");
    hand.ask(&Request::Text("quit\r".into()));
    place.until("they quit", |place| place.known().is_none());
}

/// It looks for a conversation in the folder where it starts, and the next shell begins in that of this one.
#[test]
fn qwen_is_not_offered_from_a_folder_where_it_would_not_find_it() {
    let (place, mut hand) = talk_with("qwen", "qwen-folder", "");
    place.until("it was never written down", |place| place.known().is_some());
    hand.ask(&Request::Text("/cd bin\r".into()));
    place.until("it's offered from here", |place| place.known().is_none());
    hand.ask(&Request::Text("/cd ..\r".into()));
    place.until("it's back here", |place| place.known().is_some());
    hand.ask(&Request::Text("/cd bin\r".into()));
    place.until("it's offered from here", |place| place.known().is_none());
    place.sleep();
    assert_eq!(place.known(), None);
    drop(place.go());
    place.has_no_offer();
}

#[test]
fn qwen_is_not_offered_without_what_may_have_held_it_back() {
    let (place, mut hand) = talk_with("qwen", "qwen-limits", "--exclude-tools shell");
    thread::sleep(Duration::from_millis(600));
    assert_eq!(place.known(), None);
    hand.ask(&Request::Text("quit\r".into()));
    hand.ask(&Request::Text("clear; qwen --bare\r".into()));
    place.see("qwen is here");
    hand.ask(&Request::Text("hello\r".into()));
    place.until("it was never written down", |place| place.known().is_some());
    hand.ask(&Request::Text("quit\r".into()));
    place.until("they quit", |place| place.known().is_none());
    hand.ask(&Request::Text("clear; qwen --bare --exclude-tools shell\r".into()));
    place.see("qwen is here");
    hand.ask(&Request::Text("hello\r".into()));
    place.see("answer to hello");
    place.sleep();
    assert_eq!(place.known(), None);
    drop(place.go());
    place.has_no_offer();
}

/// A Grok has each conversation that was opened in it on its list until it ends.
#[test]
fn grok_comes_back_to_the_one_where_something_was_said_last() {
    let (place, mut hand) = talk_with("grok", "grok", "--permission-mode plan --tools read_file,grep");
    place.until("it was never written down", |place| place.known().is_some());
    let first = place.known();
    hand.ask(&Request::Text("/new\r".into()));
    place.until("the first is still there", |place| place.known().is_none());
    hand.ask(&Request::Text("more\r".into()));
    place.until("the second is not there", |place| place.known().is_some());
    assert_ne!(place.known(), first);
    hand.ask(&Request::Text("/resume 0\r".into()));
    hand.ask(&Request::Text("again\r".into()));
    place.until("the first is not there again", |place| place.known() == first);
    place.sleep();
    let mut hand = place.go();
    let line = place.offered();
    assert!(line.starts_with("grok --permission-mode plan --tools read_file,grep --resume "), "{line}");
    hand.ask(&Request::Key(enter()));
    place.see("grok is here");
    assert_eq!(format!("grok {}", place.started()[1]), line);
    assert!(place.goes_on(), "it was forgotten");
    hand.ask(&Request::Text("quit\r".into()));
    place.until("they quit", |place| place.known().is_none());
}

#[test]
fn grok_is_not_offered_without_what_may_have_held_it_back() {
    let (place, mut hand) = talk_with("grok", "grok-limits", "--no-plan");
    place.until("it was never written down", |place| place.known().is_some());
    hand.ask(&Request::Text("quit\r".into()));
    place.until("they quit", |place| place.known().is_none());
    hand.ask(&Request::Text("clear; grok --no-plan --deny Bash\r".into()));
    place.see("grok is here");
    hand.ask(&Request::Text("hello\r".into()));
    place.see("answer to hello");
    place.sleep();
    assert_eq!(place.known(), None);
    drop(place.go());
    place.has_no_offer();
}
