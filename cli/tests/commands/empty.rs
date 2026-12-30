//! Where Sofya was just installed: there's no session, and nothing for `-t` to name.

use super::*;

const BEGIN: &str = "sofya: there's no session yet: new-session begins one";

#[test]
fn with_no_session_yet_it_says_how_to_begin_one_and_that_works() {
    let home = Home::new("empty");
    let new_window = ["new-window", "-dP", "-F", "#{pane_id}", "sleep 20"];
    for line in [
        &new_window[..],
        &["kill-window"],
        &["list-windows"],
        &["type", "ls"],
        &["send-keys", "Enter"],
        &["wait-window"],
    ] {
        assert_eq!(home.run(line), Err((1, BEGIN.into())), "{line:?}");
    }
    let mut elsewhere = home.command(Some(1), &new_window);
    let Output { stderr, .. } = finish(elsewhere.env("SOFYA_LIST", "/no/such"));
    assert_eq!(String::from_utf8(stderr).unwrap().trim_end(), BEGIN);
    assert_eq!(home.run(&["new-session", "-dP", "-F", "#{pane_id}", "sleep 20"]).unwrap(), "%1");
    let (code, why) = home.run(&new_window).unwrap_err();
    assert!(code == 2 && why.contains("say which one with -t"), "now there's one to say: {code}, {why}");
}

/// The window of an ssh whose tab went on by another way: `ls` doesn't show it, and nobody should add to it.
#[test]
fn a_window_that_nobody_sees_is_no_session_to_add_to() {
    let home = Home::new("empty-covered");
    home.run(&["new-session", "-d"]).unwrap();
    // As one of a tab.
    home.list.edit(1, |pane| (pane.kept, pane.automatic) = (false, Some(pane.session.clone()))).unwrap();
    assert!(home.list.cover(1, true).unwrap());
    assert_eq!(home.run(&["ls"]).unwrap(), "");
    assert_eq!(home.run(&["new-window", "-d"]), Err((1, BEGIN.into())));
}
