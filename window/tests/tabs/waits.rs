//! A closed tab of another machine that its user wants back, and what is so until that machine answers: with no window open, and
//! when the app quits meanwhile.

use super::{
    far::{Machine, until},
    *,
};

fn open(name: &str) -> (App, Machine, [String; 2]) {
    let (mut app, mut machines) = App::with_machines(name, &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    // As one that was opened from the Dock, which goes on with no window.
    fs::write(app.folder.join("stays"), "").unwrap();
    app.open_again();
    app.until_the_shell_answers();
    app.type_in("--host box");
    let home = App::there(1, "home");
    app.until_tabs("a tab there", &[&here, &home]);
    assert_eq!(app.place(), machines[0].home());
    (app, machines.remove(0), [here, home])
}

impl App {
    /// The sessions of the tabs in each window but the first, as they were written down.
    fn beyond(&self) -> Vec<String> {
        let saved = fs::read(self.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let windows = saved["windows"].as_array().into_iter().flatten().skip(1);
        let tabs = windows.flat_map(|window| window["tabs"].as_array().into_iter().flatten());
        tabs.map(|tab| tab["session"].as_str().unwrap().to_owned()).collect()
    }

    /// Brings back the one of here, which goes before one that couldn't come just now, and then that one, to its side.
    fn reopen_both(&mut self, last: &str) {
        self.reopen_tab();
        until("the one before it", || self.beyond().len() == 1, || format!("{:?}", self.beyond()));
        assert!(!self.beyond()[0].contains('\u{1f}'), "{:?}", self.beyond());
        self.reopen_tab();
        until("and this one", || self.beyond().iter().any(|tab| tab == last), || format!("{:?}", self.beyond()));
    }
}

/// Closes the one of here, and then that one.
fn close_both(app: &mut App, there: &Machine, [here, home]: &[String; 2]) {
    app.press("18 1", "command");
    app.until("in the one of here", &[here, home], 1);
    app.close_tab();
    app.until_tabs("the other", &[home]);
    app.say("down 13 w command"); // with no window nobody hears that the key is up
    app.until_list("nothing is left here", &[]);
    there.until_numbers("nor there", &[]);
}

/// A window with a new shell of here came with it.
#[test]
fn a_far_tab_brought_back_with_no_window_comes_alone() {
    let (mut app, there, tabs) = open("alone");
    close_both(&mut app, &there, &tabs);
    app.say("without-window t shift+command");
    app.until_tabs("back", &[&tabs[1]]);
    assert_eq!(app.place(), there.home());
    assert_eq!(app.list(), [0; 0], "no shell of here began");
}

/// What was closed was forgotten with the first try that failed. And with no window the error would end the app.
#[test]
fn whoever_wants_a_far_tab_back_with_no_window_and_no_way_has_a_window_of_here() {
    let (mut app, there, tabs) = open("noway");
    close_both(&mut app, &there, &tabs);
    there.cut();
    app.say("without-window t shift+command");
    app.until_tabs("one of here", &[&tabs[0]]);
    app.until_the_shell_answers();
    there.mend();
    app.reopen_both(&tabs[1]);
}

/// Until it was back it was in no file, as a tab or as a closed one.
#[test]
fn a_far_tab_on_its_way_back_when_the_app_quits_can_still_be_brought_back() {
    let (mut app, there, [here, home]) = open("quits");
    app.keep_busy();
    let server = there.list.process(1).unwrap();
    app.close_tab();
    app.until_tabs("closed", &[&here]);
    app.open_again(); // and nobody goes to that machine
    app.until_the_shell_answers();
    let [asked, go] = ["asked-for", "go"].map(|name| app.folder.join(name));
    there.take_over(&format!(
        ": > {}; until [ -e {} ]; do sleep 0.05; done; exec $REAL \"$@\"",
        asked.display(),
        go.display()
    ));
    app.reopen_tab();
    until("the machine is asked", || asked.exists(), String::new);
    app.quit();
    fs::write(go, "").unwrap();
    app.process = App::start(&app.folder);
    app.until_the_shell_answers();
    assert_eq!(app.tabs(), [&*here]);
    app.reopen_tab();
    app.until_tabs("back", &[&here, &home]);
    assert_eq!((there.numbers(), there.list.process(1).unwrap()), (vec![1], server), "with what ran in it");
}

/// It says that it began one, and not which. What was closed is there for another try.
#[test]
fn a_far_tab_whose_machine_says_nothing_of_the_new_window_can_be_brought_back_later() {
    let (mut app, there, tabs) = open("mute");
    close_both(&mut app, &there, &tabs);
    // Only an answer has a number there. What a window is has more.
    there.take_over(r#"$REAL "$@" | sed -l "s/\"pane\":[0-9][0-9]*/\"pane\":null/g""#);
    app.say("without-window t shift+command");
    app.until_tabs("one of here", &[&tabs[0]]);
    app.until_the_shell_answers();
    there.take_over("exec $REAL \"$@\"");
    app.reopen_both(&App::there(1, "home-2")); // the first of them is still there
}

/// Whoever sees nothing come clicks on the app in the Dock, which reads what was written down: the tab was there too.
#[test]
fn a_far_tab_on_its_way_back_is_there_once_though_a_window_opens_meanwhile() {
    let (mut app, there, tabs) = open("dock");
    close_both(&mut app, &there, &tabs);
    let [asked, go] = ["asked-for", "go"].map(|name| app.folder.join(name));
    there.take_over(&format!(
        ": > {}; until [ -e {} ]; do sleep 0.05; done; exec $REAL \"$@\"",
        asked.display(),
        go.display()
    ));
    app.say("without-window t shift+command");
    until("the machine is asked", || asked.exists(), String::new);
    app.say("without-window dock");
    app.until_tabs("one of here", &[&tabs[0]]);
    app.until_the_shell_answers();
    let closed = || {
        let saved = fs::read(app.folder.join("windows.json")).unwrap_or_default();
        let saved: serde_json::Value = serde_json::from_slice(&saved).unwrap_or_default();
        let closed = saved["closed"].as_array().cloned().unwrap_or_default();
        closed.iter().filter(|closed| closed["window"]["tabs"][0]["session"] == *tabs[1]).count()
    };
    assert_eq!(closed(), 1, "it has yet to come");
    fs::write(go, "").unwrap();
    until("it came", || closed() == 0, || closed().to_string());
}
