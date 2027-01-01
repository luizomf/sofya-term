//! Going through all the windows that are awake, with one key for each step.

use std::iter;

use super::{
    far::{far, until},
    *,
};

impl App {
    pub(super) fn walk_down(&mut self) {
        self.press("38 j", "shift+command");
    }

    pub(super) fn walk_up(&mut self) {
        self.press("40 k", "shift+command");
    }
}

#[test]
fn a_key_goes_to_each_that_is_awake_in_the_order_of_the_panel_and_wakes_none() {
    let mut app = App::open("walk");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.type_in("new -d -s attic");
    app.until_list("one that sleeps", &[1, 2]);
    app.walk_down();
    app.until("no other is awake, so they stay", &[&first], 1);
    app.type_in("new -s garden");
    app.until("a session, in the same tab", &["garden"], 3);
    app.until_the_shell_answers();
    app.open_tab();
    let second = format!("{first}-2");
    app.until("another tab", &["garden", &second], 4);
    app.until_the_shell_answers();

    app.walk_down();
    app.until("round, to the first", &["garden", &second], 3);
    app.walk_down();
    app.until("one that no tab shows", &[&first, &second], 1);
    app.walk_down();
    app.until("one that a tab shows", &[&first, &second], 4);
    app.walk_up();
    app.until("back", &[&first, &second], 1);
    app.walk_up();
    app.until("and up to the first", &["garden", &second], 3);
    app.call_panel();
    app.walk_up();
    app.until("from the panel too, and round", &["garden", &second], 4);
    app.pin_panel();
    app.walk_down();
    app.until("and from a pinned one", &["garden", &second], 3);
    app.until_the_shell_answers();
    assert_eq!(app.list.process(2).unwrap(), None, "what sleeps still does");
}

#[test]
fn a_walk_keeps_its_order_when_one_needs_its_user_and_leaves_out_one_that_falls_asleep() {
    let mut app = App::open("steady");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.say("focus");
    let names: Vec<_> = iter::once(first.clone()).chain((2..=4).map(|n| format!("{first}-{n}"))).collect();
    let tabs: Vec<_> = names.iter().map(String::as_str).collect();
    let mut log = None;
    for pane in 2..=4 {
        app.open_tab();
        app.until("another tab", &tabs[..pane], u32::try_from(pane).unwrap());
        app.until_the_shell_answers();
        if pane == 3 {
            log = Some(app.begin_agent());
            app.say("text ask away");
        }
    }
    app.walk_down();
    app.walk_down();
    app.until("the second", &tabs, 2);
    calls::let_go(&log.unwrap(), "away");
    let needs = || app.called().iter().any(|call| call.starts_with("3|") && call.ends_with("Needs you: tea?"));
    until("the third needs them", needs, || format!("{:?}", app.called()));
    app.walk_down();
    app.until("the next one, though it's the first of the panel now", &tabs, 3);

    app.run(&["sleep-window", "-t", "%4"]);
    until("the last one sleeps", || app.list.process(4).unwrap().is_none(), String::new);
    app.walk_down();
    app.until("round, and past the one that sleeps", &tabs, 1);
    assert_eq!(app.list.process(4).unwrap(), None, "it still does");
}

#[test]
fn the_same_key_goes_on_to_another_machine_and_back() {
    let (mut near, _machines) = App::with_machines("strolled", &[]);
    let first = sofya_panes::name_after(Some(&near.folder));
    near.until("it opens", &[&first], 1);
    near.until_the_shell_answers();
    near.type_in("new -d -s attic");
    near.until_list("one that sleeps", &[1, 2]);
    near.type_in("new -s garden");
    near.until("another session", &["garden"], 3);
    near.until_the_shell_answers();
    let mut app = near.beside("stroller");
    let own = sofya_panes::name_after(Some(&app.folder));
    app.until("the other opens", &[&own], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    let until_at = |app: &App, what: &str, pane: u64| {
        until(what, || app.shown() == Some(pane), || format!("{:?}, in {:?}", app.shown(), app.tabs()));
    };
    until_at(&app, "it goes there", far(1, 3));
    app.place(); // so there's a connection
    app.walk_down();
    until_at(&app, "the next one there, which no tab here shows", far(1, 1));
    app.walk_down();
    until_at(&app, "this machine comes first", 1);
    app.walk_down();
    until_at(&app, "and the other after it", far(1, 3));
    app.walk_up();
    until_at(&app, "back", 1);
    assert_eq!(near.list.process(2).unwrap(), None, "what sleeps there still does");
}
