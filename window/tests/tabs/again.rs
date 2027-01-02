//! What the app learns from the servers of agents that were at work before it started, as after an update.

use super::{
    calls::{AGENT, let_go, until_logged},
    far::{far, until},
    *,
};

impl App {
    /// Quits the app, leaves the shells running as before an update, and opens it again.
    fn start_again(&mut self) {
        fs::write(self.folder.join("leave"), "").unwrap();
        self.quit();
        self.process = Self::start(&self.folder);
        self.until_the_shell_answers();
    }

    /// Waits until the app will hear what these agents do from now on. What one asked before that is no news. The app
    /// turned to each server before it took its first key, so a server that answers this has heard the app too.
    fn until_it_hears_from(&self, agents: &[u32]) {
        for pane in agents {
            self.list.details(*pane).unwrap().expect("its server is there");
        }
    }

    fn jump(&mut self) {
        self.press("38 j", "command");
    }

    /// Has the agent of the tab in front wait for `name` before it asks, and leaves it there for the session `other`.
    fn leave_agent(&mut self, name: &str, other: &str, pane: u32) -> PathBuf {
        let log = self.begin_agent();
        self.say(&format!("text ask {name}"));
        self.call_panel();
        self.say(&format!("text {other}"));
        self.until("they went away", &[other], pane);
        log
    }
}

#[test]
fn an_agent_that_asks_after_the_app_starts_again_calls_its_user_and_a_key_goes_there() {
    let mut app = App::open("again");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.type_in("new -d -s garden");
    app.until_list("there's another", &[1, 2]);
    let log = app.leave_agent("gone", "garden", 2);
    app.start_again();
    app.until_it_hears_from(&[1]);
    let_go(&log, "gone");
    let call = format!("1|bash · {first}||Needs you: tea?");
    app.until_called("it needs them", &[&call]);
    app.jump();
    app.until("a key goes there", &[&first], 1);

    // It still asks as the next app starts, but says nothing new about that.
    app.call_panel();
    app.say("text garden");
    app.until("they went away again", &["garden"], 2);
    app.start_again();
    until(
        "a key goes there though it asked before",
        || {
            app.jump();
            app.shown() == Some(1)
        },
        String::new,
    );
    assert_eq!(app.called(), [call], "once");
}

/// Its user gave work only to the agent in `garden`. Later a command gives both something, which doesn't change whose
/// they are.
#[test]
fn an_app_that_starts_again_knows_whose_the_work_is() {
    let mut app = App::open("whose");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    let agent = app.folder.join("agent");
    fs::write(&agent, AGENT).unwrap();
    for (pane, session) in [(2, "work"), (3, "garden")] {
        let log = app.folder.join(session);
        app.run(&["new", "-d", "-s", session, "/bin/sh", agent.to_str().unwrap(), log.to_str().unwrap()]);
        until("it's there", || log.exists(), String::new);
        // On a Mac each `/bin/sh` is `sh` for a moment and then `bash`. A call has the name that its server told last.
        let name = || app.list.status(pane).unwrap()?.programs.into_iter().next();
        until("its server knows its name", || name().as_deref() == Some("bash"), || format!("{:?}", name()));
        app.call_panel();
        app.say(&format!("text {session}"));
        app.until("they have been in both", &[session], pane);
    }
    app.say("text go now");
    let garden = app.folder.join("garden");
    until_logged(&garden, "go now");
    app.call_panel();
    app.say(&format!("text {first}"));
    app.until("back to the first", &[&first], 1);
    for session in ["work", "garden"] {
        app.run(&["type", "-t", session, "--enter", "--no-wait", "ask gone"]);
    }
    app.start_again();
    app.until_it_hears_from(&[2, 3]);
    let work = app.folder.join("work");
    let_go(&work, "gone");
    until_logged(&work, "ask gone");
    let_go(&garden, "gone");
    // They left as it answered, so the app before called for that.
    let calls = ["Done", "Needs you: tea?"].map(|said| format!("3|garden:1 · bash||{said}"));
    app.until_called("only for what is theirs", &[&calls[0], &calls[1]]);
}

#[test]
fn a_key_goes_to_an_agent_of_another_machine_that_asked_before_the_app_started_again() {
    let (mut app, _machines) = App::with_machines("again-far", &["box"]);
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_panes("a tab there", &[1, far(1, 1)]);
    app.place();
    let log = app.begin_agent();
    app.say("text ask now");
    until_logged(&log, "ask now");
    app.press("18 1", "command");
    app.until("they went away", &[&first, &app.tabs()[1]], 1);
    let called = app.called();
    app.start_again();
    until(
        "a key goes there",
        || {
            app.jump();
            app.shown() == Some(far(1, 1))
        },
        String::new,
    );
    assert_eq!(app.called(), called, "what was there before is no news");
}
