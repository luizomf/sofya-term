//! The button at the right end of the title bar, which shows and hides the panel beside the terminal. It's there only
//! while the bar is.

use std::{cell::RefCell, fs, thread, time::Duration};

use super::{App, far::until};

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

    /// What the window finds for a click this far from its right edge and from its top: `button`, `terminal`, or
    /// `other` and what it is.
    fn found_at(&mut self, right: u32, top: u32) -> String {
        let file = self.folder.join("hit");
        let _ = fs::remove_file(&file); // from the last time
        self.say(&format!("hit {right} {top}"));
        until("nobody says what is there", || file.exists(), String::new);
        fs::read_to_string(file).unwrap()
    }

    /// Whether a click is the terminal's where the button is with a title bar, and beside that.
    fn corner_is_the_terminals(&mut self) -> bool {
        [(21, 14), (40, 14), (60, 14), (21, 40)].iter().all(|(right, top)| self.found_at(*right, *top) == "terminal")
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
fn a_window_with_no_title_bar_has_no_button_and_gives_it_no_room() {
    let mut app = App::open("button-none");
    app.until_the_shell_answers();
    let size = app.size();
    assert_eq!(app.button(), "none", "a window opens with no bar");
    // What is in a title bar has its place in the window, seen or not: for a click in the first rows of the last
    // columns the window found what held the hidden button, and not the terminal.
    assert!(app.corner_is_the_terminals(), "{}", app.found_at(21, 14));
    app.say("click-bar-button");
    // Where it was before it went to the bar: the first row of the terminal, which is the program's.
    app.say("click 939 12");
    app.until_the_shell_answers();
    assert_eq!((app.pinned(), app.size()), (vec![false], size), "nothing there shows the panel");

    app.press("1 s", "shift+command");
    app.until_pinned(true);
    assert_eq!(app.button(), "none", "nor with the panel");
    app.toggle_bar();
    app.until_the_button_says("it comes as the panel is", HIDES);
    assert_eq!(app.found_at(21, 14), "button");
    app.toggle_bar();
    app.until_the_button_says("and goes with the bar", "none");
    assert!(app.corner_is_the_terminals(), "after the bar too: {}", app.found_at(21, 14));
    app.say("click-bar-button");
    thread::sleep(Duration::from_millis(300)); // for what must not come
    assert_eq!(app.pinned(), [true], "one that hides takes no click");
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
    assert_eq!([21, 35, 41].map(|right| app.found_at(right, 14)), ["button", "button", "button"]);
    let before = app.found_at(61, 14);
    assert!(before.starts_with("other"), "before it a click is the bar's: {before}");
    app.say("click-bar-button");
    app.until_pinned(true);
    app.until_the_button_says("the first one", HIDES);
    app.say("click-bar-button");
    app.until_pinned(false);
    app.until_the_button_says("and the second one", SHOWS);
    assert_eq!(app.size(), size, "the window is as large as it was");
}

/// The app opens its windows as it left them: one with its bar has the button, drawn as its panel is.
#[test]
fn a_window_that_opens_with_its_title_bar_has_the_button() {
    let mut app = App::open("button-opens");
    app.until_the_shell_answers();
    app.toggle_bar();
    app.until_the_button_says("it comes with the bar", SHOWS);
    app.pin_panel();
    app.until_pinned(true);
    app.open_again();
    app.until_the_button_says("it's there from the start, and knows of the panel", HIDES);
    app.say("click-bar-button");
    app.until_pinned(false);
    app.until_the_button_says("and a click is for the panel of this window", SHOWS);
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
