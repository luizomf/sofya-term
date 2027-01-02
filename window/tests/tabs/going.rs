//! Going to a pane never waits, even if its server hangs or somebody else has locked the list, and the visit is still
//! saved.

use std::{
    io::ErrorKind,
    sync::mpsc,
    time::{SystemTime, UNIX_EPOCH},
};

use rustix::process::{Pid, Signal, kill_process};
use sofya_wire::{Activity, Stop};

use super::{far::until, *};

/// Much longer than a busy machine takes, and shorter than anyone waits for a server.
const AT_ONCE: Duration = Duration::from_secs(2);

/// A server that hangs, until this is dropped.
pub struct Frozen(Pid);

impl Frozen {
    pub fn new(app: &App, pane: u32) -> Self {
        let server =
            app.list.process(pane).unwrap().and_then(|process| Pid::from_raw(process.try_into().unwrap())).unwrap();
        kill_process(server, Signal::STOP).unwrap();
        Self(server)
    }
}

impl Drop for Frozen {
    fn drop(&mut self) {
        let _ = kill_process(self.0, Signal::CONT); // it may be gone
    }
}

impl App {
    /// The longest time that the app didn't respond, during `time`.
    fn longest_wait(&mut self, time: Duration) -> Duration {
        let (file, began) = (self.folder.join("composing"), Instant::now());
        let mut longest = Duration::ZERO;
        while began.elapsed() < time {
            let _ = fs::remove_file(&file);
            let asked = Instant::now();
            self.say("composing");
            until("the app answers", || file.exists(), String::new);
            longest = longest.max(asked.elapsed());
        }
        longest
    }

    /// A session on its own, and another without a tab, whose pane is the second. Returns the name of the first.
    fn leave_a_garden(&mut self) -> String {
        let first = sofya_panes::name_after(Some(&self.folder));
        self.until("it opens", &[&first], 1);
        self.until_the_shell_answers();
        self.type_in("new -s garden");
        self.until("another session", &["garden"], 2);
        self.until_the_shell_answers();
        self.type_in("attach -t %1");
        self.until("back in the first", &[&first], 1);
        self.until_the_shell_answers();
        first
    }

    fn go_to_the_garden(&mut self) {
        self.call_panel();
        self.say("text garden");
        until("it goes there", || self.panes() == [2], || format!("{:?}", self.panes()));
    }
}

#[test]
fn a_server_that_lets_nobody_in_holds_nothing_and_shows_once_it_does() {
    let mut app = App::open("hangs");
    app.leave_a_garden();
    let frozen = Frozen::new(&app, 2);
    // As many connections as the system keeps waiting for it.
    let end = Instant::now() + PATIENCE;
    while let Ok(Some(_)) = app.list.knock(2) {
        assert!(Instant::now() < end, "it takes them all");
    }
    app.call_panel();
    app.say("text garden");
    let longest = app.longest_wait(Duration::from_secs(4));
    assert!(longest < AT_ONCE, "the app was held for {longest:?}");
    assert_eq!(app.panes(), [2]);
    assert_eq!(app.list.knock(2).unwrap_err().kind(), ErrorKind::WouldBlock);
    assert_eq!(app.list.process(2).unwrap(), Some(frozen.0.as_raw_nonzero().get().cast_unsigned()), "it's awake");

    app.open_tab();
    app.until_the_shell_answers();
    app.press("18 1", "command");
    app.until_panes("the others are as they were", &[2, 3]);
    drop(frozen);
    let garden = app.tabs();
    app.until("it's let in, by itself", &garden.iter().map(String::as_str).collect::<Vec<_>>(), 2);
    app.until_the_shell_answers();
}

#[test]
fn what_is_typed_in_a_window_that_hangs_waits_for_it() {
    let mut app = App::open("types");
    app.leave_a_garden();
    let frozen = Frozen::new(&app, 2);
    app.go_to_the_garden();
    let longest = app.longest_wait(AT_ONCE); // by then it says that nobody answers
    assert!(longest < AT_ONCE, "the app was held for {longest:?}");
    let typed = app.folder.join("typed");
    app.say(&format!("text : > {}", typed.display()));
    app.say("prefix 37 L"); // which is still for Sofya
    until("back in the first", || app.panes() == [1], || format!("{:?}", app.panes()));
    app.until_the_shell_answers();
    assert!(!typed.exists());
    drop(frozen);
    until("it's done there", || typed.exists(), String::new);
}

/// On a busy machine whoever has the list is slow, and a user is on the next pane before that ends.
#[test]
fn a_window_that_somebody_went_through_while_the_list_was_taken_was_visited_all_the_same() {
    let mut app = App::open("through");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.open_tab();
    app.until("a tab in front of it", &[&first, &format!("{first}-2")], 2);
    app.until_the_shell_answers();
    let (list, (take, taken), (free, freed)) = (app.list.clone(), mpsc::channel(), mpsc::channel::<()>());
    let holds = thread::spawn(move || {
        list.change(|_| {
            take.send(()).unwrap();
            let _ = freed.recv_timeout(PATIENCE);
        })
    });
    taken.recv().unwrap();
    let began = u64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis()).unwrap();
    app.press("18 1", "command");
    app.press("19 2", "command");
    app.longest_wait(Duration::from_millis(1)); // until it did both
    free.send(()).unwrap();
    holds.join().unwrap().unwrap();
    let visited = || {
        let panes = app.list.read().unwrap();
        [1, 2].map(|number| panes.iter().find(|pane| pane.number == number).unwrap().visited)
    };
    until("where they are now", || visited()[1] >= began, || format!("{:?}", visited()));
    let [through, now] = visited();
    assert!(began <= through && through < now, "{through}, and {now}, since {began}");
}

/// The second call has the same words as the first, so it has to wait, and by then the server hangs.
#[test]
fn a_call_knows_what_runs_in_a_window_without_asking_its_server() {
    let mut app = App::open("asks");
    let first = app.leave_a_garden();
    let log = app.begin_agent();
    app.say("text ask gone");
    app.go_to_the_garden();
    fs::write(log.with_extension("gone"), "").unwrap();
    until("it needs them", || app.called().len() == 1, || format!("{:?}", app.called()));
    // It also rings for the first question. After an answer, that would be the end of a turn, and may call for that.
    until("it rang", || app.list.status(1).unwrap().is_some_and(|status| status.rang), String::new);
    app.run(&["type", "-t", "%1", "--enter", "--no-wait", "--anyway", "ask now"]);
    // Its server tells all at once, so the app knows it too.
    let does = || app.list.details(1).unwrap().map(|details| details.activity);
    let asks = || matches!(does(), Some(Activity::Stopped(Stop::Blocked { .. })));
    until("and again", asks, || format!("{:?}", does()));
    let _frozen = Frozen::new(&app, 1);
    until("it calls again", || app.called().len() == 2, || format!("{:?}", app.called()));
    let call = format!("1|bash · {first}||Needs you: tea?");
    assert_eq!(app.called(), [&*call, &call]);
}
