//! Windows with several shells: where the keyboard and the mouse go in them, and what another app or a restart does.

use sofya_panes::{Side, Spot};

use super::{
    calls::let_go,
    come::begin,
    far::{far, until},
    *,
};

pub const LEFT: &str = "123 \u{f702}";
pub const RIGHT: &str = "124 \u{f703}";
pub const UP: &str = "126 \u{f700}";

impl App {
    /// Opens a shell beside this one, in the same window. It sleeps until somebody goes to that window.
    pub(super) fn split(&self, of: u32, side: Side) {
        let spot = Spot { of, whole: false, with: None, side, share: 0.5 };
        self.list.split(spot, |beside| Pane { folder: beside.folder.clone(), ..Pane::default() }).unwrap().unwrap();
    }

    /// Opens the app, and goes to the window of another session, which has the shells 2 and 3, one at each side.
    pub(super) fn with_two(name: &str) -> Self {
        let mut app = Self::open(name);
        app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
        app.go_to_two();
        app
    }

    fn go_to_two(&mut self) {
        self.until_the_shell_answers();
        self.run(&["new", "-d", "-s", "garden"]);
        self.split(2, Side::Right);
        self.type_in("a -t garden");
        self.until("the window with both", &["garden"], 2);
        self.until_awake("they come together", &[1, 2, 3]);
        self.until_the_shell_answers();
    }

    pub(super) fn until_awake(&self, what: &str, wanted: &[u32]) {
        let awake = || {
            let mut awake = self.list();
            awake.retain(|pane| self.list.process(*pane).unwrap().is_some());
            awake
        };
        until(what, || awake() == wanted, || format!("{:?}", awake()));
    }

    /// Where the shell with the keyboard is, as it says.
    pub(super) fn who(&mut self) -> String {
        let file = self.folder.join("who");
        let _ = fs::remove_file(&file);
        self.say(&format!("text echo $SOFYA_PANE > {}", file.display()));
        let said = || fs::read_to_string(&file).unwrap_or_default();
        until("somebody has the keyboard", || said().ends_with('\n'), String::new);
        said().trim().into()
    }
}

#[test]
fn shells_of_one_window_show_together_and_the_arrows_take_the_keyboard_to_each() {
    let mut app = App::with_two("split");
    assert_eq!(app.who(), "%2");
    let [lines, left] = app.size();
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    assert_eq!(app.who(), "%3");
    let [same, right] = app.size();
    assert_eq!((lines, left.abs_diff(right) <= 1), (same, true), "half each: {left} and {right}");
    app.say(&format!("prefix {RIGHT}"));
    app.say(&format!("prefix {UP}"));
    assert_eq!(app.who(), "%3", "nothing is there");

    // All the room for one of them, which the arrows still leave.
    app.press("36 enter", "shift+command");
    until("it has all the room", || app.size()[1] > left + right, String::new);
    app.say(&format!("prefix {LEFT}"));
    app.until("the other one, and both show", &["garden"], 2);
    until("as before", || app.size() == [lines, left], String::new);

    // One sleeps, and the other has the keyboard's place to go. To go there wakes nothing.
    app.say("prefix 7 x");
    app.until_awake("it sleeps, and the window stays", &[1, 3]);
    assert_eq!(app.shown(), Some(2));
    app.say(&format!("prefix {RIGHT}"));
    app.until("to the one that is awake", &["garden"], 3);
    app.say(&format!("prefix {LEFT}"));
    until("back at the one that sleeps", || app.shown() == Some(2), String::new);
    app.until_awake("which sleeps on", &[1, 3]);
    app.enter();
    app.until("until Enter", &["garden"], 2);
    app.until_the_shell_answers();

    app.say("text exit");
    app.until("the one that ends leaves the keyboard to the other", &["garden"], 3);
    until("and its room", || app.size()[1] > left + right, String::new);
}

/// As in Ghostty: the click that takes the keyboard there does nothing else. The wheel needs no keyboard.
#[test]
fn a_click_goes_to_the_shell_under_it_and_its_program_gets_only_the_next_one() {
    let mut app = App::with_two("pointed");
    app.say("focus"); // the click that brings the app only does that
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    app.until_the_shell_answers();
    app.say(r"text printf '\033[?1000h\033[?1006h'");
    let right = app.write_down("right");
    app.say(&format!("prefix {LEFT}"));
    app.until("the one at the left", &["garden"], 2);
    let left = app.write_down("left");
    until(
        "the wheel reaches the one under the mouse",
        || {
            app.say("wheel 700 300 -1");
            app.say("text ");
            fs::read_to_string(&right).unwrap().is_empty() && !fs::read_to_string(&left).unwrap().is_empty()
        },
        String::new,
    );
    app.say("click 700 300");
    app.until("a click", &["garden"], 3);
    app.say("text typed");
    let heard = || fs::read_to_string(&right).unwrap();
    until("what is typed goes there", || heard().contains("typed\n"), heard);
    assert!(heard().contains("[<65;") && !heard().contains("[<0;"), "{:?}", heard());
    app.say("click 700 300");
    app.say("text end");
    until("the next click is the program's", || heard().contains("[<0;"), heard);
    assert!(!fs::read_to_string(left).unwrap().contains("typed"));
}

/// As a click there does, or the path of a file would be typed in another program.
#[test]
fn what_is_dropped_goes_to_the_shell_that_it_is_dropped_on() {
    let mut app = App::with_two("dropped");
    app.say("focus");
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    let right = app.write_down("right");
    app.say(&format!("prefix {LEFT}"));
    app.until("the one at the left", &["garden"], 2);
    let left = app.write_down("left");
    app.say("drop-at 700 300 /a picture.png");
    app.until("the one that it was dropped on", &["garden"], 3);
    app.say("text ");
    let heard = || fs::read_to_string(&right).unwrap();
    until("its path is there", || heard().contains("picture.png"), heard);
    assert!(!fs::read_to_string(left).unwrap().contains("picture"));
}

/// Its card stays and says so, and the tab goes nowhere while there's another shell awake beside it. Here the app hears
/// later that it sleeps, as on Linux after a question.
#[test]
fn a_shell_of_another_machine_that_sleeps_leaves_its_user_in_their_window_too() {
    let (mut app, machines) = App::with_machines("far-beside", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    app.place();
    let whole = app.size()[1];
    there.split(1);
    until("they come together", || app.size()[1] < whole / 2, String::new);
    app.say(&format!("prefix {RIGHT}"));
    app.until_panes("the one at the right", &[1, far(1, 2)]);
    app.enter();
    there.until_awake("both are awake", &[1, 2]);
    app.place();
    app.say("prefix 7 x");
    there.until_awake("it sleeps", &[1]);
    for _ in 0..25 {
        assert_eq!(app.panes(), [1, far(1, 2)], "the keyboard goes nowhere");
        thread::sleep(Duration::from_millis(40));
    }
}

/// Those keys are for windows that are split, and say what any other key with no use does.
#[test]
fn the_keys_of_a_split_window_say_that_they_do_nothing_in_one_with_a_single_shell() {
    let mut app = App::open("unsplit");
    app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
    app.until_the_shell_answers();
    for key in [RIGHT, "6 z", "18 ! shift"] {
        app.hear_labels();
        app.say(&format!("prefix {key}"));
        app.until_it_says("this shell is alone in its window");
        app.say("text "); // the next key takes the remark away
    }
}

/// The keyboard of each app is its own: what its user does moves nobody else's.
#[test]
fn another_app_takes_a_whole_window_and_gives_it_back_and_each_has_its_own_keyboard() {
    let (mut near, _) = App::with_machines("here", &[]);
    near.until("it opens", &[&sofya_panes::name_after(Some(&near.folder))], 1);
    near.go_to_two();
    let mut other = near.beside("too");
    let own = sofya_panes::name_after(Some(&other.folder));
    other.until("the other opens", &[&own], 1);
    other.until_the_shell_answers();
    near.hear_labels();
    other.type_in("--host box");
    other.until_tabs("the window where somebody was last", &[&own, &App::there(1, "garden")]);
    near.until_it_says("open in another window");
    other.place();
    other.say(&format!("prefix {RIGHT}"));
    other.until_panes("the other goes to the right", &[1, far(1, 3)]);
    other.place();
    assert_eq!(near.shown(), Some(2), "and nobody moved here");

    other.hear_labels();
    near.enter();
    other.until_it_says("open in another window");
    assert_eq!(near.who(), "%2");
    near.say(&format!("prefix {RIGHT}"));
    near.until("both are back", &["garden"], 3);
    assert_eq!(near.who(), "%3");
    assert_eq!(other.panes(), [1, far(1, 3)]);
}

/// What the machine says when the connection is back is all there is, and it says nothing of splits if it has none.
#[test]
fn a_window_that_is_split_or_not_while_the_link_is_cut_shows_so_when_it_is_back() {
    let (mut app, machines) = App::with_machines("cut-two", &["box"]);
    let there = &machines[0];
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    app.place();
    let whole = app.size()[1];
    there.cut();
    there.split(1);
    there.mend();
    app.place(); // what is typed before there's a way is lost
    until("half of it", || app.size()[1] < whole / 2, String::new);
    assert_eq!(app.panes(), [1, far(1, 1)], "the keyboard is where it was");
    there.cut();
    there.list.break_off(2).unwrap().unwrap();
    there.mend();
    app.place();
    until("all of it again", || app.size()[1] == whole, String::new);
}

/// The name of its session is the one that Sofya found, so it's as plain as a tab is, but both shells are what its user
/// asked for.
#[test]
fn a_tab_with_two_shells_that_nobody_named_is_all_there_after_the_app_quits() {
    let mut app = App::open("quits");
    let own = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&own], 1);
    app.until_the_shell_answers();
    let half = app.size()[1] / 2 + 1;
    app.split(1, Side::Right);
    until("somebody began another, asleep", || app.size()[1] <= half, String::new);
    app.say(&format!("prefix {RIGHT}"));
    until("its place", || app.shown() == Some(2), String::new);
    app.enter();
    app.until_awake("until Enter", &[1, 2]);
    app.say(&format!("prefix {LEFT}"));
    for front in [1, 2] {
        app.until("with the keyboard in the same one", &[&own], front);
        app.until_the_shell_answers();
        app.quit();
        app.until_awake("they sleep", &[]);
        assert_eq!(app.list(), [1, 2], "and none has ended");
        app.process = App::start(&app.folder);
        app.until_awake("both are back", &[1, 2]);
        app.until("where it was", &[&own], front);
        app.say(&format!("prefix {RIGHT}"));
    }
}

/// The shells beside the ssh stay in sight, so it isn't the tab that goes on to the other machine.
#[test]
fn sofya_in_an_ssh_beside_another_shell_opens_a_tab_of_that_machine() {
    let (mut app, machines, here, _) = begin("come-beside", &["box"]);
    let (there, whole) = (&machines[0], app.columns());
    app.split(1, Side::Right);
    until("they come together", || app.columns() < whole, String::new);
    app.ssh("box", &there.home());
    app.say("text sofya");
    app.until_tabs("a tab of its own", &[&here, &App::there(1, "home")]);
    there.until_awake("a new window", &[1]);
    assert_eq!(app.place(), there.home());
    assert_eq!(app.seen(), [[1, 2], [1, 2]], "none is out of sight");
    app.press("18 1", "command");
    app.until_panes("the first tab", &[1, far(1, 1)]);
    assert_eq!(app.place(), there.home(), "where the ssh goes on");
    assert!(app.columns() < whole);
}

/// A job with an ssh in it is no login, whatever the machine at its end prints, and that machine gets no tab for it.
/// Neither in a shell beside another, with the keyboard or without it.
#[test]
fn a_job_with_an_ssh_in_a_shell_beside_another_gets_no_tab_for_what_that_machine_prints() {
    let (mut app, machines, here, _) = begin("job-beside", &["box"]);
    let (there, whole) = (&machines[0], app.columns());
    app.split(1, Side::Right);
    until("they come together", || app.columns() < whole, String::new);
    // Its user typed `sofya` there once, so a tab went that way before.
    app.ssh("box", &there.home());
    app.say("text sofya");
    let tabs = [here, App::there(1, "home")];
    let tabs = tabs.each_ref().map(String::as_str);
    app.until_tabs("a tab of its own", &tabs);
    there.until_awake("a new window", &[1]);
    app.press("18 1", "command");
    app.until_panes("the first tab", &[1, far(1, 1)]);
    app.say("text exit");
    thread::sleep(Duration::from_secs(1));
    assert_ne!(app.place(), there.home(), "the ssh is over, and this is the shell of here");

    let machines = app.folder.join("far");
    let job = format!("FAR={0} {0}/bin/ssh box\n: > {1}\n", machines.display(), app.folder.join("after").display());
    fs::write(app.folder.join("job"), job).unwrap();
    app.say(&format!("text /bin/sh {}", app.folder.join("job").display()));
    assert_eq!(app.place(), there.home());
    let stays = |app: &App, asked: &Path, front: u64, how: &str| {
        thread::sleep(Duration::from_secs(3));
        assert_eq!((app.tabs(), app.panes()), (tabs.map(str::to_owned).to_vec(), vec![front, far(1, 1)]), "{how}");
        assert_eq!(app.seen(), [[1, 2], [1, 2]], "none is out of sight: {how}");
        assert!(asked.exists(), "nobody went there, not even to ask: {how}");
    };
    let asked = there.ask(&"c".repeat(32));
    app.print(&"c".repeat(32));
    stays(&app, &asked, 1, "with the keyboard");
    let asked = there.ask(&"d".repeat(32));
    app.print_after(&"d".repeat(32), 2);
    app.say(&format!("prefix {RIGHT}"));
    assert_eq!(app.who(), "%2", "they're in the shell beside it");
    thread::sleep(Duration::from_secs(2));
    stays(&app, &asked, 2, "and without it");
    assert!(!app.folder.join("after").exists(), "the job goes on");
}

/// On the window the key is for all its shells, and the question says how many those are.
#[test]
fn the_panel_ends_a_window_with_all_its_shells_and_first_asks_about_any_that_is_busy() {
    let mut app = App::with_two("ended-two");
    app.run(&["send-keys", "-t", "%3", "sleep 1000", "Enter"]);
    let status = || app.list.status(3).unwrap().unwrap().programs;
    until(
        "something runs beside the one in front",
        || status().contains(&"sleep".into()),
        || format!("{:?}", status()),
    );
    app.call_panel();
    app.say("keys garden");
    app.end_chosen();
    app.until_it_asks("End garden:1, with its 2 shells?");
    app.until_awake("the answer was no", &[1, 2, 3]);
    app.agree(true);
    app.end_chosen();
    app.until_awake("and now yes", &[1]);
    assert_eq!(app.list(), [1, 2, 3], "until its user leaves the panel");
    app.leave_panel();
    app.until_list("both are gone", &[1]);
}

/// A notice says which shell of which window it's about, as the commands call it.
#[test]
fn a_call_from_one_of_several_shells_has_its_address() {
    let mut app = App::with_two("called-two");
    app.run(&["new-window", "-d", "-t", "garden"]);
    app.split(4, Side::Right);
    app.type_in("a -t garden:2");
    app.until("the second window", &["garden"], 4);
    app.say(&format!("prefix {RIGHT}"));
    app.until("the second of its shells", &["garden"], 5);
    app.until_the_shell_answers();
    let log = app.begin_agent();
    app.say("focus");
    app.say("text ask gone");
    app.call_panel();
    app.say("text garden:1");
    app.until("they went away", &["garden"], 2);
    let_go(&log, "gone");
    app.until_called("it needs them", &["5|garden:2.2 · bash||Needs you: tea?"]);
}

/// The tabs are as they were, with the keyboard in the same shell, and the one that had all the room.
#[test]
fn an_app_that_opens_again_has_its_splits_as_they_were() {
    let mut app = App::with_two("restart");
    let half = app.size()[1];
    app.say(&format!("prefix {RIGHT}"));
    app.until("the one at the right", &["garden"], 3);
    let servers = app.servers();
    app.open_again();
    app.until("the same one", &["garden"], 3);
    until("beside the other", || app.size()[1].abs_diff(half) <= 1, String::new);
    app.say("prefix 6 z");
    until("all the room", || app.size()[1] > 2 * half, String::new);
    until(
        "which is saved",
        || fs::read_to_string(app.folder.join("windows.json")).unwrap().contains("zoomed"),
        String::new,
    );
    app.open_again();
    app.until("the same one again", &["garden"], 3);
    until("with all the room", || app.size()[1] > 2 * half, String::new);
    app.say("prefix 6 z");
    until("and back", || app.size()[1].abs_diff(half) <= 1, String::new);
    assert_eq!(app.servers(), servers, "nothing ended");
}
