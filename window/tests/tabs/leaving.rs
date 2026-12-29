//! Whoever leaves a window, by whatever way, is where they were before it, and not in what happens to be beside it.

use super::*;

type Way = fn(&mut App);

#[test]
fn a_window_that_ends_and_a_tab_that_closes_lead_to_where_one_was_before() {
    let mut app = App::open("leaving");
    let first = sofya_panes::name_after(Some(&app.folder));
    let second = format!("{first}-2");
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.open_tab();
    app.until("another", &[&first, &second], 2);
    app.until_the_shell_answers();
    app.keep_busy();

    let ways: [(&str, Way); 3] = [
        ("closed", App::close_tab),
        ("its shell ended", |app| app.say("text exit")),
        ("ended by a key", |app| {
            app.press("11 b", "control");
            app.press("26 &", "shift");
        }),
    ];
    for (pane, (how, leave)) in (3..).zip(ways) {
        app.press("18 1", "command");
        app.until("in the first", &[&first, &second], 1);
        app.open_tab();
        app.until_panes("one more, between both", &[1, pane, 2]);
        app.until_the_shell_answers();
        leave(&mut app);
        app.until(how, &[&first, &second], 1);
    }

    app.run(&["kill-window", "-t", "%2"]);
    app.until("one that ends elsewhere takes nobody along", &[&first], 1);
}
