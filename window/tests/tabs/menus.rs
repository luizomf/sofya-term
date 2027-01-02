//! The menus of a Mac, and what somebody reads who opens Sofya for the first time.

use super::{far::until, *};

const GREETING: &str = "what runs in it goes on";

#[test]
fn only_the_first_window_of_all_says_how_sofya_works() {
    let listen = |folder: &Path| fs::write(folder.join("labels"), "").unwrap();
    let mut app = App::open_first("newcomer", listen);
    app.until_it_says(GREETING);
    app.until_the_shell_answers();
    app.close_tab(); // with the last one the app ends, and the next time it has no tab to bring back
    app.until_it_left();
    listen(&app.folder);
    app.process = App::start(&app.folder);
    app.until_the_shell_answers();
    app.say("prefix 37 l");
    app.until_it_says("awake"); // there's no other window to go to, and this comes after any greeting
    let said = fs::read_to_string(app.folder.join("labels")).unwrap();
    assert!(!said.contains(GREETING), "{said}");
}

#[test]
fn a_menu_does_what_its_key_does_and_ends_nothing_behind_the_panel() {
    let mut app = App::open("menus");
    app.until_the_shell_answers();
    app.say("menu File/New Tab");
    app.until_list("a tab", &[1, 2]);
    app.until_the_shell_answers();
    app.hear_labels();
    app.call_panel();
    app.say("menu Session/End Window");
    app.until_it_says("close the panel first");
    assert_eq!(app.list(), [1, 2]);
    app.say("menu File/Close"); // that closes the panel
    app.say("menu Session/End Window");
    app.until_list("without the panel it ends", &[1]);
}

#[test]
fn a_menu_opens_a_shell_beside_this_one_and_goes_between_them() {
    let mut app = App::open("menu-split");
    app.until_the_shell_answers();
    let whole = app.size();
    for item in ["Zoom Split", "Go to Split/Left", "Resize Splits/Same Room for All", "Make Split a Window"] {
        app.hear_labels();
        app.say(&format!("menu Session/{item}"));
        app.until_it_says("has one shell only");
        app.say("prefix 37 l"); // takes that away, and says something else
        app.until_it_says("awake");
    }
    assert_eq!(app.size(), whole, "the key of the third makes the letters larger, while there's one shell");
    app.say("menu File/Split Right");
    app.until_at("the new one", 2);
    app.until_the_shell_answers();
    assert!(app.size()[1] < whole[1] / 2 + 1);
    app.say("menu Session/Go to Split/Left");
    app.until_at("the first", 1);
    app.say("menu File/Close");
    app.until_list("one of two", &[2]);
    app.until_at("the other stays", 2);
    app.until_the_shell_answers();
    assert_eq!(app.size(), whole);
}

/// Waits until the terminal has fewer lines than these.
fn until_fewer(app: &mut App, what: &str, lines: u32) {
    let end = Instant::now() + PATIENCE;
    while app.size()[0] >= lines {
        assert!(Instant::now() < end, "{what}");
    }
}

/// An item with the wrong title isn't found here, and then nothing changes.
#[test]
fn the_menu_says_show_or_hide_by_how_the_window_in_front_is() {
    let mut app = App::open("menu-says");
    app.until_the_shell_answers();
    let plain = app.size()[0];
    app.say("menu View/Show Title Bar");
    until_fewer(&mut app, "the bar takes room", plain);
    app.say("menu View/Hide Title Bar");
    app.until_lines("no bar", plain);
    app.press("17 t", "option+command");
    until_fewer(&mut app, "by its key", plain);
    app.say("menu View/Hide Title Bar");
    app.until_lines("the menu heard of the key", plain);

    app.type_in("new -s a");
    app.until("a session", &["a"], 2);
    app.until_the_shell_answers();
    app.until_lines("it has a status line", plain - 1);
    app.say("menu View/Hide Status Line");
    app.until_lines("hidden", plain);
    app.say("menu View/Show Status Line");
    app.until_lines("and back", plain - 1);
    app.say("menu View/Hide Status Line");
    app.until_lines("hidden again", plain);
    until("that's written down", || app.without_status() == [true], || format!("{:?}", app.without_status()));

    app.say("menu File/New Tab");
    until("a second tab", || app.tabs().len() == 2, || format!("{:?}", app.tabs()));
    app.until_the_shell_answers();
    let below = app.size()[0];
    assert!(below < plain, "the row of tabs takes room: {below} of {plain}");
    // Nobody named the session of this tab, so no line would show: the item is dim, and a click asks for nothing.
    app.rest();
    app.say("menu View/Show Status Line");
    app.rest();
    assert_eq!(app.without_status(), [true], "a dim item does nothing");
    app.say("menu View/Hide Tabs");
    app.until_lines("no row", plain);
    app.say("menu View/Show Tabs");
    app.until_lines("the row again", below);
    app.press("11 b", "option+command");
    app.until_lines("by its key", plain);
    app.say("menu View/Show Tabs");
    app.until_lines("the menu heard of the key", below);

    // With one tab there's no row to show, so that item is dim too: the row stays hidden for the next tab.
    app.say("menu View/Hide Tabs");
    app.until_lines("no row", plain);
    app.close_tab();
    until("one tab", || app.tabs() == ["a"], || format!("{:?}", app.tabs()));
    app.rest();
    app.say("menu View/Show Tabs");
    app.rest();
    app.say("menu File/New Tab");
    until("two again", || app.tabs().len() == 2, || format!("{:?}", app.tabs()));
    app.until_the_shell_answers();
    app.until_lines("nobody asked for the row meanwhile", plain);
    app.say("menu View/Show Tabs");
    app.until_lines("with two tabs it's there to click", below);

    // The second window has the keyboard, since no window here is ever told so, and the app takes the last.
    app.press("45 n", "command");
    until("another window", || app.with_bar() == [false, false], || format!("{:?}", app.with_bar()));
    app.rest();
    app.say("menu View/Show Title Bar");
    let count = |app: &App| app.with_bar().iter().filter(|has| **has).count();
    until("it has a bar", || count(&app) == 1, || format!("{:?}", app.with_bar()));
    app.say("focus"); // the first one, which has none
    app.rest();
    app.say("menu View/Show Title Bar");
    until("the menu is for the one in front", || count(&app) == 2, || format!("{:?}", app.with_bar()));
    // With two windows the menu still follows: it says Hide now, which nobody wrote there at first.
    app.rest();
    app.say("menu View/Hide Title Bar");
    until("it says what a click does to that one now", || count(&app) == 1, || format!("{:?}", app.with_bar()));
}

/// What is typed and the Enter are for the panel only while it has the keyboard, and the shell tells its size only
/// while the terminal has it.
#[test]
fn the_menu_says_what_a_click_does_to_the_panel_as_it_is() {
    let mut app = App::open("menu-panel");
    let first = sofya_panes::name_after(Some(&app.folder));
    let first = first.as_str();
    app.until("it opens", &[first], 1);
    app.until_the_shell_answers();
    let wide = app.columns();
    app.run(&["new", "-d", "-s", "garden"]);
    app.say("menu View/Pin Panel");
    app.until_pinned(true);
    app.rest();
    app.say("menu View/Leave Panel"); // it opens with the keyboard, and stays when that goes back
    let narrow = app.columns();
    assert!(narrow < wide, "it's beside the terminal: {narrow} of {wide}");
    app.rest();
    app.say("menu View/Go to Panel");
    app.say("keys garden");
    app.enter_until(&["garden"]);
    app.until("what was typed was for the panel", &["garden"], 2);
    app.until_the_shell_answers();
    app.rest();
    app.say("menu View/Hide Panel"); // the key that pinned it, as the button there
    app.until_pinned(false);
    assert_eq!(app.columns(), wide, "it's closed");

    app.rest();
    app.say("menu View/Show Panel with Every Session");
    app.say(&format!("keys {}", &first[..5]));
    app.enter_until(&[first]);
    app.until("it was open, over the terminal", &[first], 1);
    app.rest();
    app.say("menu View/Show Panel with Every Session");
    app.rest();
    app.say("menu View/Hide Panel");
    assert_eq!(app.columns(), wide, "the terminal has the keyboard again");
    app.rest();
    app.say("menu View/Show Panel with Every Session");
    app.rest();
    app.say("menu View/Pin Panel"); // the one that is open
    app.until_pinned(true);
    app.rest();
    app.say("menu View/Hide Panel"); // also from the panel
    app.until_pinned(false);
    assert_eq!(app.columns(), wide, "closed from there");
}

#[test]
fn the_menus_leave_a_key_to_the_window_that_has_the_keyboard() {
    let mut app = App::open("offer");
    app.until_the_shell_answers();
    app.say("offer 17 t"); // the window would get it after this
    app.say("offer-beside 35 p"); // and what is behind the window about the app is left alone
    app.until_the_shell_answers(); // the panel would have the keyboard
    app.say("menu File/New Tab");
    app.until_list("only what was chosen", &[1, 2]);
    app.until_the_shell_answers();
    assert_eq!(app.list(), [1, 2]);
    app.say("offer-beside 13 w"); // that's for the window about the app
    app.say("offer-beside 17 t");
    app.until_list("a new tab is for any time", &[1, 2, 3]);
}

#[test]
fn no_item_does_anything_while_a_question_is_open() {
    let mut app = App::open("asking");
    app.until_the_shell_answers();
    app.keep_busy();
    let [keeps, asked] = ["keeps", "asked"].map(|name| app.folder.join(name));
    fs::write(&keeps, "File/New Tab").unwrap();
    app.press("13 w", "shift+command");
    until("it asks", || asked.exists(), String::new);
    fs::remove_file(keeps).unwrap(); // that cancels
    app.hear_labels();
    app.say("prefix 37 l");
    app.until_it_says("awake");
    assert_eq!(app.list(), [1]);
}

#[test]
fn a_key_opens_the_settings_or_the_page_about_them() {
    let mut app = App::open_with("settings-key", |folder| fs::write(folder.join("stays"), "").unwrap());
    app.until_the_shell_answers();
    let opened = app.folder.join("opened");
    let said = || fs::read_to_string(&opened).unwrap_or_default();
    app.press("43 ,", "command");
    until("the page", || said().ends_with("docs/settings.md\n"), said);
    let file = app.folder.join("home/.config/sofya/settings.json");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "{}").unwrap();
    let line = format!("-t {}\n", file.display());
    for (times, key) in ["down 43 , command", "offer 43 ,", "offer-beside 43 ,"].iter().enumerate() {
        app.say(key);
        until(key, || said().matches(&line).count() == times + 1, said);
    }
    assert_eq!(app.list(), [1], "and nothing else");

    let typed = app.folder.join("typed");
    let input = || fs::read_to_string(&typed).unwrap_or_default();
    app.say(&format!("text printf '\\033[>1u'; echo ready > {0}; cat >> {0}", typed.display()));
    until("a program that hears of keys with Command", || input() == "ready\n", input);
    app.say("down 43 , command");
    app.say("again 43 , command");
    app.say("up 43 , command");
    app.say("text end");
    until("what was typed", || input().contains("end"), input);
    assert_eq!(input(), "ready\nend\n", "a key that is held is not for the program");

    app.say("down 13 w command"); // nobody hears that it's up, with no window
    for held in ["command", "again+command", "again+command", "command"] {
        app.say(&format!("without-window , {held}"));
    }
    let times = || said().matches(&line).count();
    until("with no window", || times() >= 6, said);
    thread::sleep(Duration::from_millis(300)); // for one too many
    assert_eq!(times(), 6, "once for each time it's pressed: {}", said());
}
