//! A machine that lets nobody in: a key that is locked, or another one in its place. As in far.rs a machine is a folder here.

use super::{far::until, *};

/// Whoever counts the tries that it refused, as fail2ban does, bans the address that goes on asking.
#[test]
fn a_tab_of_a_machine_that_says_no_asks_again_when_its_user_does_and_not_every_few_seconds() {
    let (mut app, machines) = App::with_machines("no", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), there.home());
    let server = there.list.process(1).unwrap();

    there.deny(true);
    until("it asked once more, as for a link that was cut", || there.asked() == 1, || there.asked().to_string());
    thread::sleep(Duration::from_secs(5));
    assert_eq!(there.asked(), 1, "and no more, for minutes");

    there.deny(false);
    app.enter();
    assert_eq!(app.place(), there.home(), "Enter there is to ask at once");
    assert_eq!((there.asked(), there.list.process(1).unwrap()), (1, server), "and what ran there goes on");

    there.deny(true);
    until("refused again", || there.asked() == 2, || there.asked().to_string());
    for letter in ["0 a", "11 b", "8 c"] {
        app.press(letter, "");
    }
    thread::sleep(Duration::from_secs(2));
    assert_eq!(
        there.asked(),
        2,
        "letters ask nothing: the rest of a line would reach the shell, and half a command run"
    );
    app.enter();
    until("Enter asks", || there.asked() == 3, || there.asked().to_string());
    for _ in 0..3 {
        app.enter();
    }
    thread::sleep(Duration::from_secs(2));
    assert_eq!(there.asked(), 3, "once, for a minute");
}
