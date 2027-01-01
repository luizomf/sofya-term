//! The menus of a Mac, and what somebody reads who opens Sofya for the first time.

use super::{far::until, *};

const GREETING: &str = "what runs in it goes on";

#[test]
fn only_the_first_window_of_all_says_how_sofya_works() {
    let listen = |folder: &Path| fs::write(folder.join("labels"), "").unwrap();
    let mut app = App::open_with("newcomer", listen);
    app.until_it_says(GREETING);
    app.until_the_shell_answers();
    app.close_tab(); // with the last one the app ends, and the next time it has no tab to bring back
    app.until_it_left();
    listen(&app.folder);
    app.process = App::start(&app.folder);
    app.until_the_shell_answers();
    app.say("prefix 37 l");
    app.until_it_says("awake"); // there's no other window to go to, and this comes after any greeting
    let said = fs::read_to_string(app.folder.join("labels")).unwrap();
    assert!(!said.contains(GREETING), "{said}");
}

#[test]
fn a_menu_does_what_its_key_does_and_ends_nothing_behind_the_panel() {
    let mut app = App::open("menus");
    app.until_the_shell_answers();
    app.say("menu File/New Tab");
    app.until_list("a tab", &[1, 2]);
    app.until_the_shell_answers();
    app.hear_labels();
    app.call_panel();
    app.say("menu Session/End Window");
    app.until_it_says("close the panel first");
    assert_eq!(app.list(), [1, 2]);
    app.say("menu File/Close Tab"); // that closes the panel
    app.say("menu Session/End Window");
    app.until_list("without the panel it ends", &[1]);
}

#[test]
fn the_menus_leave_a_key_to_the_window_that_has_the_keyboard() {
    let mut app = App::open("offer");
    app.until_the_shell_answers();
    app.say("offer 17 t"); // the window would get it after this
    app.say("offer-beside 35 p"); // and what is behind the window about the app is left alone
    app.until_the_shell_answers(); // the panel would have the keyboard
    app.say("menu File/New Tab");
    app.until_list("only what was chosen", &[1, 2]);
    app.until_the_shell_answers();
    assert_eq!(app.list(), [1, 2]);
    app.say("offer-beside 13 w"); // that's for the window about the app
    app.say("offer-beside 17 t");
    app.until_list("a new tab is for any time", &[1, 2, 3]);
}

#[test]
fn no_item_does_anything_while_a_question_is_open() {
    let mut app = App::open("asking");
    app.until_the_shell_answers();
    app.keep_busy();
    let [keeps, asked] = ["keeps", "asked"].map(|name| app.folder.join(name));
    fs::write(&keeps, "File/New Tab").unwrap();
    app.press("13 w", "shift+command");
    until("it asks", || asked.exists(), String::new);
    fs::remove_file(keeps).unwrap(); // that cancels
    app.hear_labels();
    app.say("prefix 37 l");
    app.until_it_says("awake");
    assert_eq!(app.list(), [1]);
}
