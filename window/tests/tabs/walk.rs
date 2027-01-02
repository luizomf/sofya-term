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

impl App {
    /// One step, and where it led.
    fn step(&mut self) -> u64 {
        let before = self.shown();
        self.walk_down();
        until("a step", || self.shown() != before, || format!("{before:?}"));
        self.shown().unwrap()
    }
}

/// Its shells show together, so a step to each would show the same window again.
#[test]
fn a_window_with_several_shells_is_one_stop_at_the_shell_where_its_user_was_last() {
    let mut app = App::with_two("stops");
    app.say("focus");
    app.say(&format!("prefix {}", split::RIGHT));
    app.until("the shell beside", &["garden"], 3);
    app.open_tab();
    app.until_at("another tab", 4);
    app.until_the_shell_answers();
    let mut round = [app.step(), app.step(), app.step()];
    assert_eq!(round[2], 4, "round in three steps: {round:?}");
    round.sort_unstable();
    assert_eq!(round, [1, 3, 4], "and never to the shell beside");
}

/// A command may put a shell in another window during a walk, and the order that the walk keeps has it as a stop of
/// its own.
#[test]
fn a_shell_that_joined_another_window_during_a_walk_is_no_second_stop_there() {
    let mut app = App::with_two("joined");
    app.say("focus");
    app.say(&format!("prefix {}", split::RIGHT));
    app.until("the shell beside", &["garden"], 3);
    app.open_tab();
    app.until_at("another tab", 4);
    app.until_the_shell_answers();
    assert_eq!(app.step(), 3, "the window with two");
    app.run(&["join-pane", "-d", "-s", "%1", "-t", "%2"]);
    let windows = || {
        let (panes, splits) = app.list.read_windows().unwrap();
        sofya_panes::Windows::of(&panes, &splits).iter().count()
    };
    until("it has three now", || windows() == 2, || windows().to_string());
    assert_eq!(app.step(), 4, "on to the next window, and not to the shell that came");
}

/// Going to a window wakes every shell that it shows, and a walk wakes none. Whoever means that window still gets there.
#[test]
fn a_window_with_a_shell_that_sleeps_is_passed_over_and_the_key_for_what_was_not_seen_still_goes_there() {
    let mut app = App::with_two("beside-asleep");
    app.say("focus");
    app.press("32 u", "shift+command");
    app.open_tab();
    app.until_at("another tab", 4);
    app.until_the_shell_answers();
    app.run(&["sleep-window", "-t", "%3"]);
    until("the one beside sleeps", || app.list.process(3).unwrap().is_none(), String::new);
    assert_eq!([app.step(), app.step()], [1, 4], "round, with that window left out");
    assert_eq!(app.list.process(3).unwrap(), None, "it still sleeps");
    app.press("38 j", "command");
    app.until_at("where something wasn't seen", 2);
    app.until_awake("and whoever goes there wakes what it shows", &[1, 2, 3, 4]);
}
