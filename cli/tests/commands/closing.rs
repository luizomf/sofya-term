//! What ends when somebody closes one shell of a split window, or the tab that has all of it. The app asks for both by
//! the relay, as from another machine, and on its own it calls the same functions.

use std::{ffi::OsString, sync::mpsc};

use sofya_panes::{Conversation, Side, Spot, Start, Windows};

use super::{covered::Relay, *};

const APP: &str = "a1";

struct Garden {
    home: Home,
    relay: Relay,
}

impl Garden {
    fn new(name: &str) -> Self {
        let home = Home::new(name);
        let relay = Relay::new(&home);
        Self { home, relay }
    }

    /// A session with a window of two shells that wait, as two that its user opened. Nobody named it.
    fn two(&self, session: &str) -> [u32; 2] {
        let pane = Pane { session: session.into(), automatic: Some(session.into()), ..Pane::default() };
        let one = self.home.list.add(|_| Ok::<_, std::io::Error>(pane)).unwrap().number;
        [one, self.beside(one)]
    }

    fn beside(&self, one: u32) -> u32 {
        let spot = Spot { of: one, whole: false, with: None, side: Side::Right, share: 0.5 };
        let other = self.home.list.split(spot, |_| Pane::default()).unwrap().unwrap().number;
        [one, other].into_iter().filter(|pane| !self.home.list.is_awake(*pane)).for_each(|pane| self.wake(pane));
        other
    }

    /// As its tab does, and not as a command, which would count as having used it.
    fn wake(&self, pane: u32) {
        let (folder, list) = (self.home.folder.clone().into_os_string(), &self.home.list);
        let name = |name: &str| OsString::from(name);
        let environment = [
            (name("SHELL"), name("/bin/bash")), // in some places sh is a program that Sofya doesn't know
            (name("HOME"), folder.clone()),
            (name("HISTFILE"), name("/dev/null")),
            (name("SOFYA_STATE_DIR"), folder),
        ];
        let how = Start { environment: Some(&environment), size: Some([80, 24]), ..Start::default() };
        let server = PathBuf::from(env!("CARGO_BIN_EXE_sofya-cli")).with_file_name("sofya-server");
        let found = self.home.panes().into_iter().find(|found| found.number == pane).unwrap();
        list.start_with(&server, &found, how).unwrap();
        // Without a shell yet it's at rest too, and then it has no folder that the list doesn't know.
        let has_shell = || list.folder_of(&Pane { number: pane, ..Pane::default() }).is_some();
        self.home.until("a prompt", || has_shell() && list.is_at_rest(pane, None));
    }

    /// Types there as its user does.
    fn run_in(&self, pane: u32, line: &str) {
        self.home.run(&["send-keys", "-t", &format!("%{pane}"), line, "Enter"]).unwrap();
        self.home.list.edit(pane, |pane| pane.kept = false).unwrap();
        self.home.until("something that runs", || !self.home.list.is_at_rest(pane, None));
    }

    fn change(&self, pane: u32, change: impl FnOnce(&mut Pane)) {
        self.home.list.edit(pane, change).unwrap();
    }

    /// The panes of each window of a session, in the order of the row.
    fn row(&self, session: &str) -> Vec<Vec<u32>> {
        let (panes, splits) = self.home.list.read_windows().unwrap();
        let windows = Windows::of(&panes, &splits);
        windows.session(session).map(|window| window.panes().map(|pane| pane.number).collect()).collect()
    }

    fn has(&self, pane: u32) -> bool {
        self.home.list.has(pane).unwrap()
    }
}

/// Each of these alone is a reason for a shell to go on. In the first nothing is, and there it ends.
#[test]
fn a_split_that_is_closed_ends_only_if_nothing_speaks_against_it_and_else_is_a_window_of_its_own() {
    type Reason = (&'static str, fn(&Garden, [u32; 2]));
    let reasons: [Reason; 9] = [
        ("used", |garden, [_, two]| garden.change(two, |pane| pane.kept = true)),
        ("command", |garden, [_, two]| garden.change(two, |pane| pane.command = vec!["/bin/sh".into()])),
        ("said", |garden, [_, two]| garden.change(two, |pane| pane.conversation = Some(Conversation::default()))),
        ("off", |garden, [_, two]| garden.change(two, |pane| pane.ended = Some(999_999))),
        ("busy", |garden, [_, two]| garden.run_in(two, "sleep 100")),
        ("behind", |garden, [_, two]| garden.run_in(two, "sleep 100 &")),
        // A newer bash marks by itself that it's done, unless it still waits for something.
        ("marked", |garden, [_, two]| garden.run_in(two, r"printf '\033]133;C\007'; read -r line")),
        ("asleep", |garden, [_, two]| assert!(garden.home.list.sleep(two).unwrap())),
        // That app was away when the window was split, so it only knows of the other one.
        ("elsewhere", |garden, [one, _]| garden.home.list.note_tabs("b2", &[one].into()).unwrap()),
    ];
    let mut garden = Garden::new("close-split");
    let list = garden.home.list.clone();
    let mut tabs = std::collections::BTreeSet::new();
    let close = |two: u32| format!(r#"{{"CloseSplit":[{two},"{APP}"]}}"#);

    let [one, two] = garden.two("garden");
    list.rename_session("garden", "work").unwrap().unwrap();
    tabs.extend([one, two]);
    list.note_tabs(APP, &tabs).unwrap();
    garden.relay.order(&close(two));
    assert!(!garden.has(two), "its session has a name and a tab here, and neither is a reason");
    assert_eq!(garden.row("work"), [[one]]);
    assert!(list.is_awake(one));

    for (session, reason) in reasons {
        let [one, two] = garden.two(session);
        let after = garden.home.run(&["new-window", "-dP", "-t", session, "-F", "#{pane_id}"]).unwrap();
        let after: u32 = after.trim_start_matches('%').parse().unwrap();
        tabs.extend([one, two, after]);
        list.note_tabs(APP, &tabs).unwrap();
        reason(&garden, [one, two]);
        let server = list.process(two).unwrap();
        garden.relay.order(&close(two));
        assert_eq!(garden.row(session), [[one], [after], [two]], "{session}");
        assert_eq!(list.process(two).unwrap(), server, "{session}: the same shell");
    }
}

#[test]
fn a_split_goes_on_while_nobody_can_tell_which_windows_are_split_or_who_has_a_tab() {
    let mut garden = Garden::new("close-doubt");
    let [one, two] = garden.two("garden");
    fs::create_dir_all(garden.home.list.state().join("tabs")).unwrap();
    fs::write(garden.home.list.state().join("tabs/b2"), "[").unwrap();
    garden.relay.order(&format!(r#"{{"CloseSplit":[{two},"{APP}"]}}"#));
    assert_eq!(garden.row("garden"), [[one], [two]]);
    fs::remove_file(garden.home.list.state().join("tabs/b2")).unwrap();
    let three = garden.beside(two);
    fs::write(garden.home.list.folder().join("splits"), "[").unwrap();
    garden.relay.order(&format!(r#"{{"CloseSplit":[{three},"{APP}"]}}"#));
    garden.relay.order(&format!(r#"{{"CloseWindow":[{three},true]}}"#));
    assert!([one, two, three].into_iter().all(|pane| garden.home.list.is_awake(pane)));
}

/// All or none: a window with one shell less isn't what its user left.
#[test]
fn a_closed_tab_ends_all_the_shells_of_its_window_or_none() {
    type Reason = (&'static str, fn(&Garden, [u32; 2]));
    let reasons: [Reason; 6] = [
        ("used", |garden, [_, two]| garden.change(two, |pane| pane.kept = true)),
        ("said", |garden, [one, _]| garden.change(one, |pane| pane.conversation = Some(Conversation::default()))),
        ("busy", |garden, [one, _]| garden.run_in(one, "sleep 100")),
        ("behind", |garden, [_, two]| garden.run_in(two, "sleep 100 &")),
        ("named", |garden, [one, _]| assert!(garden.home.list.name_window(one, "tea").unwrap())),
        ("elsewhere", |garden, [_, two]| garden.home.list.note_tabs("b2", &[two].into()).unwrap()),
    ];
    let mut garden = Garden::new("close-window");
    for (session, reason) in reasons {
        let both = garden.two(session);
        reason(&garden, both);
        garden.relay.order(&format!(r#"{{"CloseWindow":[{},true]}}"#, both[0]));
        assert_eq!(garden.row(session), [both], "{session}");
        assert!(both.into_iter().all(|pane| garden.home.list.is_awake(pane)), "{session}");
    }

    // An older app closes one pane after the other, as if each had a window of its own.
    let both = garden.two("garden");
    for pane in both {
        garden.relay.order(&format!(r#"{{"Close":{pane}}}"#));
        garden.relay.order(&format!(r#"{{"LetGo":{pane}}}"#));
    }
    assert_eq!(garden.row("garden"), [both]);
    garden.relay.order(&format!(r#"{{"CloseWindow":[{},true]}}"#, both[1]));
    assert!(both.into_iter().all(|pane| !garden.has(pane)), "nothing spoke against it");

    // One that sleeps has nothing to lose, but its user may have put it to sleep to use it later.
    let both = garden.two("asleep");
    garden.home.list.sleep(both[1]).unwrap();
    garden.relay.order(&format!(r#"{{"CloseWindow":[{},false]}}"#, both[0]));
    assert_eq!(garden.row("asleep"), [both]);
    garden.relay.order(&format!(r#"{{"CloseWindow":[{},true]}}"#, both[0]));
    assert!(both.into_iter().all(|pane| !garden.has(pane)));
}

/// As with the same key twice in a row. Until the first one is gone, the window of the other looks as if it were in use.
#[test]
fn closing_one_shell_and_at_once_the_tab_of_the_last_ends_both() {
    let mut garden = Garden::new("close-twice");
    for close in ["Close", "CloseWindow"] {
        let [one, two] = garden.two("garden");
        garden.relay.send(&format!(r#"{{"CloseSplit":[{two},"{APP}"]}}"#));
        let last = if close == "Close" { one.to_string() } else { format!("[{one},true]") };
        garden.relay.send(&format!(r#"{{"{close}":{last}}}"#));
        garden.home.until("the end of both", || ![one, two].into_iter().any(|pane| garden.has(pane)));
    }
}

#[test]
fn a_shell_comes_back_beside_the_one_where_it_was() {
    let mut garden = Garden::new("close-back");
    let [one, two] = garden.two("garden");
    garden.run_in(two, "sleep 100");
    garden.relay.order(&format!(r#"{{"CloseSplit":[{two},"{APP}"]}}"#));
    assert_eq!(garden.row("garden"), [[one], [two]]);
    let spot = format!(r#"{{"of":{one},"whole":false,"side":"Left","share":0.25}}"#);
    garden.relay.order(&format!(r#"{{"Join":[{two},{spot}]}}"#));
    assert_eq!(garden.row("garden"), [[two, one]]);
    let new = garden.relay.order(&format!(r#"{{"Split":[{spot},"/usr"]}}"#)).pane.unwrap();
    assert_eq!(garden.row("garden"), [[two, new, one]]);
    let pane = garden.home.panes().into_iter().find(|pane| pane.number == new).unwrap();
    assert_eq!((pane.folder.as_deref(), garden.home.list.is_awake(new)), (Some(std::path::Path::new("/usr")), false));
}

/// An app that quits doesn't wait, and has no tab with them: they are all idle right now and nobody wants them, or all
/// of them stay. The first must not end before the others are looked at.
#[test]
fn a_window_that_is_left_over_ends_at_once_with_all_its_shells_or_none() {
    let garden = Garden::new("left-over");
    let list = &garden.home.list;
    let ends = |why: &str, panes: [u32; 2], wanted: bool| {
        assert_eq!(panes.map(|pane| list.is_idle_plain_window(pane)), [wanted; 2], "{why}");
        assert_eq!(list.end_plain_window(panes[0]).unwrap(), wanted, "{why}");
        assert_eq!(panes.map(|pane| garden.has(pane)), [!wanted; 2], "{why}");
    };
    let busy = garden.two("busy");
    garden.run_in(busy[1], "sleep 100");
    ends("one is busy", busy, false);
    let asleep = garden.two("asleep");
    assert!(list.sleep(asleep[1]).unwrap());
    ends("one sleeps, for later", asleep, false);
    let kept = garden.two("kept");
    garden.change(kept[1], |pane| pane.kept = true);
    ends("a command used one", kept, false);

    let free = garden.two("free");
    let other = list.place(garden.two("other")[0]).file;
    let whole = fs::read(&other).unwrap();
    fs::write(&other, "{\"sess").unwrap();
    ends("a pane that can't be read may be of this window", free, false);
    assert!(!list.close_window(free[0], true, || false).unwrap());
    fs::write(&other, whole).unwrap();
    ends("nothing speaks against it", free, true);
}

/// Whoever puts one to sleep while its closed tab waits for it wants it later.
#[test]
fn a_shell_that_is_put_to_sleep_while_it_is_being_closed_stays() {
    let garden = Garden::new("closing-asleep");
    let panes = garden.two("garden");
    let fresh = garden.beside(panes[1]);
    garden.run_in(fresh, "sleep 100"); // what has just begun may only run its startup files, so it gets a while
    let list = garden.home.list.clone();
    let (tell, looked) = mpsc::channel();
    // It asks this after each look at them. One that slept before the first look would be as any that sleeps.
    let gives_up = move || tell.send(()).is_err();
    let closes = thread::spawn(move || list.close_window(panes[0], true, gives_up).unwrap());
    looked.recv().unwrap();
    garden.home.list.sleep(fresh).unwrap();
    assert!(!closes.join().unwrap());
    assert!([panes[0], panes[1], fresh].into_iter().all(|pane| garden.has(pane)));
}
