//! Which sessions are plain, and that no others leave the list by themselves.

#![expect(clippy::unwrap_used, reason = "that's how a test says what broke")]

use std::{
    env, fs,
    io::Error,
    path::PathBuf,
    time::{Duration, Instant},
};

use sofya_panes::{List, Pane, Windows, listen};

struct Home(PathBuf);

impl Home {
    fn new(name: &str) -> (Self, List) {
        let home = env::temp_dir().join(format!("sofya-plain-{name}-{}", std::process::id()));
        let list = List::at(&home).unwrap();
        (Self(home), list)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// As a new tab does.
fn begin(list: &List, session: &str) -> u32 {
    let (session, automatic) = (session.to_owned(), Some(session.to_owned()));
    list.add(|_| Ok::<_, Error>(Pane { session, automatic, ..Pane::default() })).unwrap().number
}

/// As a command does, or a second window.
fn add(list: &List, session: &str) -> u32 {
    list.add(|_| Ok::<_, Error>(Pane { session: session.into(), ..Pane::default() })).unwrap().number
}

fn plain(list: &List) -> Vec<String> {
    let (panes, splits) = list.read_windows().unwrap();
    let windows = Windows::of(&panes, &splits);
    let mut found: Vec<_> = panes.iter().map(|pane| pane.session.clone()).collect();
    found.dedup();
    found.retain(|session| windows.is_plain(session));
    found
}

#[test]
fn a_session_is_plain_until_somebody_gives_a_name_or_a_second_window() {
    let (_home, list) = Home::new("until");
    let [one, two, three, four] = ["one", "two", "three", "four"].map(|name| begin(&list, name));
    add(&list, "made by its name");
    assert_eq!(plain(&list), ["four", "one", "three", "two"]);
    list.rename_session("two", "work").unwrap().unwrap();
    list.edit(three, |pane| pane.name = "logs".into()).unwrap();
    add(&list, "four");
    assert_eq!(plain(&list), ["one"]);
    list.edit(three, |pane| pane.name.clear()).unwrap();
    assert_eq!(plain(&list), ["one", "three"], "it has none again");
    list.remove(four).unwrap();
    assert_eq!(plain(&list), ["four", "one", "three"], "whichever of the two is left");
    list.rename_session("work", "two").unwrap().unwrap();
    list.rename_session("one", "one").unwrap().unwrap();
    assert_eq!(plain(&list), ["four", "three"], "a name that somebody gave, even if it's the same");
    assert!(list.has(one).unwrap() && list.has(two).unwrap());
}

/// Its tab looks as before: only the list knows.
#[test]
fn one_that_a_command_uses_stays_with_its_name() {
    let (_home, list) = Home::new("kept");
    let [used, other] = ["docs", "code"].map(|name| begin(&list, name));
    let pane = list.read().unwrap().into_iter().find(|pane| pane.number == used).unwrap();
    assert!(list.keep(&pane).unwrap());
    assert_eq!(plain(&list), ["code", "docs"]);
    for name in ["docs", "code"] {
        list.free_name(name).unwrap();
    }
    assert_eq!(plain(&list), ["code-2", "docs"], "what's typed in `docs` next would go to somebody else");
    assert!(!list.close_plain(used).unwrap() && list.has(used).unwrap());
    assert!(list.close_plain(other).unwrap() && !list.has(other).unwrap());
    list.remove(used).unwrap();
    assert!(!list.keep(&pane).unwrap(), "and nobody brings it back");
}

/// The tab where it was opened may go first, and nobody has ever named what is left.
#[test]
fn a_window_that_a_command_opened_out_of_sight_stays_when_it_is_the_last() {
    let (_home, list) = Home::new("last");
    let tab = begin(&list, "docs");
    let window = Pane { session: "docs".into(), kept: true, ..Pane::default() };
    let window = list.add(|_| Ok::<_, Error>(window)).unwrap().number;
    assert!(!list.close_plain(tab).unwrap(), "there are two");
    list.remove(tab).unwrap();
    assert!(!list.close_plain(window).unwrap() && list.has(window).unwrap());
}

#[test]
fn a_name_that_nobody_gave_is_there_for_whoever_wants_it() {
    let (_home, list) = Home::new("free");
    let [one, two] = ["docs", "code"].map(|name| begin(&list, name));
    add(&list, "docs-2");
    add(&list, "code");
    for name in ["docs", "code", "docs-2", "nobody"] {
        list.free_name(name).unwrap();
    }
    let session = |number| list.read().unwrap().into_iter().find(|pane| pane.number == number).unwrap().session;
    assert_eq!((session(one).as_str(), session(two).as_str()), ("docs-3", "code"), "with two windows its row shows it");
    assert_eq!(plain(&list), ["docs-3"], "still nobody's");
    add(&list, "docs");
    assert_eq!(plain(&list), ["docs-3"]);
}

/// Such a file has no `automatic`, and an older version keeps that field in the files that it writes.
#[test]
fn what_an_older_build_made_or_named_has_a_name() {
    let (_home, list) = Home::new("older");
    let [first, second] = ["docs", "code"].map(|name| begin(&list, name));
    let old = r#"{"session": "docs-2", "name": "", "order": 0, "folder": "/me/docs", "command": [], "visited": 5}"#;
    fs::write(list.place(9).file, old).unwrap();
    let file = list.place(second).file;
    let named = fs::read_to_string(&file).unwrap().replace(r#""session": "code""#, r#""session": "work""#);
    fs::write(&file, &named).unwrap();
    assert!(named.contains(r#""automatic": "code""#), "{named}");
    assert_eq!(plain(&list), ["docs"]);
    for number in [9, second] {
        assert!(!list.end_plain(number).unwrap() && list.has(number).unwrap());
    }
    list.visit(9).unwrap();
    list.rename_session("work", "code").unwrap().unwrap();
    add(&list, "docs-2");
    list.remove(first).unwrap();
    assert_eq!(plain(&list), [""; 0], "and nothing makes one of it later");
}

/// Half of the files don't have the new name yet, which is only in `renaming` until the next change.
#[test]
fn a_name_that_is_not_in_its_file_yet_counts() {
    let (_home, list) = Home::new("half");
    let pane = begin(&list, "docs");
    fs::write(list.folder().join("renaming"), format!(r#"{{"old":"docs","new":"work","panes":[{pane}]}}"#)).unwrap();
    assert_eq!(plain(&list), [""; 0]);
    list.visit(pane).unwrap();
    assert!(!fs::read_to_string(list.place(pane).file).unwrap().contains("automatic"));
}

/// If its shell had only waited, it would still have a server.
#[test]
fn one_that_sleeps_stays() {
    let (_home, list) = Home::new("sleeps");
    let pane = begin(&list, "docs");
    assert!(!list.end_plain(pane).unwrap() && list.has(pane).unwrap());
    assert!(!list.end_plain(99).unwrap());
}

/// It has nothing but a folder.
#[test]
fn one_that_sleeps_goes_when_its_tab_is_closed_and_only_if_it_is_plain() {
    let (_home, list) = Home::new("closed");
    let [plain, session, window, two, command] = ["a", "b", "c", "d", "e"].map(|name| begin(&list, name));
    let old = add(&list, "old");
    list.rename_session("b", "work").unwrap().unwrap();
    list.edit(window, |pane| pane.name = "logs".into()).unwrap();
    let second = add(&list, "d");
    list.edit(command, |pane| pane.command = vec!["/bin/sh".into()]).unwrap();
    for pane in [old, session, window, two, second, command, 99] {
        assert!(!list.close_plain(pane).unwrap() && list.has(pane).unwrap() == (pane != 99), "%{pane}");
    }
    let starting = fs::File::create(list.place(plain).lock).unwrap();
    starting.lock().unwrap();
    assert!(!list.close_plain(plain).unwrap() && list.has(plain).unwrap(), "a server that is only starting has it");
    starting.unlock().unwrap();
    assert!(list.close_plain(plain).unwrap() && !list.has(plain).unwrap());
    assert_eq!(fs::read_dir(list.folder()).unwrap().count(), 6, "nor anything else of it");
}

/// Its server was ended before it could take the pane off the list, so it's there again, asleep.
#[test]
fn one_that_was_there_as_its_mac_was_turned_off_stays() {
    let (_home, list) = Home::new("off");
    let pane = begin(&list, "docs");
    list.edit(pane, |pane| pane.ended = Some(999_999)).unwrap();
    assert!(!list.close_plain(pane).unwrap() && list.has(pane).unwrap());
    list.wake(pane).unwrap();
    assert!(list.close_plain(pane).unwrap(), "it was awake since");
}

#[test]
fn one_whose_server_does_not_answer_stays() {
    let (_home, list) = Home::new("silent");
    let pane = begin(&list, "docs");
    fs::write(list.place(pane).lock, format!("{} 1 99", std::process::id())).unwrap();
    let _server = listen(&list.place(pane).socket).unwrap();
    let start = Instant::now();
    assert!(!list.end_plain(pane).unwrap() && list.has(pane).unwrap());
    assert!(start.elapsed() < Duration::from_secs(3));
}
