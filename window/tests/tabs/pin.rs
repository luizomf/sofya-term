//! The icon that shows and hides the panel beside the terminal. It's a button at the right end of the title bar while
//! that bar shows, and else it's in the panel, at the end of its search. Never in both, and never over a terminal.

use std::{cell::RefCell, fs, thread, time::Duration};

use super::{App, far::until};

/// A click where the icon is in a panel beside the terminal: at the end of its search.
const ON_ICON: &str = "click 929 30";
const SHOWS: &str = "Show the panel  ⇧⌘S";
const HIDES: &str = "Hide the panel  ⇧⌘S";

impl App {
    /// What the button says, or `none` while there's none to see.
    fn button(&mut self) -> String {
        let file = self.folder.join("bar-button");
        let _ = fs::remove_file(&file); // from the last time
        self.say("bar-button");
        until("nobody says whether it has a button", || file.exists(), String::new);
        fs::read_to_string(file).unwrap()
    }

    fn until_the_button_says(&mut self, why: &str, wanted: &str) {
        let says = RefCell::new(String::new());
        let asks = || {
            *says.borrow_mut() = self.button();
            *says.borrow() == wanted
        };
        until(why, asks, || says.borrow().clone());
    }

    /// What a click in the title bar is for, this far to the left of the middle of its button.
    fn in_bar(&mut self, before: u32) -> String {
        let file = self.folder.join("in-bar");
        let _ = fs::remove_file(&file); // from the last time
        self.say(&format!("in-bar {before}"));
        until("nobody says what is in the bar", || file.exists(), String::new);
        fs::read_to_string(file).unwrap()
    }

    fn toggle_bar(&mut self) {
        self.press("17 t", "option+command");
    }

    /// Whether each window has its panel beside the terminal, as saved.
    fn pinned(&self) -> Vec<bool> {
        let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let windows = saved["windows"].as_array().cloned().unwrap_or_default();
        windows.iter().map(|window| window["pinned"] == true).collect()
    }
}

#[test]
fn a_click_on_the_button_of_the_title_bar_shows_the_panel_beside_the_terminal_as_its_key_does_and_another_hides_it() {
    let mut app = App::open("button");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.run(&["new", "-d", "-s", "garden"]);
    app.toggle_bar();
    app.until_the_button_says("it comes with the bar", SHOWS);
    let wide = app.columns();

    app.say("click-bar-button");
    app.until_pinned(true);
    app.until_the_button_says("a click would hide it now", HIDES);
    app.say(ON_ICON);
    thread::sleep(Duration::from_millis(300)); // for what must not come
    assert_eq!(app.pinned(), [true], "the panel has no icon while the bar has it: a click there is for the search");
    app.say("keys garden");
    app.enter_until(&["garden"]);
    app.until("the panel had the keyboard, as with its key", &["garden"], 2);
    app.until_the_shell_answers();
    let narrow = app.columns();
    assert!(narrow < wide, "it's beside the terminal: {narrow} of {wide}");

    app.say("click-bar-button");
    app.until_pinned(false);
    app.until_the_button_says("and show it again", SHOWS);
    assert_eq!(app.columns(), wide, "closed with the keyboard in the terminal");

    app.say("click-bar-button");
    app.until_pinned(true);
    app.say("click-bar-button");
    app.until_pinned(false);
    assert_eq!(app.columns(), wide, "closed with the keyboard in the panel");

    // The key tells the button too.
    app.press("1 s", "shift+command");
    app.until_pinned(true);
    app.until_the_button_says("the key showed it", HIDES);
}

#[test]
fn a_window_with_no_title_bar_has_the_icon_in_its_panel_and_never_in_both() {
    let mut app = App::open("button-none");
    app.until_the_shell_answers();
    let size = app.size();
    assert_eq!(app.button(), "none", "a window opens with no bar");
    app.say("click-bar-button");
    // With no panel that place is the terminal's.
    app.say(ON_ICON);
    app.until_the_shell_answers();
    assert_eq!((app.pinned(), app.size()), (vec![false], size), "nothing there shows the panel");

    app.pin_panel();
    app.until_pinned(true);
    assert_eq!(app.button(), "none", "the panel has it, and nothing is in a bar that doesn't show");
    app.toggle_bar();
    app.until_the_button_says("it comes as the panel is", HIDES);
    app.say(ON_ICON);
    thread::sleep(Duration::from_millis(300)); // for what must not come
    assert_eq!(app.pinned(), [true], "and the panel has none now");
    app.toggle_bar();
    app.until_the_button_says("and goes with the bar", "none");
    app.say("click-bar-button");
    thread::sleep(Duration::from_millis(300));
    assert_eq!(app.pinned(), [true], "one that hides takes no click");
    app.say(ON_ICON);
    app.until_pinned(false);
    app.until_the_shell_answers();
    assert_eq!(app.size(), size, "the panel has its icon again, and a click on it gives the room back");
}

/// A click on the icon takes the panel away, and the terminal is then under a mouse that hasn't moved. The second click
/// of a double one was meant for the icon, so the terminal doesn't get it: its program hears nothing, and no word is
/// chosen, which the same press would do.
#[test]
fn the_second_click_of_a_double_one_on_the_icon_of_the_panel_is_not_for_the_terminal_that_comes_under_it() {
    let mut app = App::open("icon-twice");
    app.until_the_shell_answers();
    app.say(r"text printf '\033[?1000h\033[?1006h'");
    let there = app.write_down("heard");
    let heard = app.until_heard(&there, &[ON_ICON], "[<0;");
    app.pin_panel();
    app.until_pinned(true);
    app.say(&format!("{ON_ICON} then {ON_ICON}"));
    app.until_pinned(false);
    app.until_written(&there, &format!("{heard}end\n"));

    // Once the mouse moves, a click there is the terminal's. The shell gives it to the program with the next line.
    app.say("click 928 30");
    app.say("text ");
    let is_told = || fs::read_to_string(&there).unwrap().matches("[<0;").count() > heard.matches("[<0;").count();
    until("the program is_told no click where the icon was", is_told, || fs::read_to_string(&there).unwrap());
}

/// A double click on a title bar is the system's, which zooms the window or puts it away. On the button it's two clicks
/// of the button, all over its width.
#[test]
fn a_double_click_on_the_button_of_the_title_bar_shows_and_hides_the_panel_and_is_not_one_on_the_bar() {
    let mut app = App::open("button-twice");
    app.until_the_shell_answers();
    app.toggle_bar();
    app.until_the_button_says("it comes with the bar", SHOWS);
    let size = app.size();
    assert_eq!([0, 14, 20].map(|before| app.in_bar(before)), ["button", "button", "button"]);
    assert_eq!(app.in_bar(40), "bar", "before it a click is the bar's");
    app.say("click-bar-button");
    app.until_pinned(true);
    app.until_the_button_says("the first one", HIDES);
    app.say("click-bar-button");
    app.until_pinned(false);
    app.until_the_button_says("and the second one", SHOWS);
    assert_eq!(app.size(), size, "the window is as large as it was");
}

/// The orders of a test go to the first window, and the keyboard is in the last one that opened.
#[test]
fn the_button_is_for_its_own_window_and_not_for_the_one_in_front() {
    let mut app = App::open_with("button-two", |folder| fs::write(folder.join("stays"), "").unwrap());
    app.until_the_shell_answers();
    app.toggle_bar();
    app.until_the_button_says("it comes with the bar", SHOWS);
    app.press("45 n", "command");
    until("another window", || app.pinned().len() == 2, || format!("{:?}", app.pinned()));
    app.say("click-bar-button");
    until("the panel of the first one", || app.pinned() == [true, false], || format!("{:?}", app.pinned()));
    app.until_the_button_says("which says so", HIDES);
    app.say("click-bar-button");
    until("and it goes", || app.pinned() == [false, false], || format!("{:?}", app.pinned()));
}
