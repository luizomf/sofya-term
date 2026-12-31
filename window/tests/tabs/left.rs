//! Shells end one after the other until the tab closes. That doesn't bring back a session that its user left, and one
//! that does come back can be typed in at once.

use std::io;

use super::{
    far::{Machine, below, until},
    *,
};

impl App {
    fn leave_session(&mut self) {
        self.press("11 b", "control");
        self.press("2 d", "");
    }

    /// Goes to the session `work`, the only one of that machine: by `sofya` typed at the end of an ssh, or by `--host`.
    fn at_work_there(&mut self, there: &Machine, by_ssh: bool) {
        self.until_the_shell_answers();
        let work = |_: &[Pane]| Ok::<_, io::Error>(Pane { session: "work".into(), ..Pane::default() });
        there.list.add(work).unwrap();
        if by_ssh {
            self.ssh("box", &there.home());
            self.say("text sofya");
        } else {
            self.run(&["--host", "box"]);
        }
    }
}

#[test]
fn a_session_of_another_machine_that_was_left_does_not_come_back_when_the_shell_that_took_its_place_ends() {
    let (mut app, machines) = App::with_machines("left-far", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.at_work_there(there, false);
    let work = App::there(1, "work");
    app.until_tabs("a tab of that machine", &[&here, &work]);
    assert_eq!(app.place(), there.home());
    app.leave_session();
    app.until("a prompt of this machine", &[&here, &format!("{here}-2")], 2);
    app.until_the_shell_answers();
    app.press("2 d", "control");
    app.until("it ended, and so did its tab", &[&here], 1);
    there.until_awake("the session goes on there", &[1]);
}

/// Its shell only waits, and it has no name. Such a pane ends when its tab is closed, but not when its user has left
/// it.
#[test]
fn a_terminal_of_another_machine_that_was_left_goes_on_when_the_tab_closes() {
    let (mut app, machines) = App::with_machines("left-plain", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.run(&["--host", "box"]);
    app.until_tabs("a tab of that machine", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), there.home());
    let server = there.list.process(1).unwrap();
    app.leave_session();
    app.until("a prompt of this machine", &[&here, &format!("{here}-2")], 2);
    app.until_the_shell_answers();
    app.press("2 d", "control");
    app.until("it ended, and so did its tab", &[&here], 1);
    thread::sleep(Duration::from_secs(2)); // it took less than one
    assert_eq!((there.numbers(), there.list.process(1).unwrap()), (vec![1], server));
}

/// The ssh ends, and then the shell where it was typed.
#[test]
fn nor_does_it_when_it_was_left_for_the_ssh_that_led_there() {
    let (mut app, machines) = App::with_machines("left-ssh", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.open_tab();
    app.until("another", &[&here, &format!("{here}-2")], 2);
    app.at_work_there(there, true);
    app.until_tabs("the tab is of that machine", &[&here, &App::there(1, "work")]);
    assert_eq!(app.place(), there.home());
    app.leave_session();
    app.until("back in the ssh", &[&here, &format!("{here}-2")], 2);
    assert_eq!(app.place(), there.home());
    let shell = sofya_kernel::child(app.list.process(2).unwrap().unwrap()).unwrap().unwrap();
    app.say("text exit");
    until("what's typed is for the shell again", || below(shell).is_empty(), String::new);
    app.until_the_shell_answers();
    app.until("the ssh ended", &[&here, &format!("{here}-2")], 2);
    app.say("text exit");
    app.until("and then the shell, with the tab", &[&here], 1);
    there.until_awake("the session goes on there", &[1]);
}

/// Not even in the only tab, which goes with the window.
#[test]
fn a_session_of_this_machine_that_was_left_does_not_come_back_either() {
    let mut app = App::open("left-here");
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("new -s work");
    app.until("a session", &["work"], 2);
    app.until_the_shell_answers();
    app.leave_session();
    app.until("the shell where that was typed", &[&here], 1);
    app.until_the_shell_answers();
    app.press("2 d", "control");
    app.until_it_left();
    assert_eq!(app.list(), [2], "the session goes on");
}

/// The only tab goes back to the other session of that machine, which is awake: what is typed at once reaches its
/// shell.
#[test]
fn a_window_of_another_machine_where_a_tab_goes_back_to_is_there_to_type_in() {
    let (mut app, machines) = App::with_machines("left-back", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.at_work_there(there, false);
    let [work, other] = ["work", "other"].map(|name| App::there(1, name));
    app.until_tabs("a tab of that machine", &[&here, &work]);
    app.press("18 1", "command");
    app.until("in the first", &[&here, &work], 1);
    app.close_tab();
    app.until_tabs("the only tab", &[&work]);
    app.place();
    app.type_in("new -s other");
    app.until_tabs("another session there", &[&other]);
    app.place();
    app.say("text exit");
    app.until_tabs("back in the first", &[&work]);
    // An Enter would wake one that seems to sleep.
    let shows = || there.list.status(1).unwrap().is_some_and(|status| status.shown);
    until("it shows", shows, || format!("{:?}", there.list.status(1)));
    app.press("2 d", "control");
    app.until_it_left();
    there.until_numbers("they all ended", &[]);
}
