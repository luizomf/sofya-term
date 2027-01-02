//! An app that takes long to make its window, as on a busy machine, while the server of its first shell waits for it.

use rustix::process::{Pid, Signal, kill_process};

use super::{far::until, *};

/// The server waits for a window for five seconds, if nobody stays connected.
const PAST_ITS_WAIT: Duration = Duration::from_millis(6500);

/// An app that waits before it makes its window, and the server of its first shell.
fn open(name: &str) -> (App, u32) {
    let app = App::open_with(name, |folder| fs::write(folder.join("slow"), "").unwrap());
    until("its server answers", || matches!(app.list.knock(1), Ok(Some(_))), || app.state(1));
    let server = app.list.process(1).unwrap().unwrap();
    (app, server)
}

impl App {
    fn go_on(&self) {
        assert!(self.tabs().is_empty() && self.runs(), "it has no window yet");
        fs::remove_file(self.folder.join("slow")).unwrap();
    }
}

#[test]
fn a_window_that_comes_late_finds_the_server_that_was_started_for_it() {
    let (mut app, server) = open("slow");
    thread::sleep(PAST_ITS_WAIT);
    app.go_on();
    app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
    app.until_the_shell_answers();
    assert_eq!(app.list.process(1).unwrap(), Some(server), "another one wouldn't have the environment of the first");
}

#[test]
fn a_shell_that_did_not_start_says_why_and_enter_tries_again() {
    let (mut app, server) = open("fails");
    app.hear_labels();
    let server = Pid::from_raw(server.try_into().unwrap()).unwrap();
    kill_process(server, Signal::STOP).unwrap();
    app.go_on();
    app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
    app.until_it_says("not answering"); // so it asked for its first frame
    fs::write(app.list.place(1).log, "sofya-server: no terminal is left\n").unwrap();
    kill_process(server, Signal::KILL).unwrap();
    app.until_it_says("its shell didn't start, and Enter here tries again: no terminal is left");
    app.say("down 36 enter");
    app.say("up 36 enter");
    app.until_the_shell_answers();
}

#[test]
fn a_server_goes_when_its_window_never_opened() {
    let mut app = App::open("windowless");
    app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
    app.until_the_shell_answers();
    fs::write(app.folder.join("windowless"), "").unwrap();
    app.press("45 n", "command");
    until("its server answers", || matches!(app.list.knock(2), Ok(Some(_))), || app.state(2));
    until("it's gone", || app.list.process(2).is_ok_and(|process| process.is_none()), || app.state(2));
    app.until_the_shell_answers();
    assert!(app.list.status(1).unwrap().is_some_and(|status| status.shown), "the other window goes on");
}
