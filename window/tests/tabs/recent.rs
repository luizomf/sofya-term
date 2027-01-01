//! Back and forth between the windows that were used last, with Control and the key above Tab.

use super::{
    far::{far, until},
    *,
};

/// For what should never happen: an app that only takes its time would have done it by now.
const LONG_ENOUGH: Duration = Duration::from_millis(600);

impl App {
    /// The key above Tab, with Control, which stays down.
    fn recall(&mut self) {
        self.press("50 `", "control");
    }

    fn lift_control(&mut self) {
        self.say("hold nothing");
    }

    fn tap(&mut self) {
        self.recall();
        self.lift_control();
    }

    /// The panes that somebody was in, the last one first.
    fn by_visit(&self) -> Vec<u32> {
        let mut panes = self.list.read().unwrap();
        panes.retain(|pane| pane.visited > 0);
        panes.sort_by_key(|pane| std::cmp::Reverse(pane.visited));
        panes.into_iter().map(|pane| pane.number).collect()
    }

    /// One more tab, and the names of them all.
    fn another(&mut self, tabs: &mut Vec<String>, pane: u32) {
        self.open_tab();
        tabs.push(format!("{}-{}", tabs[0], tabs.len() + 1));
        self.until_in(tabs, "another tab", pane);
        self.until_the_shell_answers();
    }

    fn until_in(&self, tabs: &[String], what: &str, pane: u32) {
        let tabs: Vec<_> = tabs.iter().map(String::as_str).collect();
        self.until(what, &tabs, pane);
    }
}

#[test]
fn a_tap_goes_back_and_forth_and_a_hold_goes_further_with_nothing_visited_on_the_way() {
    let mut app = App::open("recent");
    let mut tabs = vec![sofya_panes::name_after(Some(&app.folder))];
    app.until_in(&tabs, "it opens", 1);
    app.until_the_shell_answers();
    app.say("focus");
    app.type_in("new -d -s attic");
    app.until_list("one that sleeps", &[1, 2]);
    app.tap();
    app.until_in(&tabs, "no other is awake, so they stay", 1);
    app.another(&mut tabs, 3);
    app.another(&mut tabs, 4);

    app.tap();
    app.until_in(&tabs, "the one before", 3);
    app.tap();
    app.until_in(&tabs, "and back", 4);
    app.recall();
    app.say("again 50 ` control");
    app.lift_control();
    app.until_in(&tabs, "a key that is held goes down once", 3);
    app.tap();
    app.until_in(&tabs, "and back again", 4);
    app.recall();
    app.recall();
    thread::sleep(LONG_ENOUGH);
    assert_eq!(app.by_visit(), [4, 3, 1], "nobody was anywhere until Control is up");
    app.lift_control();
    app.until_in(&tabs, "two down", 1);
    app.press("50 `", "shift+control");
    app.lift_control();
    app.until_in(&tabs, "up, and so round to the last", 3);
    app.say("menu Window/Last Used Window");
    app.until_in(&tabs, "from the menu", 1);
    app.call_panel();
    app.tap();
    app.until_in(&tabs, "from the panel", 3);
    app.pin_panel();
    app.recall();
    thread::sleep(LONG_ENOUGH);
    app.lift_control();
    app.until_in(&tabs, "with a pinned panel", 1);
    // The next keys may be in the same moment, and are for the window that they went to.
    let landed = app.folder.join("landed");
    let type_there = format!("text echo $SOFYA_PANE > {}", landed.display());
    app.say(&format!("down 50 ` control then up 50 ` control then hold nothing then {type_there}"));
    let written = || fs::read_to_string(&landed).unwrap_or_default();
    until("what came right after it", || written().ends_with('\n'), written);
    assert_eq!(written(), "%3\n");
    assert_eq!(app.list.process(2).unwrap(), None, "what sleeps still does");
}

#[test]
fn nobody_goes_anywhere_after_esc_or_from_another_app() {
    let mut app = App::open("recalled");
    let mut tabs = vec![sofya_panes::name_after(Some(&app.folder))];
    app.until_in(&tabs, "it opens", 1);
    app.until_the_shell_answers();
    app.another(&mut tabs, 2);
    app.say("focus");
    for taps in [1, 2] {
        (0..taps).for_each(|_| app.recall());
        app.press("53 x", "control");
        app.lift_control();
        thread::sleep(LONG_ENOUGH);
        assert_eq!((app.shown(), app.by_visit()[0]), (Some(2), 2), "Esc, after {taps}");
        (0..taps).for_each(|_| app.recall());
        // winit says first that Control is up, and then that the keyboard is gone.
        app.say("blur");
        thread::sleep(LONG_ENOUGH);
        app.say("focus");
        thread::sleep(LONG_ENOUGH);
        assert_eq!((app.shown(), app.by_visit()[0]), (Some(2), 2), "they went to another app, after {taps}");
    }
    app.tap();
    app.until_in(&tabs, "and then the key does what it did", 1);
}

/// With Brazilian - Pro and U.S. International the key is an accent, which waits for a letter, but not with Control. The
/// keys here go through the layout of whoever runs this.
#[test]
fn a_tap_leaves_no_accent_for_the_next_letter() {
    let mut app = App::open("unaccented");
    let mut tabs = vec![sofya_panes::name_after(Some(&app.folder))];
    app.until_in(&tabs, "it opens", 1);
    app.until_the_shell_answers();
    let there = app.write_down("first");
    app.another(&mut tabs, 2);
    app.say("focus");
    let mut wanted = String::new();
    for held in ["control", "shift+control"] {
        app.say(&format!("down 50 ` {held}"));
        app.say(&format!("again 50 ` {held}"));
        app.say(&format!("up 50 ` {held}"));
        app.lift_control();
        app.until_in(&tabs, held, 1);
        app.until_composing("no", held);
        app.say("keys e");
        wanted += "eend\n";
        app.until_written(&there, &wanted);
        app.press("19 2", "command");
        app.until_in(&tabs, "the other one", 2);
    }
}

#[test]
fn a_program_hears_nothing_of_the_keys_that_go_back() {
    let mut app = App::open("unheard");
    let mut tabs = vec![sofya_panes::name_after(Some(&app.folder))];
    app.until_in(&tabs, "it opens", 1);
    app.until_the_shell_answers();
    app.another(&mut tabs, 2);
    app.say("focus");
    let typed = app.folder.join("typed");
    let input = || fs::read_to_string(&typed).unwrap_or_default();
    // It asks for each key that goes down or up.
    app.say(&format!("text printf '\\033[>3u'; echo ready > {0}; cat >> {0}", typed.display()));
    until("a program", || input() == "ready\n", input);
    app.say("down 50 ` control");
    app.say("again 50 ` control");
    app.say("up 50 ` control");
    app.press("7 x", "control");
    app.press("53 x", "control");
    app.lift_control();
    app.say("text end");
    until("what was typed", || input().contains("end"), input);
    assert!(!input().contains("96;") && !input().contains("120;") && !input().contains("\x1b[27;"), "{:?}", input());
    app.tap();
    app.until_in(&tabs, "the other one", 1);
    app.tap();
    app.until_in(&tabs, "and back", 2);
    assert!(!input().contains("96;"), "{:?}", input());
}

/// Four tabs, with the user in the last one.
fn open_four(name: &str) -> (App, Vec<String>) {
    let mut app = App::open(name);
    let mut tabs = vec![sofya_panes::name_after(Some(&app.folder))];
    app.until_in(&tabs, "it opens", 1);
    app.until_the_shell_answers();
    app.say("focus");
    for pane in 2..=4 {
        app.another(&mut tabs, pane);
    }
    (app, tabs)
}

#[test]
fn a_walk_leads_back_to_where_it_began_and_not_to_one_on_the_way() {
    let (mut app, tabs) = open_four("strolls");
    for panel in ["closed", "pinned"] {
        app.walk_down();
        app.walk_down();
        app.until_in(&tabs, &format!("through the first, to the second, with the panel {panel}"), 2);
        app.tap();
        app.until_in(&tabs, "back where they were", 4);
        app.tap();
        app.until_in(&tabs, "and to where they came from", 2);
        app.tap();
        app.until_in(&tabs, "and back", 4);
        app.walk_down();
        app.walk_down();
        app.until_in(&tabs, "the same walk", 2);
        app.say("menu Window/Last Used Window");
        app.until_in(&tabs, "back from the menu", 4);
        app.pin_panel();
    }
}

/// An open panel hears of the last visits a moment later.
#[test]
fn a_tap_at_once_after_other_keys_knows_where_those_went() {
    let (mut app, tabs) = open_four("hasty");
    app.pin_panel();
    let keys = ["down 19 2 command", "up 19 2 command", "down 18 1 command", "up 18 1 command", "down 50 ` control"];
    app.say(&format!("{} then hold nothing", keys.join(" then ")));
    app.until_in(&tabs, "the last one before", 2);
}

#[test]
fn a_walk_that_is_left_by_another_way_still_ended_where_it_was() {
    let (mut app, tabs) = open_four("leaves");
    for (way, name) in [(None, "a key"), (Some("menu Window/Next Tab"), "the menu")] {
        app.walk_down();
        app.walk_down();
        app.until_in(&tabs, &format!("a walk, which {name} leaves"), 2);
        match way {
            Some(way) => app.say(way),
            None => app.press("20 3", "command"),
        }
        app.until_in(&tabs, "the third", 3);
        app.tap();
        app.until_in(&tabs, "where the walk ended", 2);
        app.press("21 4", "command");
        app.until_in(&tabs, "and for another one", 4);
    }
}

/// As when the keyboard goes up in Mission Control, which may tell nobody.
#[test]
fn a_control_that_goes_up_unheard_leaves_nobody_waiting() {
    let (mut app, tabs) = open_four("unheard-up");
    app.recall();
    thread::sleep(LONG_ENOUGH);
    let landed = app.folder.join("landed");
    app.say("keys echo");
    app.until_in(&tabs, "the next key finds it up", 3);
    app.say(&format!("text  $SOFYA_PANE > {}", landed.display()));
    let written = || fs::read_to_string(&landed).unwrap_or_default();
    until("and is for that window", || written().ends_with('\n'), written);
    assert_eq!(written(), "%3\n");
}

#[test]
fn a_tap_goes_to_another_machine_and_back() {
    let (mut near, _machines) = App::with_machines("recalls", &[]);
    let first = sofya_panes::name_after(Some(&near.folder));
    near.until("it opens", &[&first], 1);
    near.until_the_shell_answers();
    near.type_in("new -s garden");
    near.until("a session", &["garden"], 2);
    near.until_the_shell_answers();
    let mut app = near.beside("recaller");
    let own = sofya_panes::name_after(Some(&app.folder));
    app.until("the other opens", &[&own], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    let until_at = |app: &App, what: &str, pane: u64| {
        until(what, || app.shown() == Some(pane), || format!("{:?}, in {:?}", app.shown(), app.tabs()));
    };
    until_at(&app, "it goes there", far(1, 2));
    app.place(); // so there's a connection
    for _ in 0..2 {
        app.tap();
        until_at(&app, "this machine", 1);
        app.tap();
        until_at(&app, "and the other", far(1, 2));
    }
}
