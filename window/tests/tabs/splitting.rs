//! Opening a shell beside another, by a key or by a command that somebody types.

use sofya_panes::{Shape, Side, Windows};

use super::{
    far::{far, until},
    split::{LEFT, RIGHT},
    *,
};

const SPLIT: (&str, &str) = ("2 d", "command");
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

fn until_drawn(list: &List, what: &str, wanted: &[&str]) {
    until(what, || drawn(list) == wanted, || format!("{:?}", drawn(list)));
}

impl App {
    fn until_in(&self, what: &str, pane: u64) {
        until(what, || self.shown() == Some(pane), || format!("{:?}", self.shown()));
    }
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
    app.until_in("to the left", 1);
    app.press(RIGHT, "option+command");
    app.until_in("and to where they were last", 3);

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

/// There it would take the keys of whoever types.
#[test]
fn a_split_by_a_script_leaves_the_keyboard_where_it_was_and_one_that_a_person_types_takes_it() {
    let mut app = App::with_two("script-splits");
    app.run_in(Some(2), &["split-window", "-h", "cat"]);
    until_drawn(&app.list, "a third", &["((2 | 4) | 3)", "1"]);
    app.until_awake("which runs", &[1, 2, 3, 4]);
    thread::sleep(Duration::from_millis(500));
    assert_eq!(app.who(), "%2");

    app.type_in("split-window");
    app.until_in("with the keyboard", 5);
    assert_eq!(app.who(), "%5");
    until_drawn(&app.list, "below it", &["(((2 - 5) | 4) | 3)", "1"]);
    app.type_in("select-pane -U");
    app.until_in("above it", 2);
    app.until_the_shell_answers();
    app.type_in("break-pane");
    until_drawn(&app.list, "a window of its own", &["((5 | 4) | 3)", "2", "1"]);
    app.until_in("and the keyboard goes with it", 2);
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
