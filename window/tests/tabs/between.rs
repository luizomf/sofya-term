//! The window of a machine in the middle, by which a tab went on to a third one, when somebody goes to it while there is no way there.
//! As in far.rs a machine is a folder here.

use super::{
    far::{Machine, until},
    *,
};

/// With a tab at the third machine, by a window of the second.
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
    // So that the app stays when that one closes.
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

/// Nobody there hears that they are back in it, as there is no way to say so.
#[test]
fn a_window_that_its_user_went_back_to_with_no_way_there_is_no_way_of_a_tab_any_more() {
    let (mut app, machines) = at_the_third("back");
    let [there, third] = &machines[..] else { panic!() };
    there.cut();
    until_covered("whoever is there sees it", there, false);
    app.press("11 b", "control");
    app.press("2 d", "");
    until("one step back", || app.tabs()[0] == App::there(1, "home"), || format!("{:?}", app.tabs()));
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

/// It is in the lists of its machine while the app is away, so somebody there goes to it, and has it from then on.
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
