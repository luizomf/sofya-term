//! Commands on a machine where Sofya was just installed, with no session yet.

use super::*;

const BEGIN: &str = "sofya: there's no session yet: new-session begins one";

#[test]
fn with_no_session_yet_it_says_how_to_begin_one_and_that_works() {
    let home = Home::new("empty");
    for line in [&["kill-window"][..], &["list-windows"], &["type", "ls"], &["send-keys", "Enter"], &["wait-window"]] {
        assert_eq!(home.run(line), Err((1, BEGIN.into())), "{line:?}");
    }
    let mut elsewhere = home.command(Some(1), &["list-windows"]);
    let Output { stderr, .. } = finish(elsewhere.env("SOFYA_LIST", "/no/such"));
    assert_eq!(String::from_utf8(stderr).unwrap().trim_end(), BEGIN);
    assert_eq!(home.run(&["new-session", "-dP", "-F", "#{pane_id}", "sleep 20"]).unwrap(), "%1");
}

/// The README has agents begin with this command.
#[test]
fn a_new_window_begins_a_session_when_there_is_none() {
    let home = Home::new("empty-window");
    let new_window = ["new-window", "-dP", "-F", "#{pane_id}", "sleep 20"];
    let named = home.run(&["new-window", "-d", "-t", "notes"]).unwrap_err();
    assert!(named.0 == 1 && home.panes().is_empty(), "nobody gets another one than they named: {named:?}");
    assert_eq!(home.run(&new_window).unwrap(), "%1");
    assert_eq!(home.run(&["ls", "-F", "#S"]).unwrap(), "home", "as new-session calls it, by its folder");
    let (code, why) = home.run(&new_window).unwrap_err();
    assert!(code == 2 && why.contains("there are sessions already") && why.contains("-t home"), "{code}, {why}");
    assert_eq!(home.run_in(Some(1), &new_window).unwrap(), "%2");
    assert_eq!(home.panes()[1].session, "home", "and one typed in a window is beside it");
}

/// It's covered: its tab went on to another machine. `ls` doesn't show it, and nothing should be added to it.
#[test]
fn a_window_that_nobody_sees_is_no_session_to_add_to() {
    let home = Home::new("empty-covered");
    home.run(&["new-session", "-d"]).unwrap();
    // As the app makes one for a tab.
    home.list.edit(1, |pane| (pane.kept, pane.automatic) = (false, Some(pane.session.clone()))).unwrap();
    assert!(home.list.cover(1, true).unwrap());
    assert_eq!(home.run(&["ls"]).unwrap(), "");
    assert_eq!(home.run(&["list-windows"]), Err((1, BEGIN.into())));
    home.run(&["new-window", "-d"]).unwrap();
    let panes = home.panes();
    assert!(panes.len() == 2 && panes[0].session != panes[1].session, "{panes:?}");
}
