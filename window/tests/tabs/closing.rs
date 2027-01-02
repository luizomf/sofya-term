//! Closing one shell of a split window, or a tab with all of them, and bringing them back.

use std::path::Path;

use sofya_panes::{Shape, Side};

use super::{
    far::{far, until},
    split::{LEFT, RIGHT, UP},
    splitting::{spoil, until_kept},
    *,
};

const CLOSE: (&str, &str) = ("13 w", "command");
const CLOSE_TAB: (&str, &str) = ("13 w", "control+command");
const BACK: (&str, &str) = ("17 t", "shift+command");
/// As long as an app may take for something that it shouldn't do.
const WHILE: Duration = Duration::from_millis(700);

/// The panes of each window that is split, as the list has them.
fn shapes(list: &List) -> Vec<Shape> {
    let (panes, splits) = list.read_windows().unwrap();
    let windows = sofya_panes::Windows::of(&panes, &splits);
    windows.iter().filter(|window| window.is_split()).map(|window| window.shape.clone()).collect()
}

fn panes_together(list: &List) -> Vec<Vec<u32>> {
    shapes(list).iter().map(Shape::panes).collect()
}

fn until_together(list: &List, what: &str, wanted: &[&[u32]]) {
    until(what, || panes_together(list) == wanted, || format!("{:?}", shapes(list)));
}

impl App {
    fn hit(&mut self, (key, held): (&str, &str)) {
        self.press(key, held);
    }

    /// An app whose only tab has no name, and two shells side by side, both awake. The keyboard is in the first.
    fn plain_with_two(name: &str) -> (Self, String) {
        let mut app = Self::open(name);
        let own = sofya_panes::name_after(Some(&app.folder));
        app.until("it opens", &[&own], 1);
        app.until_the_shell_answers();
        let whole = app.columns();
        app.split(1, Side::Right);
        until("they come together", || app.columns() < whole, String::new);
        app.say(&format!("prefix {RIGHT}"));
        until("its place", || app.shown() == Some(2), String::new);
        app.enter();
        app.until_awake("both are awake", &[1, 2]);
        app.until_the_shell_answers();
        app.say(&format!("prefix {LEFT}"));
        until("back at the left", || app.shown() == Some(1), String::new);
        (app, own)
    }

    fn go_into(&mut self, pane: u32, folder: &Path) {
        fs::create_dir_all(folder).unwrap();
        self.say(&format!("text cd {}", folder.display()));
        self.until_folder(pane, folder);
    }

    fn busy_in(&mut self, pane: u32) {
        self.say("text sleep 1000");
        let status = || self.list.status(pane).unwrap().unwrap().programs;
        until("something runs there", || status().contains(&"sleep".into()), || format!("{:?}", status()));
    }
}

/// Its session has a name, and that is no reason to keep it: its user closed this one alone, and sees the others.
#[test]
fn a_shell_closed_out_of_a_split_window_ends_and_another_comes_back_in_its_place_and_folder() {
    let mut app = App::with_two("close-one");
    let half = app.columns();
    let before = shapes(&app.list);
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    let deep = app.folder.join("deep");
    app.go_into(3, &deep);
    app.hit(CLOSE);
    app.until("the keyboard goes to the other", &["garden"], 2);
    until("which gets its room", || app.columns() > half + 1, String::new);
    app.until_list("and it's gone", &[1, 2]);

    app.hit(BACK);
    app.until("another one", &["garden"], 4);
    app.until_folder(4, &deep);
    until("half each, as before", || app.columns().abs_diff(half) <= 1, String::new);
    assert_eq!(panes_together(&app.list), [[2, 4]]);
    let share = |shape: &Shape| if let Shape::Two(two) = shape { (two.down, two.share) } else { (true, 0.0) };
    assert_eq!(shapes(&app.list).iter().map(share).collect::<Vec<_>>(), before.iter().map(share).collect::<Vec<_>>());
}

#[test]
fn a_busy_one_goes_on_as_a_window_of_its_own_until_it_is_brought_back() {
    let mut app = App::with_two("close-busy");
    let process = app.list.process(3).unwrap();
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    app.busy_in(3);
    app.hit(CLOSE);
    app.until("the keyboard goes to the other", &["garden"], 2);
    until_together(&app.list, "it's a window of its own", &[]);
    assert_eq!((app.list(), app.list.process(3).unwrap()), (vec![1, 2, 3], process), "where it goes on");
    let end = Instant::now() + PATIENCE;
    while app.shown() != Some(3) {
        assert!(Instant::now() < end, "it's in the row, once the app has read the list");
        app.say("prefix 45 n");
        thread::sleep(Duration::from_millis(500));
    }
    app.until("in the row", &["garden"], 3);
    app.say("prefix 45 n");
    app.until("and back", &["garden"], 2);

    app.hit(BACK);
    app.until("it has the keyboard again", &["garden"], 3);
    until_together(&app.list, "beside the other", &[&[2, 3]]);
    assert_eq!(app.list.process(3).unwrap(), process);
}

#[test]
fn one_comes_back_beside_the_other_though_the_file_of_the_splits_makes_no_sense_by_then() {
    let mut app = App::with_two("close-unread");
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    app.busy_in(3);
    app.hit(CLOSE);
    app.until("the keyboard goes to the other", &["garden"], 2);
    until_together(&app.list, "it's a window of its own", &[]);
    spoil(&app.list);
    app.hit(BACK);
    app.until("it has the keyboard again", &["garden"], 3);
    until_together(&app.list, "beside the other", &[&[2, 3]]);
    until_kept(&app.list);
}

/// What was beside it ended since, and it comes back at the right of what is there.
#[test]
fn one_comes_back_though_the_shell_beside_it_is_gone() {
    let mut app = App::with_two("close-gone");
    app.split(2, Side::Down);
    until_together(&app.list, "three of them", &[&[2, 4, 3]]);
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    app.busy_in(3);
    app.hit(CLOSE);
    until_together(&app.list, "the others stay", &[&[2, 4]]);
    app.list.kill(2).unwrap();
    app.until_list("the one beside it ends", &[1, 3, 4]);
    app.hit(BACK);
    app.until("it's back", &["garden"], 3);
    until_together(&app.list, "at the right", &[&[4, 3]]);
}

#[test]
fn one_beside_several_comes_back_beside_all_of_those() {
    let mut app = App::with_two("close-group");
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    app.until_the_shell_answers();
    app.press("2 d", "shift+command");
    app.until("one below it", &["garden"], 4);
    app.until_the_shell_answers();
    app.press("2 d", "command");
    app.until("and another beside that", &["garden"], 5);
    app.until_the_shell_answers();
    until_together(&app.list, "one over two", &[&[2, 3, 4, 5]]);
    let before = shapes(&app.list);
    app.say(&format!("prefix {UP}"));
    app.until("the one above them", &["garden"], 3);
    app.busy_in(3);
    app.hit(CLOSE);
    until_together(&app.list, "the others stay", &[&[2, 4, 5]]);
    app.hit(BACK);
    until("as it was", || shapes(&app.list) == before, || format!("{:?}, and before {before:?}", shapes(&app.list)));
}

/// The next tab with no name has the same automatic name, and it's for something else.
#[test]
fn one_with_nothing_left_beside_it_comes_back_as_a_tab_and_never_in_one_that_took_the_name() {
    let (mut app, own) = App::plain_with_two("close-name");
    let there = app.folder.join("there");
    app.say(&format!("prefix {RIGHT}"));
    until("its place", || app.shown() == Some(2), String::new);
    app.go_into(2, &there);
    app.hit(CLOSE);
    app.until_list("the idle one ends", &[1]);
    app.press("17 t", "command");
    app.until_list("another tab", &[1, 3]);
    // The list has it first. With no tab at all the window would go, and come back as another one.
    until("it shows", || app.shown() == Some(3), || format!("{:?}", app.shown()));
    app.list.kill(1).unwrap();
    until("the first one goes", || app.tabs().len() == 1, || format!("{:?}", app.tabs()));
    app.press("17 t", "command");
    until("one with its name", || app.tabs().contains(&own), || format!("{:?}", app.tabs()));
    let same = app.shown().unwrap();

    app.hit(BACK);
    until("a tab of its own", || app.tabs().len() == 3, || format!("{:?}", app.tabs()));
    assert_ne!(app.shown(), Some(same));
    assert_eq!(panes_together(&app.list), [[0; 0]; 0], "nothing came beside another");
    let back = app.shown().unwrap().try_into().unwrap();
    app.until_folder(back, &there);
}

/// With a name that somebody gave, the session is the same one, whatever it has now.
#[test]
fn one_with_nothing_left_beside_it_goes_to_another_window_of_a_session_with_a_name() {
    let mut app = App::with_two("close-named");
    app.run(&["new-window", "-d", "-t", "garden"]);
    app.until_list("another window", &[1, 2, 3, 4]);
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    app.until_the_shell_answers();
    app.hit(CLOSE);
    app.until_list("it ends", &[1, 2, 4]);
    app.list.kill(2).unwrap();
    until("the other window", || app.shown() == Some(4), || format!("{:?}", app.shown()));
    app.hit(BACK);
    until_together(&app.list, "beside what there is", &[&[4, 5]]);
}

/// It's a part of that session, and not the tab that came back.
#[test]
fn one_can_still_come_back_after_the_session_it_was_in_has_a_tab_again() {
    let mut app = App::with_two("close-again");
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    app.until_the_shell_answers();
    app.hit(CLOSE);
    app.until_list("it ends", &[1, 2]);
    app.run(&["attach", "-t", "%1"]);
    until("elsewhere", || app.shown() == Some(1), || format!("{:?}", app.shown()));
    app.run(&["attach", "-t", "garden"]);
    until("and again there", || app.shown() == Some(2), || format!("{:?}", app.shown()));
    app.hit(BACK);
    until_together(&app.list, "beside it", &[&[2, 4]]);
}

/// Its user put it somewhere else since.
#[test]
fn one_that_shows_beside_another_by_now_stays_there_when_it_is_brought_back() {
    let mut app = App::with_two("close-joined");
    app.run(&["new-window", "-d", "-t", "garden"]);
    app.until_list("another window", &[1, 2, 3, 4]);
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    app.busy_in(3);
    app.hit(CLOSE);
    until_together(&app.list, "both are alone", &[]);
    app.run(&["join-pane", "-h", "-d", "-s", "%3", "-t", "%4"]);
    until_together(&app.list, "beside the other", &[&[4, 3]]);
    app.hit(BACK);
    app.until("it shows", &["garden"], 3);
    thread::sleep(WHILE);
    until_together(&app.list, "where it was put", &[&[4, 3]]);
}

/// Both wait and have a tab, so they sleep as it does. The first that sleeps is no reason for the other to stay awake.
#[test]
fn all_the_shells_of_a_tab_sleep_when_the_app_quits() {
    let (mut app, _) = App::plain_with_two("close-quit");
    app.quit();
    app.until_awake("none is awake", &[]);
    until_together(&app.list, "they are still one window", &[&[1, 2]]);
}

/// None of them ends alone, or the tab couldn't come back as it was.
#[test]
fn a_tab_with_no_name_ends_with_all_its_shells_and_comes_back_with_as_many() {
    let (mut app, own) = App::plain_with_two("close-tab");
    let folders = ["one", "two"].map(|name| app.folder.join(name));
    app.go_into(1, &folders[0]);
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &[&own], 2);
    app.go_into(2, &folders[1]);
    let before = shapes(&app.list);
    app.press("17 t", "command");
    app.until_list("another tab, for the app to stay", &[1, 2, 3]);
    until("it's there", || app.tabs().len() == 2, String::new);
    app.press("18 1", "command");
    until("the first tab", || app.shown() == Some(2), String::new);
    app.hit(CLOSE_TAB);
    app.until_list("both are gone", &[3]);

    app.hit(BACK);
    app.until_list("two others", &[3, 4, 5]);
    app.until_folder(4, &folders[1]);
    app.until_folder(5, &folders[0]);
    until_together(&app.list, "as they were", &[&[5, 4]]);
    until("with the keyboard where it was", || app.shown() == Some(4), || format!("{:?}", app.shown()));
    let number = |shape: &Shape| format!("{shape:?}").replace("One(4)", "One(2)").replace("One(5)", "One(1)");
    assert_eq!(number(&shapes(&app.list)[0]), format!("{:?}", before[0]));
}

#[test]
fn a_tab_with_no_name_keeps_all_its_shells_while_one_is_busy() {
    let (mut app, _) = App::plain_with_two("close-kept");
    app.busy_in(1);
    app.press("17 t", "command");
    app.until_list("another tab, for the app to stay", &[1, 2, 3]);
    until("it's there", || app.tabs().len() == 2, String::new);
    app.press("18 1", "command");
    until("the first tab", || app.shown() == Some(1), String::new);
    app.hit(CLOSE_TAB);
    until("it's closed", || app.tabs().len() == 1, String::new);
    thread::sleep(WHILE);
    app.until_awake("nothing ended", &[1, 2, 3]);
    app.hit(BACK);
    until("it's back", || app.tabs().len() == 2, String::new);
    until_together(&app.list, "with both", &[&[1, 2]]);
}

/// The second press closes the tab while the first shell is still ending, which is no reason to keep the last one.
#[test]
fn a_tab_closed_shell_by_shell_leaves_nothing_and_comes_back_one_by_one() {
    let (mut app, _) = App::plain_with_two("close-each");
    app.press("17 t", "command");
    app.until_list("another tab, for the app to stay", &[1, 2, 3]);
    until("it's there", || app.tabs().len() == 2, String::new);
    app.press("18 1", "command");
    until("the first tab", || app.shown() == Some(1), String::new);
    app.hit(CLOSE);
    app.hit(CLOSE);
    app.until_list("both are gone", &[3]);
    app.hit(BACK);
    until("the tab, with the last one", || app.tabs().len() == 2, String::new);
    app.until_list("alone", &[3, 4]);
    app.hit(BACK);
    until_together(&app.list, "and the first beside it", &[&[5, 4]]);
}

/// The question is one, and names all that runs.
#[test]
fn control_b_and_ends_all_the_shells_of_a_window_after_one_question() {
    let mut app = App::with_two("end-all");
    app.busy_in(2);
    app.say("prefix 26 & shift");
    app.until_it_asks("End garden:1, with its 2 shells?");
    thread::sleep(WHILE);
    app.until_awake("the answer was no", &[1, 2, 3]);
    app.agree(true);
    app.say("prefix 26 & shift");
    app.until_list("and now yes", &[1]);
}

#[test]
fn on_another_machine_one_ends_or_goes_on_and_comes_back_in_its_place() {
    let (mut app, machines) = App::with_machines("close-there", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    app.place();
    let whole = app.columns();
    there.split(1);
    until("they come together", || app.columns() < whole, String::new);
    app.say(&format!("prefix {RIGHT}"));
    app.until_panes("the one at the right", &[1, far(1, 2)]);
    app.enter();
    there.until_awake("both are awake", &[1, 2]);
    app.place();
    app.hit(CLOSE);
    app.until_panes("the keyboard goes to the other", &[1, far(1, 1)]);
    there.until_numbers("it ended", &[1]);
    app.hit(BACK);
    app.until_panes("another in its place", &[1, far(1, 3)]);
    until_together(&there.list, "beside the other", &[&[1, 3]]);
    app.place();

    // A busy one goes on, and the machine only hears of it once it can be reached.
    app.say("text sleep 1000");
    let status = || there.list.status(3).unwrap().unwrap().programs;
    until("something runs there", || status().contains(&"sleep".into()), || format!("{:?}", status()));
    there.cut();
    app.hit(CLOSE);
    app.until_panes("it shows no more", &[1, far(1, 1)]);
    until_together(&there.list, "though nobody told its machine", &[&[1, 3]]);
    there.mend();
    until_together(&there.list, "it's a window of its own", &[]);
    app.place();
    app.hit(BACK);
    app.until_panes("it has the keyboard again", &[1, far(1, 3)]);
    until_together(&there.list, "beside the other again", &[&[1, 3]]);
}

#[test]
fn a_tab_of_another_machine_ends_with_all_its_shells_and_comes_back_with_as_many() {
    let (mut app, machines) = App::with_machines("close-all-there", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    app.place();
    let whole = app.columns();
    there.split(1);
    until("they come together", || app.columns() < whole, String::new);
    app.hit(CLOSE_TAB);
    app.until_tabs("the tab is gone", &[&here]);
    there.until_numbers("with both", &[]);
    app.hit(BACK);
    app.until_tabs("it's back", &[&here, &App::there(1, "home")]);
    until("with two others", || panes_together(&there.list).len() == 1, String::new);
    there.until_numbers("and no more than that", &[3, 4]);
    until("half each", || app.columns() < whole, String::new);

    // And `Ctrl+B` `&` ends both.
    app.say("prefix 26 & shift");
    there.until_numbers("both ended", &[]);
}
