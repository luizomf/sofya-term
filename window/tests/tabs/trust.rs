//! Whose word a tab takes: a machine at the end of an ssh may print anything, and say that it's any machine. As in far.rs a
//! machine is a folder here, and `just test-far` has a real one that prints.

use super::{
    come::begin,
    far::{Machine, until},
    *,
};

impl Machine {
    fn state(&self) -> PathBuf {
        self.home().parent().unwrap().join("state")
    }

    /// As if somebody had typed `sofya` there and it waited for the window, with this word. Whoever has the machine can do it.
    fn ask(&self, word: &str) -> PathBuf {
        let asked = self.state().join("asked");
        let _ = DirBuilder::new().mode(0o700).create(&asked); // it may be there
        fs::write(asked.join(word), r#"{"pane":null,"folder":null}"#).unwrap();
        asked.join(word)
    }
}

impl App {
    /// Has the program in front print what `sofya` does when it asks for the window. Nobody types its name.
    fn print(&mut self, word: &str) {
        self.say(&format!("text printf '\\033]7501;state=clear:id=%s/come/{word}\\007' sofya"));
    }

    fn machines(&self) -> serde_json::Value {
        let saved = fs::read(self.folder.join("machines.json")).unwrap_or_default();
        serde_json::from_slice(&saved).unwrap_or_default()
    }
}

/// An ssh that somebody only logged in by is a program like any other, and what's at its end has no say over the tab. With the
/// name typed here, it has, and from then on that machine is taken at its word: it's one of the user's.
#[test]
fn a_machine_gets_a_tab_when_its_name_was_typed_here_and_not_for_what_it_prints() {
    let (mut app, machines, here, _) = begin("trust", &["box"]);
    let there = &machines[0];
    app.ssh("box", &there.home());
    let asked = there.ask(&"a".repeat(32));
    // It may wait for any Enter to do it: this one is of a line with something else.
    app.print(&"a".repeat(32));
    thread::sleep(Duration::from_millis(1500));
    assert_eq!(app.place(), there.home(), "at the prompt of the ssh");
    assert_eq!((app.tabs(), app.seen()), (vec![here.clone()], [vec![1], vec![1]]));
    assert!(asked.exists() && there.numbers().is_empty(), "nobody went there, not even to ask");
    assert_eq!(app.machines(), serde_json::Value::Null, "and no machine is written down");

    // By a line that doesn't spell it, as one of the history: `sofya` there says what to do, and waits for it.
    app.say("text s=sofya; $s");
    thread::sleep(Duration::from_secs(4));
    assert_eq!(app.tabs(), std::slice::from_ref(&here), "nobody typed it yet");
    // Key by key, as fingers do it, with something else typed before the answer is there.
    app.say("keys sofya");
    app.press("36 enter", "");
    app.say("text true");
    let home = App::there(1, "home");
    app.until_tabs("typed, it's a tab of that machine", &[&home]);
    assert!(asked.exists(), "with the word of the one that was typed");
    app.press("11 b", "control");
    app.press("2 d", "");
    app.until_tabs("back", &[&here]);
    assert_eq!(app.place(), there.home());

    // Whoever went there before gets there again by a line of the history, an alias, or a script, which no keys spell.
    app.print(&"a".repeat(32));
    app.until_tabs("where a tab was before, the word is enough", &[&home]);
    until("and it was taken", || !asked.exists(), String::new);
}

/// `cave` was taken over, and says that it's `box`, which is away. Before, the tabs of `box` went to `cave` from then on, at each
/// start of the app too.
#[test]
fn a_machine_that_says_that_it_is_another_one_gets_none_of_its_tabs() {
    let (mut app, machines, here, _) = begin("pose", &["box", "cave"]);
    let [first, second] = &machines[..] else { panic!() };
    let tabs = [here, App::there(2, "home"), App::there(1, "home")]; // each opens beside the first
    for (host, there) in [("box", first), ("cave", second)] {
        app.press("18 1", "command");
        app.until_the_shell_answers();
        app.type_in(&format!("--host {host}"));
        until("a tab there", || app.tabs().len() == usize::from(host == "cave") + 2, || format!("{:?}", app.tabs()));
        app.until_the_shell_answers();
        assert_eq!(app.place(), there.home());
    }
    assert_eq!(app.tabs(), tabs);
    let ways = |app: &App| {
        let machines = app.machines();
        [0, 1].map(|at| machines[at]["way"].to_string())
    };
    assert_eq!(ways(&app), [r#"[["box"]]"#, r#"[["cave"]]"#]);

    first.cut();
    fs::copy(first.state().join("machine"), second.state().join("machine")).unwrap();
    app.press("18 1", "command");
    app.until_the_shell_answers();
    let said = app.folder.join("said");
    app.say(&format!("text {SOFYA} --host cave 2> {}", said.display()));
    let read = || fs::read_to_string(&said).unwrap_or_default();
    until("it says why not", || read().ends_with('\n'), read);
    assert!(read().contains("it was another one before"), "{}", read());
    assert_eq!((app.tabs(), ways(&app)), (tabs.to_vec(), [r#"[["box"]]"#.to_owned(), r#"[["cave"]]"#.to_owned()]));

    // The next app asks each by its own way, as this one did.
    app.open_again();
    app.until_the_shell_answers();
    thread::sleep(Duration::from_secs(2));
    assert_eq!((app.tabs(), ways(&app)), (tabs.to_vec(), [r#"[["box"]]"#.to_owned(), r#"[["cave"]]"#.to_owned()]));
    first.mend();
    app.press("20 3", "command");
    assert_eq!(app.place(), first.home(), "the tab of the first is of the first");
}
