//! A window that gets another shell while a tab shows it.

use super::{far::until, *};

#[test]
fn a_tab_goes_on_with_the_other_shell_of_its_window() {
    let mut app = App::open("respawn");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.open_tab();
    let second = format!("{first}-2");
    app.until("two tabs", &[&first, &second], 2);
    app.until_the_shell_answers();
    for typed in ["respawn-window", "respawn-window -k"] {
        let before = app.list.process(2).unwrap();
        let is_another = |app: &App| app.list.process(2).unwrap().is_some_and(|now| Some(now) != before);
        app.type_in(typed);
        let shows = |app: &App| is_another(app) && app.list.status(2).unwrap().is_some_and(|status| status.shown);
        until("another shell in it", || shows(&app), || format!("{:?}", app.servers()));
        app.until_the_shell_answers();
        assert_eq!((app.tabs(), app.list()), (vec![first.clone(), second.clone()], vec![1, 2]), "{typed}");
        assert!(is_another(&app) && app.shown() == Some(2));
    }
}

#[test]
fn a_tab_goes_on_with_the_other_shell_of_a_window_on_another_machine() {
    let (mut app, machines) = App::with_machines("respawn-far", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    let tabs = [here, App::there(1, "home")];
    app.until_tabs("a tab there", &[&tabs[0], &tabs[1]]);
    assert_eq!(app.place(), there.home());
    let before = there.list.process(1).unwrap();
    app.type_in("respawn-window");
    let is_another = || there.list.process(1).unwrap().is_some_and(|now| Some(now) != before);
    // By itself: an Enter would bring it too.
    until(
        "another shell in it",
        || is_another() && there.list.status(1).unwrap().is_some_and(|it| it.shown),
        String::new,
    );
    assert_eq!(app.place(), there.home());
    assert_eq!((app.tabs(), there.numbers()), (tabs.to_vec(), vec![1]));
    // One that is put to sleep stays so, though it was in front.
    app.type_in("sleep-window");
    there.until_awake("it sleeps", &[]);
    thread::sleep(Duration::from_secs(1));
    there.until_awake("it still does", &[]);
    // And an Enter wakes it before the window says so.
    app.enter();
    there.until_awake("until somebody wakes it", &[1]);
}
