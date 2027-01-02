//! The icon at the right end of the top of a window, which shows and hides the panel beside the terminal. The window is
//! 960 by 640, and the icon is in its last 26 points, as high as the tabs, or 18 points with no tabs.

use std::{fs, thread, time::Duration};

use super::{App, far::until, three_tabs};

/// On the icon, with tabs and with none.
const ICON: &str = "click 939 12";

impl App {
    /// The pane of each tab, in their order, as saved.
    fn order(&self) -> Vec<u64> {
        let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let tabs = saved["windows"][0]["tabs"].as_array().cloned().unwrap_or_default();
        tabs.iter().filter_map(|tab| tab["pane"].as_u64()).collect()
    }

    fn until_shown(&self, what: &str, pane: u64) {
        until(what, || self.shown() == Some(pane), || format!("{:?} of {:?}", self.shown(), self.order()));
    }
}

#[test]
fn a_click_on_the_icon_shows_the_panel_beside_the_terminal_as_its_key_does_and_another_there_hides_it() {
    let mut app = App::open("icon");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    let wide = app.columns();
    app.run(&["new", "-d", "-s", "garden"]);

    app.say(ICON);
    app.until_pinned(true);
    app.say("keys garden");
    app.enter_until(&["garden"]);
    app.until("the panel had the keyboard, as with its key", &["garden"], 2);
    app.until_the_shell_answers();
    let narrow = app.columns();
    assert!(narrow < wide, "it's beside the terminal: {narrow} of {wide}");

    app.say("right-click 939 12");
    app.until_the_shell_answers();
    assert_eq!(app.columns(), narrow, "the other button is for nothing there");
    app.say(ICON);
    app.until_pinned(false);
    assert_eq!(app.columns(), wide, "closed with the keyboard in the terminal");

    // The mouse hasn't moved, and the panel that came took no click from it.
    app.say(ICON);
    app.until_pinned(true);
    app.say(ICON);
    app.until_pinned(false);
    assert_eq!(app.columns(), wide, "closed with the keyboard in the panel");

    // With one tab it's over the end of the first row, where the bar of a search is.
    app.press("3 f", "command");
    app.say(ICON);
    app.say("keys ls");
    thread::sleep(Duration::from_millis(300)); // for what must not come
    app.until_pinned(false);
    app.press("53 x", "");
    app.until_the_shell_answers();
    assert_eq!(app.columns(), wide, "the click was for the bar");
    app.say(ICON);
    app.until_pinned(true);
}

#[test]
fn the_icon_takes_no_click_from_a_tab_and_no_tab_takes_one_from_it() {
    let mut app = App::open("icon-tabs");
    three_tabs(&mut app);
    app.press("18 1", "command");
    app.until_shown("the first tab", 1);
    app.say(ICON);
    app.until_pinned(true);
    app.say(ICON);
    app.until_pinned(false);
    assert_eq!(app.shown(), Some(1), "no tab is there");
    // The tabs end before it: the third one begins where the second would still be if they went to the edge.
    app.say("click 632 15");
    app.until_shown("the third tab", 3);
    app.press("18 1", "command");
    app.until_shown("the first tab", 1);
    app.say("click 925 15");
    app.until_shown("the last tab ends right before it", 3);

    // A tab that the mouse leaves there goes to the end, and the icon does nothing.
    app.say("grab 160 15");
    app.say("drag 400 15");
    app.say("drag 939 15");
    app.say("release 939 15");
    until("the first one is the last", || app.order() == [2, 3, 1], || format!("{:?}", app.order()));
    app.until_pinned(false);
    app.say(ICON);
    app.until_pinned(true);
    app.say(ICON);
    app.until_pinned(false);
    assert_eq!(app.order(), [2, 3, 1]);
}

/// The panel is over the terminal there, and leaves at a click elsewhere. One on the icon is for the icon.
#[test]
fn the_icon_is_there_in_a_window_with_hardly_any_room_for_its_tabs_and_none_beside_the_terminal() {
    let mut app = App::open("icon-narrow");
    three_tabs(&mut app);
    app.say("size 260 640");
    app.until_the_shell_answers();
    app.press("18 1", "command");
    app.until_shown("the first tab", 1);
    app.say("click 239 12");
    app.until_pinned(true);
    app.say("click 239 12");
    app.until_pinned(false);
    app.until_the_shell_answers();
    assert_eq!(app.shown(), Some(1), "no tab is there");
    app.say("click 225 15");
    app.until_shown("the last tab ends right before it", 3);
}
