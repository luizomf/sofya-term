//! Ending windows from the panel. Whatever runs is ended only after its user was asked about it, even if it began
//! after the panel last showed that window. And what was ended comes back as it was until they leave the panel.

use rustix::process::{Pid, Signal, kill_process};

use super::{come::begin, far::until, *};

const NOTHING_LOST: Duration = Duration::from_millis(700);

impl App {
    /// An app with a tab, and a session `garden` with windows that sleep, whose numbers start at 2.
    fn with_garden(name: &str, windows: u32) -> (Self, String) {
        let app = Self::open(name);
        let first = sofya_panes::name_after(Some(&app.folder));
        app.until("it opens", &[&first], 1);
        app.run(&["new", "-d", "-s", "garden"]);
        for _ in 1..windows {
            app.run(&["new-window", "-d", "-t", "garden"]);
        }
        app.until_list("those that sleep", &(1..=windows + 1).collect::<Vec<_>>());
        (app, first)
    }

    /// Runs something in a pane from outside of the app, waking it if it sleeps, and returns the process.
    fn begin_in(&self, pane: u32) -> u32 {
        let busy = self.folder.join(format!("busy-{pane}"));
        let _ = fs::remove_file(&busy); // from the last time
        let line = format!("sh -c 'echo $$ > {0}.new; mv {0}.new {0}; sleep 1000; :'", busy.display());
        self.run(&["send-keys", "-t", &format!("%{pane}"), &line, "Enter"]);
        until("it runs", || busy.exists(), String::new);
        fs::read_to_string(busy).unwrap().trim().parse().unwrap()
    }

    fn signal(&self, signal: Signal) {
        kill_process(Pid::from_raw(self.process.id().try_into().unwrap()).unwrap(), signal).unwrap();
    }

    /// From now on the answer to a question is yes, and otherwise it's no.
    pub(super) fn agree(&self, agrees: bool) {
        let file = self.folder.join("leave"); // the first button
        if agrees { fs::write(file, "").unwrap() } else { fs::remove_file(file).unwrap() }
    }

    fn asked(&self) -> Option<String> {
        fs::read_to_string(self.folder.join("asked")).ok()
    }

    pub(super) fn until_it_asks(&self, question: &str) {
        until("it asks", || self.asked().as_deref() == Some(question), || format!("{:?}", self.asked()));
    }

    pub(super) fn end_chosen(&mut self) {
        self.press("13 w", "shift+command");
    }

    /// Opens the panel, and goes to the name of the session, left of its first window.
    fn choose_garden(&mut self) {
        self.call_panel();
        for _ in 0..4 {
            self.press("123 \u{1b}[D", "");
        }
    }

    /// Ends the session `garden` from the panel, and returns once the panel says so. Until then the app may not have
    /// got the key, and what happens to a window before that is nothing that its user could want back.
    fn end_garden(&mut self) {
        self.hear_labels();
        self.choose_garden();
        self.end_chosen();
        self.until_it_says("Ended garden");
    }

    fn undo(&mut self) {
        self.press("6 z", "command");
    }

    pub(super) fn leave_panel(&mut self) {
        self.press("53 \u{1b}", ""); // clears the search, if there's one
        self.press("53 \u{1b}", "");
    }

    fn sleeps(&self, pane: u32) -> bool {
        self.list.process(pane).unwrap().is_none()
    }

    fn until_asleep(&self, pane: u32) {
        until("it sleeps", || self.sleeps(pane), String::new);
    }

    fn file(&self, pane: u32) -> String {
        fs::read_to_string(self.list.place(pane).file).unwrap()
    }
}

fn runs(process: u32) -> bool {
    sofya_kernel::program(process).is_some()
}

/// It may outlive the server of its pane for a moment.
fn until_over(process: u32) {
    until("what ran there is over", || !runs(process), String::new);
}

#[test]
fn one_that_woke_and_runs_something_since_the_panel_showed_it_is_never_ended_without_a_question() {
    let (mut app, _) = App::with_garden("woke", 1);
    app.call_panel();
    app.say("keys garden");
    thread::sleep(NOTHING_LOST);
    assert!(app.sleeps(2), "and the panel says so");
    // The app hears nothing of what happens now before it gets the key.
    app.signal(Signal::STOP);
    let process = app.begin_in(2);
    app.end_chosen();
    app.signal(Signal::CONT);
    app.until_it_asks("End garden:1 and what is running in it?");
    app.leave_panel();
    thread::sleep(NOTHING_LOST);
    assert!(runs(process) && app.list() == [1, 2], "the answer was no");

    app.agree(true);
    app.call_panel();
    app.say("keys garden");
    app.end_chosen();
    app.until_asleep(2);
    until_over(process);
    assert_eq!(app.list(), [1, 2], "until its user leaves the panel");
    app.leave_panel();
    app.until_list("it's gone", &[1]);
}

#[test]
fn what_begins_while_the_question_is_open_goes_on() {
    let (mut app, _) = App::with_garden("open-question", 3);
    app.hear_labels();
    let asked_about = app.begin_in(2);
    app.agree(true);
    let keeps = app.folder.join("keeps");
    fs::write(&keeps, "").unwrap();
    app.choose_garden();
    app.end_chosen();
    app.until_it_asks("End the session garden, with its 3 windows?");
    let later = app.begin_in(3);
    fs::remove_file(keeps).unwrap();
    app.until_asleep(2);
    app.until_it_says("not all of garden ended");
    until_over(asked_about);
    assert!(runs(later));
    app.leave_panel();
    app.until_list("only what slept is gone", &[1, 3]);
    assert!(runs(later));
}

/// The question was about what ran there before.
#[test]
fn a_yes_is_not_for_what_runs_there_after_it_slept_and_woke() {
    let (mut app, _) = App::with_garden("another-server", 1);
    let before = app.begin_in(2);
    app.agree(true);
    app.hear_labels();
    let keeps = app.folder.join("keeps");
    fs::write(&keeps, "").unwrap();
    app.call_panel();
    app.say("keys garden");
    app.end_chosen();
    app.until_it_asks("End garden:1 and what is running in it?");
    app.list.sleep(2).unwrap();
    let after = app.begin_in(2);
    fs::remove_file(keeps).unwrap();
    app.until_it_says("garden:1 goes on");
    app.leave_panel();
    thread::sleep(NOTHING_LOST);
    until_over(before);
    assert!(runs(after) && app.list() == [1, 2]);
}

#[test]
fn one_that_was_woken_and_sleeps_again_after_it_was_ended_stays() {
    let (mut app, _) = App::with_garden("woken-again", 2);
    app.end_garden();
    app.signal(Signal::STOP); // so that the panel can't know
    app.begin_in(3);
    app.list.sleep(3).unwrap();
    assert_eq!(app.list(), [1, 2, 3], "it only sleeps, and the app has done nothing yet");
    app.leave_panel();
    app.signal(Signal::CONT);
    app.until_list("only the other one is gone", &[1, 3]);
    thread::sleep(NOTHING_LOST);
    assert_eq!(app.list(), [1, 3]);
}

#[test]
fn an_undo_brings_back_all_that_it_was() {
    let (mut app, _) = App::with_garden("undo", 3);
    let folder = app.folder.join("projects");
    fs::create_dir(&folder).unwrap();
    app.run(&["rename-window", "-t", "%3", "notes"]);
    app.list
        .edit(3, |pane| {
            pane.folder = Some(folder.clone());
            let said = r#"{"agent":"claude","id":"0f9e4a5c-1111-4222-8333-444455556666","options":[]}"#;
            pane.conversation = Some(serde_json::from_str(said).unwrap());
        })
        .unwrap();
    let before = [2, 3, 4].map(|pane| app.file(pane));
    assert!(before[1].contains("0f9e4a5c") && before[1].contains("notes"), "{}", before[1]);

    app.call_panel();
    app.say("keys notes");
    app.end_chosen();
    app.undo();
    app.leave_panel();
    app.choose_garden();
    app.end_chosen();
    app.undo();
    app.leave_panel();
    // One that is ended for good says that the others had their time.
    app.run(&["new", "-d", "-s", "shed"]);
    app.until_list("another", &[1, 2, 3, 4, 5]);
    app.call_panel();
    app.say("keys shed");
    app.end_chosen();
    app.leave_panel();
    app.until_list("only that one is gone", &[1, 2, 3, 4]);
    assert_eq!([2, 3, 4].map(|pane| app.file(pane)), before);
    assert_eq!(app.asked(), None, "nothing ran in any of them");

    // One that is awake begins anew in the folder where it was.
    app.run(&["send-keys", "-t", "%2", &format!("cd {}", folder.display()), "Enter"]);
    app.until_folder(2, &folder);
    thread::sleep(NOTHING_LOST); // it's back at its prompt
    app.call_panel();
    app.say("keys garden:1");
    app.end_chosen();
    app.until_asleep(2);
    app.undo();
    app.enter();
    app.until("it's there again", &["garden"], 2);
    app.until_folder(2, &folder);
    assert_eq!((app.asked(), app.list()), (None, vec![1, 2, 3, 4]));
}

#[test]
fn one_that_somebody_wakes_after_it_was_ended_stays_with_what_runs_there() {
    let (mut app, _) = App::with_garden("woken-after", 2);
    app.end_garden();
    app.signal(Signal::STOP); // so that the panel can't know
    let process = app.begin_in(3);
    assert_eq!(app.list(), [1, 2, 3], "the app has done nothing yet");
    app.leave_panel();
    app.signal(Signal::CONT);
    app.until_list("the other one is gone", &[1, 3]);
    thread::sleep(NOTHING_LOST);
    assert!(runs(process) && app.list() == [1, 3] && app.asked().is_none());
}

#[test]
fn what_was_ended_goes_as_the_pinned_panel_closes_or_the_app_quits() {
    let (mut app, _) = App::with_garden("closes", 2);
    app.pin_panel();
    app.say("keys garden:1");
    app.end_chosen();
    thread::sleep(NOTHING_LOST);
    assert_eq!(app.list(), [1, 2, 3]);
    app.pin_panel();
    app.until_list("the panel closed", &[1, 3]);
    app.call_panel();
    app.say("keys garden");
    app.end_chosen();
    thread::sleep(NOTHING_LOST);
    assert_eq!(app.list(), [1, 3]);
    app.quit();
    assert!(!app.list().contains(&3), "{:?}", app.list());
}

#[test]
fn the_window_in_front_ends_too_and_its_tab_waits_for_its_user_to_leave() {
    let (mut app, first) = App::with_garden("front", 1);
    app.until_the_shell_answers();
    app.open_tab();
    app.until_panes("a second tab", &[1, 3]);
    app.until_the_shell_answers();
    app.run(&["rename-session", "-t", &format!("{first}-2"), "shed"]);
    thread::sleep(Duration::from_secs(3)); // by then it no longer counts as new
    app.call_panel();
    app.say("keys shed");
    app.end_chosen();
    app.until_asleep(3);
    assert_eq!(app.panes(), [1, 3]);
    app.leave_panel();
    app.until_list("it's gone", &[1, 2]);
    app.until_panes("with its tab", &[1]);
    assert_eq!(app.asked(), None);
}

#[test]
fn the_right_button_opens_a_menu_that_ends_what_is_under_it() {
    let (mut app, _) = App::with_garden("right", 1);
    app.call_panel();
    app.say("keys garden");
    app.say("right-click 700 88");
    app.press("126 up", ""); // the last line, End
    app.enter();
    thread::sleep(NOTHING_LOST);
    assert_eq!(app.list(), [1, 2]);
    app.leave_panel();
    app.until_list("it's gone", &[1]);
}

/// A session has one tab, so the line that goes there in a new one is dim where a tab shows it, in any window of the
/// app, and the arrows pass it. If they stopped on it, the third would stop a line too early, on the one that marks.
#[test]
fn the_arrows_pass_the_line_of_a_new_tab_for_a_session_that_another_app_window_shows() {
    let (mut app, ..) = begin("dim-line", &[]);
    app.press("45 n", "command");
    app.until_list("another window", &[1, 2]);
    app.say("focus"); // the first one
    app.until_the_shell_answers();
    let name = app.list.read().unwrap().into_iter().find(|pane| pane.number == 2).unwrap().session;
    app.run(&["rename-session", "-t", &name, "shed"]);
    thread::sleep(Duration::from_secs(3)); // by then it no longer counts as new
    app.call_panel();
    app.say("keys shed");
    app.say("right-click 700 60");
    for _ in 0..3 {
        app.press("125 down", ""); // Go There, Mark as Not Seen, Sleep
    }
    app.enter();
    app.until_asleep(2);
}
