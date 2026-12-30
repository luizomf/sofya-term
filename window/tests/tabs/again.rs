//! What the app knows of agents that were at work before it started, as after an update: what their servers tell.

use super::{
    calls::{AGENT, let_go, until_logged},
    far::{far, until},
    *,
};

impl App {
    /// Quits it and leaves what runs, as before an update, and opens the next one.
    fn start_again(&mut self) {
        fs::write(self.folder.join("leave"), "").unwrap();
        self.quit();
        self.process = Self::start(&self.folder);
        self.until_the_shell_answers();
    }

    fn jump(&mut self) {
        self.press("38 j", "command");
    }

    /// Has the agent of the tab that shows wait for `name` before it asks, and leaves it there for the session `other`.
    fn leave_agent(&mut self, name: &str, other: &str, pane: u32) -> PathBuf {
        let log = self.begin_agent();
        self.say(&format!("text ask {name}"));
        self.call_panel();
        self.say(&format!("text {other}"));
        self.until("they went away", &[other], pane);
        log
    }
}

/// It passes with a server of any build that knows of commands: that it asks is enough.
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
    let_go(&log, "gone");
    let call = format!("1|bash · {first}||Needs you: tea?");
    app.until_called("it needs them", &[&call]);
    app.jump();
    app.until("a key goes there", &[&first], 1);

    // It still asks as the next one starts, which has nothing new to say of that.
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

/// Its user gave both something to do. Another gave one of them something after that, which changes nothing, and is all that the
/// third ever got.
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
        app.call_panel();
        app.say(&format!("text {session}"));
        app.until("they have been in both", &[session], pane);
    }
    app.say("text go now"); // in the garden
    let garden = app.folder.join("garden");
    until_logged(&garden, "go now");
    app.call_panel();
    app.say(&format!("text {first}"));
    app.until("back to the first", &[&first], 1);
    for session in ["work", "garden"] {
        app.run(&["type", "-t", session, "--enter", "--no-wait", "ask gone"]);
    }
    app.start_again();
    let work = app.folder.join("work");
    let_go(&work, "gone");
    until_logged(&work, "ask gone");
    let_go(&garden, "gone");
    app.until_called("only for what is theirs", &["3|garden:1 · bash||Needs you: tea?"]);
}

#[test]
fn a_key_goes_to_an_agent_of_another_machine_that_asked_before_the_app_started_again() {
    let (mut app, _machines) = App::with_machines("again-far", &["box"]);
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_panes("a tab there", &[1, far(1, 1)]);
    app.place(); // it's there
    let log = app.begin_agent();
    app.say("text ask now");
    until_logged(&log, "ask now"); // and it said all that it had to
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
