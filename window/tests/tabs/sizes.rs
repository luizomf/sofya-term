//! How large the letters of a new window are.

use std::fs;

use super::{App, far::until};

#[test]
fn a_new_window_has_the_letters_of_the_one_where_it_was_asked_for() {
    let mut app = App::open("sizes");
    app.until_list("one to begin with", &[1]);
    app.press("45 n", "command");
    app.until_list("another", &[1, 2]);
    app.say("focus"); // back in the first
    for _ in 0..8 {
        app.press("24 =", "command");
    }
    app.press("45 n", "command");
    app.until_list("one more", &[1, 2, 3]);
    let [first, second, third] = ["1", "2", "3"].map(|pane| {
        let file = app.folder.join(format!("size-{pane}"));
        let (to, line) = (format!("%{pane}"), format!("stty size > {}", file.display()));
        app.run(&["send-keys", "-l", "-t", &to, &line]);
        app.run(&["send-keys", "-t", &to, "Enter"]);
        let said = || fs::read_to_string(&file).unwrap_or_default();
        until("a size", || said().ends_with('\n'), said);
        said()
    });
    assert!(first != second && third == first, "{first:?}, {second:?} and {third:?}");

    let mut other = App::open("sizes-other");
    other.until_the_shell_answers();
    let [lines, columns] = other.size();
    assert_eq!(format!("{lines} {columns}\n"), second, "and the app of the next test has none of it");
}
