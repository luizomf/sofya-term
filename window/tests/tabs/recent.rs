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

/// An agent works in `garden`, and its ring tells where the rows are. The user is in `barn`. Two more windows have no tab.
fn open_garden(name: &str) -> App {
    let mut app = App::open(name);
    app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
    app.until_the_shell_answers();
    app.say("focus");
    app.type_in("new -s garden");
    app.until("a session", &["garden"], 2);
    app.until_the_shell_answers();
    app.begin_agent();
    app.say("text go gone");
    app.open_tab();
    app.until_in_list("another tab", 3);
    app.until_the_shell_answers();
    app.type_in("new -s barn");
    app.until("another session", &["garden", "barn"], 4);
    app.until_the_shell_answers();
    let tab = app.until_turning("the agent works", 1)[0];
    assert!(tab[1] < 40, "{tab:?}");
    app
}

#[test]
fn a_card_says_where_it_goes_and_the_panel_stays_as_it_is() {
    let mut app = open_garden("carded");
    for panel in ["closed", "pinned", "open"] {
        let wide = match panel {
            "pinned" => {
                app.pin_panel();
                592 // the rest is the panel
            }
            "open" => {
                app.pin_panel();
                app.call_panel();
                app.say("keys gar");
                960
            }
            _ => 960,
        };
        let count = if panel == "closed" { 1 } else { 2 };
        let before = app.until_turning(panel, count);
        assert!(before[0][1] < 40, "the tab: {before:?}");
        app.recall();
        let during = app.until_turning("the card has one more", count + 1);
        assert_eq!(during[..count], before, "{panel}: nothing else moves");
        let card = during[count];
        let [left, high] = [(wide - 440) / 2, 640 / 2];
        assert!((left..left + 30).contains(&card[0]) && card[1].abs_diff(high) < 120, "{panel}: {card:?}");
        app.press("53 x", "control");
        assert_eq!(app.until_turning("Esc takes the card away", count), before, "{panel}");
        app.lift_control();
        thread::sleep(LONG_ENOUGH);
        assert_eq!((app.shown(), app.until_turning("and that's all", count)), (Some(4), before), "{panel}");
    }
    app.press("36 enter", "");
    app.until("Enter goes where the search was", &["garden", "barn"], 2);
}

/// What is new waits until the mouse is out of the panel. Any other key takes it for gone.
#[test]
fn a_row_under_the_mouse_stays_there_while_a_card_shows() {
    let mut app = open_garden("still-there");
    app.pin_panel();
    app.press("53 x", "");
    app.say("point 750 400");
    let before = app.until_turning("pinned", 2);
    app.run(&["new", "-d", "-s", "acorn", "-c", app.folder.to_str().unwrap()]);
    app.until_in_list("one that goes above", 5);
    app.run(&["respawn-window", "-t", "%5"]);
    until("it wakes", || app.list.process(5).unwrap().is_some(), String::new);
    thread::sleep(LONG_ENOUGH);
    assert_eq!(app.until_turning("the mouse is there", 2), before);
    app.recall();
    assert_eq!(app.until_turning("the card", 3)[..2], before);
    app.press("53 x", "control");
    app.lift_control();
    assert_eq!(app.until_turning("without the card", 2), before);
    app.say("keys x");
    until("and then it moves", || app.turning()[1][1] > before[1][1], String::new);
}

#[test]
fn a_click_on_the_card_goes_there_and_one_beside_it_stays() {
    let mut app = open_garden("clicked");
    let before = app.turning();
    app.recall();
    app.until_turning("the card", 2);
    app.say("click 100 300 control");
    assert_eq!(app.until_turning("the card goes", 1), before);
    app.lift_control();
    thread::sleep(LONG_ENOUGH);
    assert_eq!(app.shown(), Some(4));
    app.recall();
    let card @ [x, y] = app.until_turning("the card", 2)[1];
    app.say(&format!("click {} {y} control", x + 100));
    app.until("a click", &["garden", "barn"], 2);
    app.lift_control();
    thread::sleep(LONG_ENOUGH);
    assert!(app.shown() == Some(2) && !app.turning().contains(&card), "{:?}", app.turning());
}

#[test]
fn a_mouse_that_moves_over_the_card_chooses_and_one_that_lies_there_does_not() {
    let mut app = open_garden("moused");
    app.recall();
    let [x, y] = app.until_turning("the card", 2)[1];
    app.press("53 x", "control");
    app.lift_control();
    app.say(&format!("point {} {y}", x + 100)); // over the third row
    app.lift_control();
    let own = format!("{}-2", sofya_panes::name_after(Some(&app.folder)));
    app.recall();
    app.until_turning("the card comes under it", 2);
    app.say(&format!("point {} {y} control", x + 100));
    app.lift_control();
    app.until("the one from before", &["garden", &own], 3);
    app.recall();
    app.until_turning("once more", 2);
    app.say(&format!("point {} {y} control", x + 101));
    app.press("50 `", "shift+control");
    app.lift_control();
    app.until("a tap goes on from the row that the mouse lit", &["garden", "barn"], 4);
    app.recall();
    app.until_turning("once more", 2);
    app.say(&format!("point {} {y} control", x + 102));
    app.lift_control();
    app.until("where the mouse was", &["garden", "barn"], 2);
}

/// On a busy machine a tap may take long enough for the card, but not every time.
#[test]
fn a_quick_tap_shows_no_card() {
    let mut app = open_garden("quick");
    for (key, pane) in [("18 1", 2), ("19 2", 4)] {
        app.press(key, "command");
        app.until("back and forth between the two that have tabs", &["garden", "barn"], pane);
    }
    let own = sofya_panes::name_after(Some(&app.folder)); // it has no tab, so only the card says its name
    let drawn = |app: &App| fs::read_to_string(app.folder.join("labels")).unwrap().contains(&own);
    let is_quiet = (0..10).any(|_| {
        app.hear_labels();
        app.tap();
        thread::sleep(LONG_ENOUGH);
        !drawn(&app)
    });
    assert!(is_quiet);
    app.recall();
    until("the card", || drawn(&app), String::new);
    app.lift_control();
}

/// A Mac would show it over the card.
#[test]
fn a_ring_under_the_card_stands_still() {
    let mut app = open_garden("covered");
    app.say("size 700 400");
    app.call_panel();
    let before = app.until_turning("the panel has one", 2);
    app.recall();
    until("and then only the card", || app.turning().get(1).is_some_and(|ring| *ring != before[1]), String::new);
    assert_eq!(app.turning().len(), 2);
    app.press("53 x", "control");
    app.lift_control();
    until("and then the panel again", || app.turning() == before, String::new);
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

/// The moment after a command put a window to sleep, for as long as this lives: the list finds no server for it, and its
/// tab has heard nothing, since the link to that server only closes when it ends.
struct Unheard {
    socket: PathBuf,
    kept: PathBuf,
}

impl Unheard {
    fn of(app: &App, pane: u32) -> Self {
        let socket = app.list.place(pane).socket;
        let kept = socket.with_extension("kept");
        fs::rename(&socket, &kept).unwrap();
        assert_eq!(app.list.process(pane).unwrap(), None, "nobody finds its server");
        Self { socket, kept }
    }
}

impl Drop for Unheard {
    /// Before the app of the test ends, which puts to sleep what the list finds.
    fn drop(&mut self) {
        let _ = fs::rename(&self.kept, &self.socket);
    }
}

/// Going there would wake it again. Its tab says that it's awake, and the list knows better.
#[test]
fn a_window_that_a_command_put_to_sleep_is_no_place_to_go_before_its_tab_hears_of_it() {
    let (mut app, tabs) = open_four("unheard");
    let unheard = Unheard::of(&app, 3);
    app.say("prefix 37 L");
    app.until_in(&tabs, "the session before the one that sleeps", 2);
    drop(unheard);
    app.press("20 3", "command");
    app.until_in(&tabs, "the third, while it's awake for the list too", 3);
    app.press("21 4", "command");
    app.until_in(&tabs, "so that it's the last one used before this", 4);
    let unheard = Unheard::of(&app, 3);
    app.tap();
    app.until_in(&tabs, "the one before the one that sleeps", 2);
    app.tap();
    app.until_in(&tabs, "and back", 4);
    app.walk_up();
    app.until_in(&tabs, "a step goes past it too", 2);
    drop(unheard);
    app.walk_down();
    app.until_in(&tabs, "and there once it's awake for the list as well", 3);

    // The window used before, in a session that has three.
    for pane in [5, 6] {
        app.say("prefix 8 c");
        app.until_in(&tabs, "one more window in this session", pane);
        app.until_the_shell_answers();
    }
    let _unheard = Unheard::of(&app, 5);
    app.say("prefix 37 l");
    app.until_in(&tabs, "the one before the one that sleeps, in the session too", 3);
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

/// The same moment for a shell beside another, in a window that a tab still shows: it is no place to go, though the
/// shell where its user was last there, which stands for it, is awake for the list too.
#[test]
fn a_shell_beside_another_that_a_command_put_to_sleep_counts_before_its_tab_hears_of_it() {
    let (mut app, tabs) = open_four("unheard-beside");
    app.press("20 3", "command");
    app.until_in(&tabs, "the third", 3);
    app.press("2 d", "command");
    app.until_in(&tabs, "a shell beside it, with the keyboard", 5);
    app.until_the_shell_answers();
    app.press("21 4", "command");
    app.until_in(&tabs, "the last again", 4);
    let _unheard = Unheard::of(&app, 3);
    app.tap();
    app.until_in(&tabs, "the one before the window with both", 2);
    app.tap();
    app.until_in(&tabs, "back", 4);
    app.walk_up();
    app.until_in(&tabs, "and a step goes past it too", 2);
}

/// Going to a window wakes every shell that it shows. So the session before and the window before are none where a
/// shell sleeps beside another, as for a step and for a tap.
#[test]
fn the_session_before_and_the_window_before_are_none_where_a_shell_sleeps_beside_another() {
    let (mut app, tabs) = open_four("back-beside");
    let open_beside = |app: &mut App, pane| {
        app.press("2 d", "command");
        app.until_in(&tabs, "a shell beside it, with the keyboard", pane);
        app.until_the_shell_answers();
    };
    app.press("20 3", "command");
    app.until_in(&tabs, "the third", 3);
    open_beside(&mut app, 5);
    app.press("21 4", "command");
    app.until_in(&tabs, "the last again", 4);
    app.put_to_sleep(3);
    app.say("prefix 37 L");
    app.until_in(&tabs, "the session before the one where a shell sleeps", 2);
    assert_eq!(app.list.process(3).unwrap(), None, "which sleeps on");

    // Three windows in this session, and the one used before has two shells.
    app.say("prefix 8 c");
    app.until_in(&tabs, "one more window in this session", 6);
    app.until_the_shell_answers();
    open_beside(&mut app, 7);
    app.say("prefix 8 c");
    app.until_in(&tabs, "and another", 8);
    app.until_the_shell_answers();
    app.put_to_sleep(6);
    app.say("prefix 37 l");
    app.until_in(&tabs, "the window before the one where a shell sleeps", 2);
    assert_eq!(app.list.process(6).unwrap(), None, "which sleeps on");
}

/// The card lists windows. Inside one, the keys for its shells are the way.
#[test]
fn a_tap_goes_to_a_window_with_several_shells_by_the_one_used_last_and_never_to_the_shell_beside() {
    let mut app = App::with_two("recent-two");
    app.say("focus");
    app.say(&format!("prefix {}", split::RIGHT));
    app.until("the shell beside", &["garden"], 3);
    app.open_tab();
    app.until_at("another tab", 4);
    app.until_the_shell_answers();
    app.tap();
    app.until_at("the window before, by the shell where they were", 3);
    app.tap();
    app.until_at("and back", 4);
    app.tap();
    app.until_at("there again", 3);
    app.say(&format!("prefix {}", split::LEFT));
    app.until_at("the other shell of it", 2);
    app.tap();
    app.until_at("the window before is another one, and not the shell beside", 4);

    // Going to a window wakes every shell that it shows, and the card wakes none.
    app.put_to_sleep(3);
    app.tap();
    app.until_at("so it's left out", 1);
    thread::sleep(LONG_ENOUGH);
    assert_eq!(app.list.process(3).unwrap(), None, "and still sleeps");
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
