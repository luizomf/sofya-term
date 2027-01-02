//! Opening a shell beside another, by a key or by a command that somebody types.

use sofya_panes::{Shape, Side, Windows};

use super::{
    far::{far, until},
    split::{LEFT, RIGHT},
    *,
};

pub const SPLIT: (&str, &str) = ("2 d", "command");
const SPLIT_DOWN: (&str, &str) = ("2 d", "shift+command");

/// Each window of the list, with `|` between two side by side, and `-` between two of which one is below.
fn drawn(list: &List) -> Vec<String> {
    fn draw(shape: &Shape) -> String {
        match shape {
            Shape::One(number) => number.to_string(),
            Shape::Two(two) => {
                let between = if two.down { "-" } else { "|" };
                format!("({} {between} {})", draw(&two.first), draw(&two.second))
            }
        }
    }
    let (panes, splits) = list.read_windows().unwrap();
    Windows::of(&panes, &splits).iter().map(|window| draw(&window.shape)).collect()
}

pub fn until_drawn(list: &List, what: &str, wanted: &[&str]) {
    until(what, || drawn(list) == wanted, || format!("{:?}", drawn(list)));
}

impl App {
    /// Takes the header that is here to another place, and lets it go.
    fn carry(&mut self, from: [u32; 2], to: [u32; 2]) {
        self.lift(from, to);
        self.say(&format!("release {} {}", to[0], to[1]));
    }

    fn lift(&mut self, [x, y]: [u32; 2], to: [u32; 2]) {
        self.say(&format!("grab {x} {y}"));
        self.say(&format!("drag {} {}", x + 10, y + 10));
        self.say(&format!("drag {} {}", to[0], to[1]));
    }

    pub(super) fn until_at(&self, what: &str, pane: u64) {
        until(what, || self.shown() == Some(pane), || format!("{:?}", self.shown()));
    }

    /// Puts one shell to sleep with the command, as nothing in the app does for one of several. The app hears of it by
    /// its link, a moment after the list knows, and a key that wakes nothing asks the list too.
    pub(super) fn put_to_sleep(&self, pane: u32) {
        self.run(&["sleep-window", "-t", &format!("%{pane}")]);
        until("it sleeps", || self.list.process(pane).unwrap().is_none(), String::new);
    }
}

/// On many keyboards the quote only comes with a space, and then as text, with no key.
#[test]
fn after_control_b_a_character_that_comes_composed_is_its_key_and_is_typed_nowhere() {
    let mut app = App::open("composed-key");
    app.until_the_shell_answers();
    let typed = app.write_down("typed");
    let mut wanted = String::new();
    app.hear_labels();
    for (accent, composed) in
        [("'", "'"), ("\u{2c6}", "^"), ("\u{2dc}", "~"), ("`", "`"), ("\u{b4}", "\u{e9}"), ("\"", "\"x")]
    {
        app.press("11 b", "control");
        app.say(&format!("compose {accent}"));
        app.until_composing("yes", accent);
        app.say(&format!("insert {composed}"));
        app.until_composing("no", composed);
        app.say("keys c"); // only a letter again, and no command
        wanted += "cend\n";
        app.until_written(&typed, &wanted);
    }
    app.until_it_says("Control B has nothing on that key");
    until_drawn(&app.list, "none of them means anything", &["1"]);
    app.say("compose \u{b4}");
    app.say("insert \u{e9}");
    wanted += "\u{e9}end\n";
    app.until_written(&typed, &wanted);

    app.press("11 b", "control");
    app.say("compose \"");
    app.say("insert \"");
    until_drawn(&app.list, "the quote opens one below", &["(1 - 2)"]);
    assert_eq!(app.who(), "%2");
    assert_eq!(fs::read_to_string(&typed).unwrap(), wanted, "the other heard nothing of it");
}

/// What is typed right after the key is for the new one.
#[test]
fn a_key_opens_a_shell_beside_or_below_in_the_same_folder_and_goes_there() {
    let mut app = App::open("key-splits");
    let own = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&own], 1);
    app.until_the_shell_answers();
    let [lines, whole] = app.size();
    let deep = app.folder.join("deep");
    fs::create_dir(&deep).unwrap();
    app.say(&format!("text cd {}", deep.display()));
    app.until_folder(1, &deep);

    app.press(SPLIT.0, SPLIT.1);
    assert_eq!(app.who(), "%2");
    app.until_folder(2, &deep);
    until_drawn(&app.list, "side by side", &["(1 | 2)"]);
    let [same, half] = app.size();
    assert!(same.abs_diff(lines) <= 4 && half < whole / 2, "{same} and {half}, of {lines} and {whole}");
    app.press(SPLIT_DOWN.0, SPLIT_DOWN.1);
    assert_eq!(app.who(), "%3");
    until_drawn(&app.list, "below the one in front", &["(1 | (2 - 3))"]);
    assert!(app.size()[0] < lines / 2);
    assert_eq!(app.tabs(), [own], "all in one tab");

    app.press(LEFT, "option+command");
    app.until_at("to the left", 1);
    app.press(RIGHT, "option+command");
    app.until_at("and to where they were last", 3);

    app.say("prefix 18 ! shift");
    until_drawn(&app.list, "it's a window of its own", &["(1 | 2)", "3"]);
    assert_eq!(app.who(), "%3");
    app.say("prefix 23 % shift");
    assert_eq!(app.who(), "%4");
    app.say("prefix 6 z");
    until("all the room", || app.size()[1] > half, || "it has no more than before".into());
    app.say("prefix 39 \" shift");
    assert_eq!(app.who(), "%5");
    until_drawn(&app.list, "the keys of tmux", &["(1 | 2)", "(3 | (4 - 5))"]);
}

/// Programs had these keys before there was anything to go to.
#[test]
fn the_arrows_that_go_to_another_shell_are_for_the_program_while_there_is_none() {
    let mut app = App::open("arrow-alone");
    app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
    app.until_the_shell_answers();
    let said = app.folder.join("said");
    app.say(&format!(r"text printf '\033[>1u'; cat -vu > {}", said.display())); // or no such key has a code
    until("cat runs", || said.exists(), String::new);
    app.press(LEFT, "option+command");
    app.press("36 enter", "");
    let words = || fs::read_to_string(&said).unwrap();
    until("the key", || words().contains("^["), words);

    // With others this one does its work once, however long it's held.
    app.say("down 36 enter shift+command then again 36 enter shift+command then again 36 enter shift+command");
    app.say("up 36 enter shift+command");
    app.press("36 enter", "");
    until("all of a key that is held", || words().matches("13;10u").count() == 3, words);
}

/// One press closes one shell, however long the key is held.
#[test]
fn a_key_that_is_held_closes_no_shell_after_the_first() {
    let app = &mut App::with_two("held-close");
    app.press(SPLIT_DOWN.0, SPLIT_DOWN.1);
    until_drawn(&app.list, "three", &["((2 - 4) | 3)", "1"]);
    app.until_at("the new one", 4);
    app.until_the_shell_answers();
    app.say("down 13 w command then again 13 w command then again 13 w command then up 13 w command");
    until_drawn(&app.list, "one closes", &["(2 | 3)", "1"]);
    thread::sleep(Duration::from_millis(500)); // for what must not come
    until_drawn(&app.list, "and only that", &["(2 | 3)", "1"]);

    // A keyboard waits before it repeats, and by then the other may be alone.
    app.press("17 t", "command");
    app.until_at("another tab", 5);
    app.until_the_shell_answers();
    app.press(SPLIT.0, SPLIT.1);
    app.until_at("with two", 6);
    app.until_the_shell_answers();
    let tabs = app.tabs();
    app.say("down 13 w command");
    app.until_list("one of two closes", &[1, 2, 3, 5]);
    app.until_at("and the other is alone", 5);
    thread::sleep(Duration::from_millis(300));
    app.say("again 13 w command then again 13 w command then up 13 w command");
    thread::sleep(Duration::from_millis(500)); // for what must not come
    assert_eq!((app.list(), app.tabs()), (vec![1, 2, 3, 5], tabs), "it stays, and so does its tab");
    app.press("13 w", "command");
    app.until_list("until somebody presses it again", &[1, 2, 3]);

    // A hand may let go of Command first. What is left of the key is no letter for the shell that stays.
    app.until_at("the first two", 2);
    app.say("down 13 w command");
    until_drawn(&app.list, "one leaves", &["3", "2", "1"]);
    app.until_at("the other is alone", 3);
    thread::sleep(Duration::from_millis(300));
    app.say("again 13 w then again 13 w then up 13 w");
    assert_eq!(app.who(), "%3", "which has none of it in its line");
}

#[test]
fn a_key_that_closes_a_tab_ends_no_shell_of_the_split_one_that_comes_to_the_front() {
    let mut app = App::with_two("held-over-two");
    app.press("17 t", "command");
    app.until_at("a tab with one", 4);
    app.until_the_shell_answers();
    app.say("down 13 w command");
    app.until_list("it closes", &[1, 2, 3]);
    until("the split one is in front", || matches!(app.shown(), Some(2 | 3)), || format!("{:?}", app.shown()));
    thread::sleep(Duration::from_millis(300)); // a keyboard waits before it repeats
    app.say("again 13 w command then again 13 w command then up 13 w command");
    thread::sleep(Duration::from_millis(500)); // for what must not come
    until_drawn(&app.list, "nothing of it", &["(2 | 3)", "1"]);
    app.press("13 w", "command");
    until("a new press closes one", || drawn(&app.list).len() == 3, || format!("{:?}", drawn(&app.list)));
}

/// There it would take the keys of whoever types.
#[test]
fn a_split_by_a_script_leaves_the_keyboard_where_it_was_and_one_that_a_person_types_takes_it() {
    let mut app = App::with_two("script-splits");
    app.run_in(Some(2), &["split-window", "-h", "cat"]);
    until_drawn(&app.list, "a third", &["((2 | 4) | 3)", "1"]);
    app.until_awake("which runs", &[1, 2, 3, 4]);
    thread::sleep(Duration::from_millis(500));
    app.run_in(Some(4), &["break-pane"]);
    until_drawn(&app.list, "out of it", &["(2 | 3)", "4", "1"]);
    app.run_in(Some(4), &["join-pane", "-h", "-t", "%2"]);
    until_drawn(&app.list, "and back", &["((2 | 4) | 3)", "1"]);
    thread::sleep(Duration::from_millis(500));
    assert_eq!((app.shown(), app.who().as_str()), (Some(2), "%2"));

    app.type_in("split-window");
    app.until_at("with the keyboard", 5);
    assert_eq!(app.who(), "%5");
    until_drawn(&app.list, "below it", &["(((2 - 5) | 4) | 3)", "1"]);
    app.run(&["split-window", "-d", "-h", "-t", "%2", "cat"]);
    app.until_awake("another above it", &[1, 2, 3, 4, 5, 6]);
    until_drawn(&app.list, "which nobody used", &["((((2 | 6) - 5) | 4) | 3)", "1"]);
    app.type_in("select-pane -U");
    app.until_at("the last one used above it", 2);
    app.run(&["kill-pane", "-t", "%6"]);
    app.until_the_shell_answers();
    app.type_in("break-pane");
    until_drawn(&app.list, "a window of its own", &["((5 | 4) | 3)", "2", "1"]);
    app.until_at("and the keyboard goes with it", 2);
    app.until_the_shell_answers();
    app.type_in("join-pane -hb -t %3");
    until_drawn(&app.list, "and back", &["((5 | 4) | (2 | 3))", "1"]);
    assert_eq!(app.who(), "%2");
}

#[test]
fn a_key_opens_a_shell_beside_one_of_another_machine() {
    let (mut app, machines) = App::with_machines("key-splits-there", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    app.place();
    app.press(SPLIT.0, SPLIT.1);
    app.until_panes("with the keyboard", &[1, far(1, 2)]);
    assert_eq!(app.place(), there.home());
    until_drawn(&there.list, "there too", &["(1 | 2)"]);
    for (part, x) in [("grab", 480), ("drag", 600), ("drag", 700), ("release", 700)] {
        app.say(&format!("{part} {x} 300"));
    }
    let moved = || share(&there.list).is_some_and(|share| share > 0.7);
    until("the line goes with the mouse", moved, || format!("{:?}", share(&there.list)));
    let narrow = app.size()[1];
    app.carry([800, 40], [300, 320]);
    until_drawn(&there.list, "they change places", &["(2 | 1)"]);
    until("here too, a moment later", || app.size()[1] > narrow, String::new);
    app.carry([300, 40], [480, 628]);
    until_drawn(&there.list, "one goes below", &["(1 - 2)"]);
    app.say("prefix 18 ! shift");
    until_drawn(&there.list, "a window of its own", &["1", "2"]);
    app.until_panes("which is still in front", &[1, far(1, 2)]);
    assert_eq!(app.place(), there.home());
}

/// A shell of a few columns is of no use to anybody.
#[test]
fn a_key_opens_nothing_where_there_is_no_room() {
    let mut app = App::with_two("no-room");
    for _ in 0..14 {
        app.split(2, Side::Down);
    }
    let all = app.list();
    thread::sleep(Duration::from_millis(300));
    app.press(SPLIT_DOWN.0, SPLIT_DOWN.1);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(app.list(), all);
}

/// How much of the room the first of two has.
fn share(list: &List) -> Option<f64> {
    let (panes, splits) = list.read_windows().unwrap();
    Windows::of(&panes, &splits).iter().find_map(|window| match &window.shape {
        Shape::Two(two) => Some(two.share),
        Shape::One(_) => None,
    })
}

/// The window is 960 by 640, and the header comes when the mouse is above the first row.
#[test]
fn the_header_of_a_shell_splits_it_gives_it_all_the_room_and_closes_it_wherever_the_keyboard_is() {
    let mut app = App::with_two("header");
    assert_eq!(app.shown(), Some(2));
    let [_, half] = app.size();
    app.say("click 839 16");
    until_drawn(&app.list, "beside the one at the right", &["(2 | (3 | 4))", "1"]);
    app.until_at("where the keyboard is now", 4);
    app.until_the_shell_answers();

    app.say("click 423 16");
    app.until_at("the one at the left", 2);
    until("has all the room", || app.size()[1] > 2 * half, String::new);
    app.say("click 899 16");
    until("and gives it back", || app.size()[1] == half, String::new);
    app.say("click 393 16");
    until_drawn(&app.list, "one below it", &["((2 - 5) | (3 | 4))", "1"]);
    app.until_at("in front", 5);
    app.until_the_shell_answers();

    app.say("click 929 300");
    app.until_at("a click in another, far from its header", 4);
    app.say("click 929 31");
    assert!(app.size()[0] > 0, "the first row is of the shell, and no button is there");
    app.say("click 760 16");
    assert!(app.size()[0] > 0, "what is typed takes the header away from over it");
    app.say("click 929 31");
    app.say("click 200 16");
    app.say("click 929 31"); // straight from the header of another
    thread::sleep(Duration::from_millis(300)); // for what must not come
    until_drawn(&app.list, "all are there", &["((2 - 5) | (3 | 4))", "1"]);
    app.say("grab 929 16");
    app.say("drag 929 300");
    app.say("release 929 300");
    thread::sleep(Duration::from_millis(300));
    until_drawn(&app.list, "its user thought again", &["((2 - 5) | (3 | 4))", "1"]);
    app.say("click 929 16");
    until_drawn(&app.list, "it only waited, so it ends", &["((2 - 5) | 3)", "1"]);
}

#[test]
fn keys_move_the_line_beside_a_shell_and_give_all_the_same_room() {
    let mut app = App::with_two("line-keys");
    app.press(SPLIT.0, SPLIT.1);
    until_drawn(&app.list, "three across", &["((2 | 4) | 3)", "1"]);
    app.until_at("the one in the middle", 4);
    app.until_the_shell_answers();
    let widths = |list: &List| {
        let (panes, splits) = list.read_windows().unwrap();
        let shape = Windows::of(&panes, &splits).iter().map(|window| window.shape.places()).max_by_key(Vec::len);
        shape.unwrap().into_iter().map(|(_, [(_, wide), _])| wide).collect::<Vec<_>>()
    };
    let is_about =
        |list: &List, wanted: [f64; 3]| widths(list).iter().zip(wanted).all(|(wide, one)| (wide - one).abs() < 0.01);
    assert!(is_about(&app.list, [0.25, 0.25, 0.5]), "{:?}", widths(&app.list));

    app.press("24 =", "control+command");
    until("all the same", || is_about(&app.list, [1.0 / 3.0; 3]), || format!("{:?}", widths(&app.list)));
    let before = (app.size(), widths(&app.list));
    app.press(RIGHT, "control+command");
    until("the one after it goes right", || widths(&app.list)[1] > before.1[1], || format!("{:?}", widths(&app.list)));
    // It shares what comes with the one at its left.
    until("the shell hears", || app.size()[1] > before.0[1], || format!("{before:?}"));
    app.press(LEFT, "control+command");
    until("and left", || app.size()[1] == before.0[1], || format!("{before:?}"));
    app.press("126 \u{f700}", "control+command");
    thread::sleep(Duration::from_millis(300)); // for what must not come
    assert_eq!(app.size(), before.0, "nothing is above it");
}

/// Nothing is written before the button is up, and nothing at all if one of them ends before that.
#[test]
fn the_line_between_two_goes_with_the_mouse_and_stays_where_it_is_left() {
    let mut app = App::with_two("line");
    let [_, half] = app.size();
    app.say("grab 480 300");
    app.say("drag 620 300");
    until("the shell hears at once", || app.size()[1] > half, String::new);
    assert_eq!(share(&app.list), Some(0.5), "but not the list yet");
    let moved = app.size();
    app.run(&["rename-window", "-t", "%1", "notes"]);
    thread::sleep(Duration::from_millis(500)); // for what must not come
    assert_eq!(app.size(), moved, "something else changes in the list, and the line stays in the hand");
    app.press("53 \u{1b}", "");
    until("Escape puts it back", || app.size()[1] == half, String::new);
    app.say("release 620 300");
    app.say("grab 480 300");
    assert_eq!(share(&app.list), Some(0.5));
    app.say("drag 700 320");
    app.say("release 700 320");
    until(
        "where it is left",
        || share(&app.list).is_some_and(|share| share > 0.7),
        || format!("{:?}", share(&app.list)),
    );
    let wide = app.size();
    app.say("click 300 300");
    assert_eq!(app.size(), wide);

    app.say("grab 700 300");
    app.say("drag 480 300");
    until("narrower", || app.size()[1] < wide[1], String::new);
    app.run(&["kill-pane", "-t", "%3"]);
    until_drawn(&app.list, "alone", &["2", "1"]);
    app.say("drag 300 300");
    app.say("release 300 300");
    until("with all the room", || app.size()[1] > wide[1], String::new);
    until_drawn(&app.list, "and the list is as it was", &["2", "1"]);
}

/// As the area that lights up says: below another, in its place, or along a whole side of the window.
#[test]
fn a_shell_goes_by_its_header_to_where_it_is_let_go_and_nowhere_if_its_user_gives_up() {
    let mut app = App::with_two("carried");
    app.press(SPLIT_DOWN.0, SPLIT_DOWN.1);
    until_drawn(&app.list, "below the left one", &["((2 - 4) | 3)", "1"]);
    app.until_at("the new one", 4);
    app.until_the_shell_answers();

    app.lift([100, 320], [720, 540]);
    thread::sleep(Duration::from_millis(200)); // for what must not come
    until_drawn(&app.list, "nothing moves before it's let go", &["((2 - 4) | 3)", "1"]);
    app.say("release 720 540");
    until_drawn(&app.list, "below the other", &["(2 | (3 - 4))", "1"]);
    app.until_at("with the keyboard", 4);

    app.carry([700, 320], [240, 310]);
    until_drawn(&app.list, "they change places", &["(4 | (3 - 2))", "1"]);
    app.until_at("and the keyboard goes along", 4);

    app.lift([100, 18], [720, 540]);
    app.press("53 \u{1b}", "");
    app.say("release 720 540");
    assert!(app.size()[0] > 0, "the key is not for the program");
    until_drawn(&app.list, "it stays", &["(4 | (3 - 2))", "1"]);
    app.carry([100, 18], [300, 300]);
    until_drawn(&app.list, "over itself it stays too", &["(4 | (3 - 2))", "1"]);

    app.carry([100, 18], [480, 602]);
    until_drawn(&app.list, "along the whole window", &["((3 - 2) - 4)", "1"]);

    app.lift([100, 420], [480, 30]);
    app.list.kill(4).unwrap();
    until_drawn(&app.list, "it ends on the way", &["(3 - 2)", "1"]);
    app.say("drag 300 30");
    app.say("release 300 30");
    thread::sleep(Duration::from_millis(200));
    until_drawn(&app.list, "and the others stay", &["(3 - 2)", "1"]);
}

/// All shells get another size then, in the middle of it.
#[test]
fn the_status_line_hides_while_the_mouse_has_a_shell_or_a_line_and_that_goes_on() {
    let mut app = App::with_two("status-held");
    let [rows, half] = app.size();
    app.say("grab 480 300");
    app.say("drag 620 300");
    until("the line moves", || app.size()[1] > half, String::new);
    app.run(&["set", "-g", "status", "off"]);
    app.until_lines("a row more", rows + 1);
    app.say("drag 700 320");
    app.say("release 700 320");
    until("it stays", || share(&app.list).is_some_and(|share| share > 0.7), || format!("{:?}", share(&app.list)));

    app.lift([100, 18], [800, 300]);
    app.run(&["set", "-g", "status", "on"]);
    app.until_lines("a row less", rows);
    app.say("release 800 300");
    until_drawn(&app.list, "they change places", &["(3 | 2)", "1"]);
}

/// A tab is a session, so each of these takes the shell to another one. With two tabs, each has half of the row.
#[test]
fn a_shell_goes_to_another_tab_or_to_one_of_its_own() {
    let mut app = App::with_two("to-a-tab");
    app.press("17 t", "command");
    app.until_at("another tab", 4);
    app.until_the_shell_answers();
    let own = app.tabs()[1].clone();
    app.say("click 240 15");
    app.until_at("the first again", 2);

    app.lift([700, 40], [720, 15]);
    app.press("53 \u{1b}", "");
    app.say("release 720 15");
    thread::sleep(Duration::from_millis(200)); // for what must not come
    until_drawn(&app.list, "its user gave up", &["(2 | 3)", "1", "4"]);
    app.carry([700, 40], [720, 15]);
    until_drawn(&app.list, "at the right there", &["2", "1", "(4 | 3)"]);
    app.until("with the keyboard", &["garden", &own], 3);

    app.lift([700, 40], [240, 15]);
    app.until_at("after a while that tab opens", 2);
    app.press("53 \u{1b}", "");
    app.until_at("and its user thinks again", 3);
    app.say("release 240 15");
    app.lift([700, 40], [240, 15]);
    app.until_at("it opens", 2);
    app.say("drag 720 15");
    app.until_at("and so does its own", 3);
    app.say("drag 240 15");
    app.until_at("and the other again", 2);
    app.say("drag 720 15");
    app.press("53 \u{1b}", "");
    app.say("release 720 15");
    app.until_at("where it was", 3);
    until_drawn(&app.list, "nothing changes", &["2", "1", "(4 | 3)"]);
    app.lift([700, 40], [240, 15]);
    app.until_at("it opens again", 2);
    app.say("drag 480 560");
    app.say("release 480 560");
    until_drawn(&app.list, "below the one that is alone", &["(2 - 3)", "1", "4"]);
    app.until("and there is the keyboard", &["garden", &own], 3);

    app.carry([700, 332], [480, 15]);
    app.until_tabs("a tab between the two", &["garden", &format!("{own}-2"), &own]);
    app.until_at("with it", 3);
    until_drawn(&app.list, "all alone", &["2", "1", "4", "3"]);
}

/// A later version may write which are split in a way that this one doesn't know.
const LATER: &str = r#"{"windows":[{"shape":{"tabs":[2,3]}}]}"#;

/// For a while after the mouse moved, the rows at the edges keep their places, so that nobody clicks on one that just
/// came there: see `still.rs`. A press goes to what they show, and a fast run pressed before they changed.
fn rest_the_mouse() {
    thread::sleep(Duration::from_millis(400)); // that while is 300, for a mouse that isn't on one of them
}

pub fn spoil(list: &List) {
    let file = list.folder().join("splits");
    let _ = fs::remove_file(file.with_extension("unread"));
    sofya_panes::replace(&file, LATER.as_bytes()).unwrap(); // the app watches the folder, where any build renames one
}

pub fn until_kept(list: &List) {
    let old = || fs::read_to_string(list.folder().join("splits.unread")).unwrap_or_default();
    until("the old one is kept", || old() == LATER, old);
}

/// Otherwise nobody could split a window until they found the file and deleted it.
#[test]
fn whoever_splits_or_carries_a_shell_begins_again_a_file_that_makes_no_sense() {
    let mut app = App::with_two("splits-unread");
    let half = app.size()[1];
    spoil(&app.list);
    until_drawn(&app.list, "each is alone", &["2", "3", "1"]);
    until("it has all the room", || app.size()[1] > half * 3 / 2, String::new);
    let whole = app.size();
    let until_alone = |app: &mut App| until("all the room again", || app.size() == whole, String::new);
    app.until_at("the one in front stays", 2);
    app.until_the_shell_answers();
    app.press(SPLIT.0, SPLIT.1);
    until_drawn(&app.list, "a key splits", &["(2 | 4)", "3", "1"]);
    until_kept(&app.list);
    app.until_at("with the keyboard", 4);

    spoil(&app.list);
    until_drawn(&app.list, "alone again", &["2", "4", "3", "1"]);
    until_alone(&mut app);
    app.until_the_shell_answers();
    app.say("grab 40 628");
    app.until_at("what was pressed", 2);
    for to in ["40 400", "480 590"] {
        app.say(&format!("drag {to}"));
    }
    app.say("release 480 590");
    until_drawn(&app.list, "the mouse takes one beside another", &["(4 - 2)", "3", "1"]);
    until_kept(&app.list);

    spoil(&app.list);
    until_drawn(&app.list, "and again", &["2", "4", "3", "1"]);
    until_alone(&mut app);
    app.until_the_shell_answers();
    rest_the_mouse();
    app.say("grab 40 628");
    app.until_at("what was pressed, which is first once the mouse has rested", 2);
    for to in ["40 400", "800 15"] {
        app.say(&format!("drag {to}"));
    }
    app.say("release 800 15");
    until("a tab of its own", || app.tabs().len() == 2, || format!("{:?}", app.tabs()));
    until_kept(&app.list);
}

#[test]
fn a_window_goes_along_the_row_below_with_the_mouse_even_in_one_far_move() {
    let mut app = App::with_two("row-drag");
    app.say("prefix 8 c");
    app.until("another window", &["garden"], 4);
    app.until_the_shell_answers();
    until_drawn(&app.list, "two windows", &["(2 | 3)", "4", "1"]);
    app.say("grab 40 628");
    app.say("drag 260 628");
    app.say("release 260 628");
    until_drawn(&app.list, "the first is after the second", &["4", "(2 | 3)", "1"]);
}

/// The row of windows keeps its places while the mouse is on its way there. A press gets what is on the screen then, and
/// not what comes next. It also shows what waited, with another window under the mouse, and is a click all the same.
#[test]
fn a_press_while_the_row_below_keeps_its_places_gets_the_window_that_is_there_and_moves_none() {
    let mut app = App::with_two("row-waits");
    app.say("prefix 8 c");
    app.until("another window", &["garden"], 4);
    app.until_the_shell_answers();
    app.say("click 40 628");
    app.until_at("the first", 2);
    app.until_the_shell_answers();
    until_drawn(&app.list, "the second place is of the other window", &["(2 | 3)", "4", "1"]);

    let half = app.size()[1];
    spoil(&app.list);
    let mut moves = (130..140).cycle();
    let mut is_alone = || {
        app.say(&format!("point {} 628", moves.next().unwrap())); // on the second all the time
        app.size()[1] > half * 3 / 2
    };
    until("the app knows that each is alone", &mut is_alone, String::new);
    until_drawn(&app.list, "the second place will be of what was beside", &["2", "3", "4", "1"]);
    app.say("grab 130 628");
    app.until_at("what was there when it was pressed", 4);
    app.say("drag 131 628"); // no hand is still
    app.say("release 131 628");
    thread::sleep(Duration::from_millis(500)); // for what must not come
    until_drawn(&app.list, "each stays where it was", &["2", "3", "4", "1"]);

    app.say("point 300 300");
    rest_the_mouse();
    app.say("click 130 628");
    app.until_at("and now what came there", 3);
}

#[test]
fn whoever_splits_on_another_machine_begins_its_file_again_too() {
    let (mut app, machines) = App::with_machines("splits-unread-there", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    app.place();
    app.press(SPLIT.0, SPLIT.1);
    app.until_at("two of them", far(1, 2));
    app.place();
    let half = app.size()[1];

    // Each is alone here too, or the next split would take one away from beside the others.
    spoil(&there.list);
    until("it has all the room", || app.size()[1] > half * 3 / 2, String::new);
    let whole = app.size();
    let until_alone = |app: &mut App| until("all the room again", || app.size() == whole, String::new);
    app.press(SPLIT.0, SPLIT.1);
    app.until_at("with the keyboard", far(1, 3));
    until_drawn(&there.list, "there too", &["1", "(2 | 3)"]);
    until_kept(&there.list);
    app.place();

    spoil(&there.list);
    until_alone(&mut app);
    app.say("grab 40 628");
    app.until_at("what was pressed", far(1, 1));
    for to in ["40 400", "480 590"] {
        app.say(&format!("drag {to}"));
    }
    app.say("release 480 590");
    until_drawn(&there.list, "the mouse takes one beside another", &["2", "(3 - 1)"]);
    until_kept(&there.list);
    app.place();

    spoil(&there.list);
    until_alone(&mut app);
    rest_the_mouse();
    app.say("grab 40 628");
    app.until_at("what was pressed, which is first once the mouse has rested", far(1, 2));
    for to in ["40 400", "955 15"] {
        app.say(&format!("drag {to}"));
    }
    app.say("release 955 15");
    until("a tab of its own", || app.tabs().len() == 3, || format!("{:?}", app.tabs()));
    until_kept(&there.list);
}

/// Over its own tab there's nowhere else to go, also when that is the only one and has all the row.
#[test]
fn a_shell_gets_a_tab_of_its_own_after_the_one_where_it_is_or_before_it() {
    let mut app = App::with_two("own-tab");
    app.carry([700, 18], [300, 15]);
    until("a tab after it", || app.tabs().len() == 2, || format!("{:?}", app.tabs()));
    assert_eq!(app.tabs()[0], "garden", "what was there stays where it was");
    app.until_at("with it", 3);
    until_drawn(&app.list, "both alone", &["2", "1", "3"]);

    let mut app = App::with_two("own-tab-before");
    app.carry([700, 18], [6, 15]);
    until("a tab before it", || app.tabs().len() == 2, || format!("{:?}", app.tabs()));
    assert_eq!(app.tabs()[1], "garden", "its end is before it");
}

/// With two tabs, each has half of the row.
#[test]
fn the_only_shell_of_a_tab_goes_by_that_tab_to_a_place_beside_others() {
    let mut app = App::with_two("pulled-tab");
    app.press("17 t", "command");
    app.until_at("another tab", 4);
    app.until_the_shell_answers();
    let own = app.tabs()[1].clone();
    let apart = ["(2 | 3)", "1", "4"];

    app.say("click 240 15");
    app.until_at("the first again", 2);
    app.say("grab 720 15");
    app.until_at("what was pressed", 4);
    app.say("drag 725 40");
    app.until_at("it's still a tab", 4);
    app.say("drag 720 300");
    app.until_at("out of the row, what was there before shows below it", 2);
    app.press("53 \u{1b}", "");
    app.until_at("its user gave up", 4);
    app.say("release 720 300");
    until_drawn(&app.list, "nothing changes", &apart);

    app.say("grab 720 15");
    app.say("drag 720 300");
    app.say("drag 10 15");
    app.say("release 10 15");
    app.until_tabs("it only moves among the tabs", &[&own, "garden"]);
    app.until_at("and is in front", 4);
    until_drawn(&app.list, "and nothing else changes", &apart);

    app.say("click 720 15");
    app.until_at("the one with two", 2);
    app.say("grab 720 15");
    app.say("drag 720 300");
    app.say("drag 240 300");
    app.until_tabs("a tab with several only goes along the row", &["garden", &own]);
    app.say("release 240 300");
    until_drawn(&app.list, "with all of them", &apart);

    app.say("grab 720 15");
    app.say("drag 720 300");
    app.until_at("over the other", 2);
    app.say("drag 480 602");
    app.say("release 480 602");
    until_drawn(&app.list, "below both", &["((2 | 3) - 4)", "1"]);
    app.until("in their tab, with the keyboard", &["garden"], 4);
}

#[test]
fn a_terminal_that_was_behind_a_tab_comes_back_when_the_shell_of_that_goes_by_it_elsewhere() {
    let mut app = App::with_two("pulled-behind");
    app.press("17 t", "command");
    app.until_at("another tab", 4);
    app.until_the_shell_answers();
    let own = app.tabs()[1].clone();
    app.run(&["new", "-d", "-s", "shed"]);
    app.type_in("a -t shed");
    app.until("another session in it", &["garden", "shed"], 5);
    app.until_the_shell_answers();
    app.list.change(|panes| panes.iter_mut().for_each(|pane| pane.kept = false)).unwrap();

    app.say("click 240 15");
    app.until_at("the first", 2);
    app.say("grab 720 15");
    app.say("drag 720 300");
    app.until_at("over it", 2);
    app.say("drag 480 602");
    app.say("release 480 602");
    until_drawn(&app.list, "below both", &["((2 | 3) - 5)", "1", "4"]);
    app.until("and its terminal is back", &["garden", &own], 5);
    app.until_awake("nothing ended", &[1, 2, 3, 4, 5]);
    let kept = |pane: u32| app.list.read().unwrap().iter().any(|one| one.number == pane && one.kept);
    assert!(kept(5) && !kept(3), "its user gave it a name");
}

#[test]
fn the_only_shell_of_a_window_goes_by_the_row_below_to_a_place_beside_others() {
    let mut app = App::with_two("pulled-window");
    app.say("prefix 8 c");
    app.until("another window", &["garden"], 4);
    app.until_the_shell_answers();
    app.say("click 40 628");
    app.until_at("the first", 2);

    app.say("grab 130 628");
    app.until_at("what was pressed", 4);
    app.say("drag 130 400");
    app.until_at("out of the row, what was there before shows", 2);
    app.press("53 \u{1b}", "");
    app.until_at("its user gave up", 4);
    app.say("release 130 400");
    until_drawn(&app.list, "nothing changes", &["(2 | 3)", "4", "1"]);

    // It was there already, so the one used before it shows.
    app.say("grab 130 628");
    app.say("drag 130 400");
    app.until_at("the other", 2);
    app.say("drag 480 590");
    app.say("release 480 590");
    until_drawn(&app.list, "below both", &["((2 | 3) - 4)", "1"]);
    app.until_at("with the keyboard", 4);
}

/// What shows behind a shell that the mouse carries is the window used before, and showing a window wakes its shells.
#[test]
fn a_window_where_a_shell_sleeps_shows_behind_no_shell_that_the_mouse_carries() {
    let mut app = App::with_two("pulled-asleep");
    app.say("prefix 8 c");
    app.until("another window", &["garden"], 4);
    app.until_the_shell_answers();
    app.put_to_sleep(3);
    app.say("grab 130 628");
    app.say("drag 130 400");
    app.say("drag 480 590");
    app.say("release 480 590");
    // Whatever that did is done when the next thing is.
    app.say("prefix 8 c");
    app.until("one more window, after all of that", &["garden"], 5);
    until_drawn(&app.list, "it went nowhere", &["(2 | 3)", "4", "5", "1"]);
    assert_eq!(app.list.process(3).unwrap(), None, "and the one that sleeps does so still");
}

/// Only a command can take the last one of a session.
#[test]
fn a_tab_whose_session_was_emptied_goes_back_to_its_terminal_or_goes() {
    let mut app = App::with_two("emptied");
    app.press("17 t", "command");
    app.until_at("another tab", 4);
    app.until_the_shell_answers();
    app.run(&["join-pane", "-d", "-h", "-s", "%4", "-t", "%3"]);
    until_drawn(&app.list, "all in one", &["(2 | (3 | 4))", "1"]);
    app.until_tabs("one tab for it", &["garden"]);
    app.until_awake("and nothing ended", &[1, 2, 3, 4]);

    app.press("17 t", "command");
    app.until_at("another again", 5);
    app.until_the_shell_answers();
    app.say("click 240 15");
    until("the first", || app.shown() != Some(5), || format!("{:?}", app.shown()));
    for pane in ["%2", "%3", "%4"] {
        app.run(&["join-pane", "-d", "-h", "-f", "-s", pane, "-t", "%5"]);
    }
    until("all there", || drawn(&app.list).len() == 2, || format!("{:?}", drawn(&app.list)));
    app.until_at("the terminal where somebody typed the way here", 1);
    assert_eq!(app.tabs().len(), 2);
    app.until_awake("and nothing ended", &[1, 2, 3, 4, 5]);

    app.list.alone(4).unwrap().unwrap();
    app.list.change(|panes| panes.iter_mut().for_each(|pane| pane.kept = false)).unwrap(); // as if it was carried
    thread::sleep(Duration::from_millis(500)); // the app hears of it, and nothing of that shows
    app.press("13 w", "command");
    app.until_awake("its tab is closed", &[2, 3, 4, 5]);
    thread::sleep(Duration::from_millis(500)); // for what must not come
    app.until_awake("what went on from there isn't of that tab any more", &[2, 3, 4, 5]);
}

/// The two may be in different windows of the app.
#[test]
fn a_session_never_has_two_tabs_even_in_two_windows() {
    let mut app = App::with_two("two-windows");
    app.press("45 n", "command");
    app.until_awake("a window of its own", &[1, 2, 3, 4]);
    app.until_the_shell_answers();
    for pane in ["%2", "%3"] {
        app.run(&["join-pane", "-d", "-h", "-s", pane, "-t", "%4"]);
    }
    until_drawn(&app.list, "all there", &["1", "((4 | 3) | 2)"]);
    let shown = || {
        let saved = fs::read(app.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let windows = saved["windows"].as_array().cloned().unwrap_or_default();
        let tabs = windows.iter().flat_map(|window| window["tabs"].as_array().cloned().unwrap_or_default());
        let mut shown: Vec<_> = tabs.filter_map(|tab| tab["pane"].as_u64()).collect();
        shown.sort_unstable();
        shown
    };
    until("one has it, and the other is back where it began", || shown() == [1, 4], || format!("{:?}", shown()));
}

/// Its program runs there, so that is where it stays.
#[test]
fn a_shell_of_another_machine_goes_to_the_tabs_of_that_one_alone() {
    let (mut app, machines) = App::with_machines("carried-there", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    app.place();
    app.press(SPLIT.0, SPLIT.1);
    app.until_panes("with the keyboard", &[1, far(1, 2)]);
    app.place();

    app.carry([700, 40], [240, 15]);
    thread::sleep(Duration::from_millis(300)); // for what must not come
    until_drawn(&there.list, "the other tab is of this machine", &["(1 | 2)"]);
    app.carry([700, 40], [955, 15]);
    until_drawn(&there.list, "a session of its own", &["1", "2"]);
    app.until_tabs("in a tab at the end", &[&here, &App::there(1, "home"), &App::there(1, "home-2")]);
    app.until_panes("with the keyboard", &[1, far(1, 1), far(1, 2)]);
    app.until_at("which is in front", far(1, 2));
    assert_eq!(app.place(), there.home());

    app.say("click 480 15");
    app.until_at("the one before", far(1, 1));
    app.place();
    app.press(SPLIT.0, SPLIT.1);
    until_drawn(&there.list, "another", &["(1 | 3)", "2"]);
    app.until_at("with the keyboard", far(1, 3));
    app.place();
    app.carry([700, 40], [800, 15]);
    until_drawn(&there.list, "to the other tab there", &["1", "(2 | 3)"]);
    app.until_at("and the keyboard with it", far(1, 3));
    assert_eq!(app.place(), there.home());
}

/// It can't write there, as one with an older Sofya doesn't know how to.
#[test]
fn a_line_that_another_machine_refuses_goes_back_and_says_why() {
    let (mut app, machines) = App::with_machines("line-refused", &["box"]);
    let there = &machines[0];
    app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&sofya_panes::name_after(Some(&app.folder)), &App::there(1, "home")]);
    app.place();
    app.press(SPLIT.0, SPLIT.1);
    app.until_panes("with the keyboard", &[1, far(1, 2)]);
    app.place();
    app.hear_labels();
    let size = app.size();

    let panes = there.list.place(1).file.parent().unwrap().to_owned();
    let allow = |mode| fs::set_permissions(&panes, fs::Permissions::from_mode(mode)).unwrap();
    allow(0o500);
    app.press(LEFT, "control+command");
    app.until_it_says("it stays where it was");
    allow(0o700);
    until("as it was", || app.size() == size, String::new);
    assert_eq!(share(&there.list), Some(0.5));
    app.press(LEFT, "control+command");
    until("and now it moves", || share(&there.list).is_some_and(|share| share < 0.5), String::new);
}

/// The mouse has nothing in its hand any more, and what it lets go is nothing.
#[test]
fn a_shell_that_ends_on_its_way_to_another_tab_leaves_all_as_it_is() {
    let mut app = App::with_two("ends-carried");
    app.press("17 t", "command");
    app.until_at("another tab", 4);
    app.until_the_shell_answers();
    app.say("click 240 15");
    app.until_at("the first again", 2);
    app.lift([700, 40], [720, 15]);
    app.until_at("the other opens", 4);
    app.run(&["kill-pane", "-t", "%3"]);
    until_drawn(&app.list, "it ended", &["2", "1", "4"]);
    app.say("drag 700 300");
    app.say("release 700 300");
    thread::sleep(Duration::from_millis(300)); // for what must not come
    until_drawn(&app.list, "nothing else moved", &["2", "1", "4"]);
    app.until_awake("and these run", &[1, 2, 4]);
}

/// A command puts the shell in the list first, and only then starts it. An app that looks between the two finds it asleep.
#[test]
fn a_shell_beside_that_somebody_else_wakes_shows_at_once() {
    let mut app = App::with_two("wakes-beside");
    let [_, half] = app.size();
    app.split(2, Side::Right);
    until("it has a place", || app.size()[1] < half, String::new);
    thread::sleep(Duration::from_millis(300)); // the app knows that it sleeps, and shows nothing else
    app.run(&["type", "-t", "%4", "--enter", "--no-wait", "true"]);
    app.until_awake("a command wakes it", &[1, 2, 3, 4]);
    let shows = |pane| app.list.status(pane).unwrap().is_some_and(|status| status.shown);
    until("it shows", || shows(4), String::new);
    assert!(shows(2) && shows(3));
    assert_eq!(app.shown(), Some(2), "and the keyboard stays");
}

#[test]
fn a_shell_stays_where_it_is_when_the_other_tab_has_no_room_for_it() {
    let mut app = App::with_two("no-room-there");
    for _ in 0..6 {
        app.split(2, Side::Right);
    }
    app.press("17 t", "command");
    app.until_at("another tab", 10);
    app.until_the_shell_answers();
    app.press(SPLIT.0, SPLIT.1);
    app.until_at("with two", 11);
    app.until_the_shell_answers();
    let all = drawn(&app.list);
    app.hear_labels();
    app.lift([700, 40], [240, 15]);
    app.until_it_says("no room there");
    app.say("release 240 15");
    thread::sleep(Duration::from_millis(300)); // for what must not come
    assert_eq!(drawn(&app.list), all);
    app.until_at("where it was", 11);
}

#[test]
fn keys_go_to_the_next_shell_and_to_the_one_before_in_a_ring() {
    let mut app = App::with_two("next-shell");
    app.press(SPLIT_DOWN.0, SPLIT_DOWN.1);
    until_drawn(&app.list, "three", &["((2 - 4) | 3)", "1"]);
    app.until_at("the new one", 4);
    for (key, modifiers, pane) in
        [("30 ]", "command", 3), ("30 ]", "command", 2), ("33 [", "command", 3), ("33 [", "command", 4)]
    {
        app.press(key, modifiers);
        app.until_at(key, pane);
    }
    app.say("prefix 31 o");
    app.until_at("as in tmux", 3);
}
