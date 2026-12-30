//! A line that has `sofya` do something, at the end of an ssh whose shell finds none: nothing did that, and no window opens as if
//! it had been done.

use super::{
    bring::open,
    far::{far, until},
    *,
};

/// A window that would open is there by then.
const LONG_ENOUGH: Duration = Duration::from_secs(2);
const LINES: [&str; 4] = ["sofya ls", "sofya lsw -a", "sofya kill-session -t notes", "sofya attach -t notes"];

#[test]
fn a_command_that_the_shell_there_does_not_find_opens_no_window() {
    let (mut app, there) = open("said");
    app.says_yes(true);
    app.ssh_to(&there);
    for line in LINES {
        app.say(&format!("text {line}"));
    }
    thread::sleep(LONG_ENOUGH);
    assert_eq!(app.place(), there.home());
    assert_eq!(
        (app.panes(), app.folder.join("asked").exists()),
        (vec![1], false),
        "nor a question, where there's none"
    );

    app.say("text sofya");
    app.until_asked();
    app.until_panes("the tab is of that machine", &[far(1, 1)]);
    app.type_in("new -d -s notes");
    until("another there", || there.numbers() == [1, 2], || format!("{:?}", there.numbers()));
    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_panes("and the ssh is behind it", &[1]);
    app.say("text PATH=/usr/bin:/bin"); // as that of a shell from before
    for line in LINES {
        app.say(&format!("text {line}"));
        thread::sleep(LONG_ENOUGH);
        assert_eq!((app.panes(), there.numbers()), (vec![1], vec![1, 2]), "{line}");
    }
    assert_eq!(app.place(), there.home());
    app.say("text sofya a");
    app.until_panes("what asks for the last one goes there", &[far(1, 1)]);
}
