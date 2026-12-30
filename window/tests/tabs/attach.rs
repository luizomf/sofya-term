//! A window of the app that shows in another terminal, by `sofya attach` in an ssh.

use std::process::ChildStdin;

use super::{far::until, *};

/// One that says nothing of itself, with what types there.
struct Terminal(Child, ChildStdin);

impl Terminal {
    fn attach(app: &App, target: &str) -> Self {
        let mut script = Command::new("/usr/bin/script");
        script.args(["-q", "/dev/null", SOFYA, "attach", "-t", target]).current_dir(&app.folder);
        script.env("SOFYA_STATE_DIR", &app.folder).env("HOME", app.folder.join("home")).env("TERM", "xterm-256color");
        script.env("SSH_CONNECTION", "127.0.0.1 1 127.0.0.1 22").env_remove("SOFYA_PANE").env_remove("TMUX");
        let mut script = sofya_kernel::start(script.stdin(Stdio::piped()).stdout(Stdio::null())).unwrap();
        let types = script.stdin.take().unwrap();
        Self(script, types)
    }

    fn say(&mut self, line: &str) {
        write!(self.1, "{line}\r").unwrap();
    }

    /// In which window of Sofya what's typed here is read.
    fn place(&mut self, app: &App) -> String {
        let said = app.folder.join("place");
        let _ = fs::remove_file(&said); // there may be none
        self.say(&format!("echo $SOFYA_PANE > {}", said.display()));
        let now = || fs::read_to_string(&said).unwrap_or_default();
        until("its shell answers", || now().ends_with('\n'), now);
        now().trim_end().into()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.0.kill(); // it may have ended
        let _ = self.0.wait();
    }
}

#[test]
fn what_is_typed_in_another_terminal_changes_that_one_and_not_the_app() {
    let mut app = App::open("elsewhere");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.run(&["new", "-d", "-s", "b"]);
    app.hear_labels();
    let mut terminal = Terminal::attach(&app, "%1");
    app.until_it_says("open in another window");
    assert_eq!(terminal.place(&app), "%1");
    terminal.say(&format!("{SOFYA} attach -t b"));
    until("it goes there", || app.list.status(2).unwrap().is_some_and(|status| status.shown), String::new);
    assert_eq!(terminal.place(&app), "%2");
    assert_eq!((app.tabs(), app.shown()), (vec![first], Some(1)), "the app stays where it was");

    // And the other way around: with the window back in the app, the app is the one to go.
    app.say("text "); // Enter
    until("it's back", || app.list.status(1).unwrap().is_some_and(|status| status.shown), String::new);
    app.until_the_shell_answers();
    app.type_in("attach -t b");
    app.until("the tab goes", &["b"], 2);
    app.until_the_shell_answers();
}

/// Its user may be typing there, or somebody else: what ends or sleeps in the app leads to the last one that nobody shows.
#[test]
fn what_ends_in_the_app_takes_no_window_from_another_terminal() {
    let mut app = App::open("theirs");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.run(&["new", "-d", "-s", "b"]);
    let mut terminal = Terminal::attach(&app, "b");
    assert_eq!(terminal.place(&app), "%2");
    for (name, pane, end) in [("c", 3, "text exit"), ("d", 4, "prefix 7 x")] {
        app.type_in(&format!("new -s {name}"));
        app.until("a session", &[name], pane);
        app.until_the_shell_answers();
        app.list.visit(2).unwrap(); // somebody just came to it there
        app.say(end);
        app.until("back where it was", &[&first], 1);
        app.until_the_shell_answers();
        assert_eq!(terminal.place(&app), "%2", "after {end}");
    }
}

/// The same, for the tab beside the one that closes: the app stays out of the one that says that it's open elsewhere.
#[test]
fn a_tab_that_closes_leads_to_one_that_no_other_terminal_took() {
    let mut app = App::open("beside");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.open_tab();
    until("a second tab", || app.shown() == Some(2), || format!("{:?}", app.tabs()));
    app.until_the_shell_answers();
    let mut terminal = Terminal::attach(&app, "%1");
    assert_eq!(terminal.place(&app), "%1");
    // The last time there's no other tab to go to, and it says who has it.
    for (pane, end, next) in [(3, "down 13 w command", 2), (4, "text exit", 2), (2, "text exit", 1)] {
        if pane > 2 {
            app.open_tab();
            until("a third tab", || app.shown() == Some(pane), || format!("{:?}", app.tabs()));
        }
        app.until_the_shell_answers();
        app.list.visit(1).unwrap(); // somebody just came to it there
        let tabs = app.tabs().len();
        app.say(end);
        until("a tab less", || app.tabs().len() < tabs, || format!("{:?}", app.tabs()));
        thread::sleep(Duration::from_millis(500)); // it would have taken it by then
        assert_eq!((app.shown(), terminal.place(&app)), (Some(next), "%1".into()), "after {end} in {pane}");
    }
    app.say("text "); // Enter
    app.until_the_shell_answers();
}
