//! A tab goes through a pane of a second machine to a third one. What happens to that pane if somebody goes back to it
//! while there's no connection. As in far.rs, each machine is a folder.

use super::{
    far::{Machine, until},
    *,
};

/// With a tab at the third machine, through a pane of the second.
fn at_the_third(name: &str) -> (App, Vec<Machine>) {
    let (mut app, machines) = App::with_machines(name, &["box", "cave"]);
    let (there, third) = (&machines[0], &machines[1]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.ssh("box", &there.home());
    app.say("text sofya");
    app.until_tabs("the second", &[&App::there(1, "home")]);
    assert_eq!(app.place(), there.home());
    app.ssh("cave", &third.home());
    app.say("text sofya");
    app.until_tabs("the third", &[&App::there(2, "home")]);
    assert_eq!(app.place(), third.home());
    until_covered("it is out of sight there", there, true);
    // Keeps the app open when that one closes.
    app.open_tab();
    app.until_the_shell_answers();
    app.press("18 1", "command");
    assert_eq!(app.place(), third.home());
    (app, machines)
}

fn until_covered(what: &str, there: &Machine, wanted: bool) {
    let covered = || there.list.read().unwrap().iter().map(|pane| pane.covered).collect::<Vec<_>>();
    until(what, || covered() == [wanted], || format!("{:?}", covered()));
}

/// The machine can't hear that its user is back in the pane, since there's no connection.
#[test]
fn a_window_that_its_user_went_back_to_with_no_way_there_is_no_way_of_a_tab_any_more() {
    let (mut app, machines) = at_the_third("back");
    let [there, third] = &machines[..] else { panic!() };
    there.cut();
    until_covered("whoever is there sees it", there, false);
    app.press("11 b", "control");
    app.press("2 d", "");
    until("one step back", || app.tabs()[0] == App::there(1, "home"), || format!("{:?}", app.tabs()));
    // Until the machine hears that, it refuses to have it beside others. Its user is told before, and not after.
    let shown = app.shown();
    app.press("19 2", "command");
    until("the other tab", || app.shown() != shown, || format!("{shown:?}"));
    app.say("hold 240 15");
    until("what was pressed", || app.shown() == shown, || format!("{:?}", app.shown()));
    app.say("drag 240 300");
    thread::sleep(Duration::from_millis(300)); // for what must not come
    assert_eq!(app.shown(), shown, "it stays in its tab");
    app.say("release 240 300");
    there.mend();
    app.enter();
    assert_eq!(app.place(), third.home(), "at the prompt of the ssh there");
    app.say("text exit");
    assert_eq!(app.place(), there.home());
    app.keep_busy();
    let server = there.list.process(1).unwrap();
    assert!(server.is_some());
    app.close_tab();
    until("closed", || app.tabs().len() == 1, || format!("{:?}", app.tabs()));
    thread::sleep(Duration::from_secs(3)); // longer than it takes to go
    assert_eq!(there.list.process(1).unwrap(), server, "what runs there goes on");
}

/// While the app is away the pane is in the lists of its machine, so whoever goes to it there has it from then on.
#[test]
fn a_window_that_somebody_there_went_to_meanwhile_is_theirs_when_the_app_is_back() {
    let (mut app, machines) = at_the_third("theirs");
    let [there, third] = &machines[..] else { panic!() };
    there.cut();
    until_covered("whoever is there sees it", there, false);
    there.list.visit(1).unwrap();
    let server = there.list.process(1).unwrap();
    assert!(server.is_some());
    there.mend();
    app.enter();
    assert_eq!(app.place(), third.home(), "the tab is back");
    thread::sleep(Duration::from_secs(1));
    until_covered("and they still see it", there, false);
    app.close_tab();
    until("closed", || app.tabs().len() == 1, || format!("{:?}", app.tabs()));
    thread::sleep(Duration::from_secs(3)); // longer than it takes to go
    assert_eq!(there.list.process(1).unwrap(), server, "what runs there goes on");
}
