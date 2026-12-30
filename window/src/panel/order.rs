//! What moves by itself in the panel, and when: tests of all of it together.

use std::{collections::HashMap, os::unix::net::UnixStream};

use sofya_panes::Pane;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::{
    Wish, place,
    rows::{Entry, Item, Rows, Session},
    tests::Stage,
};
use crate::{
    calls::{Sign, Told},
    far::{self, Far},
    saved::SavedTab,
    tab::Tab,
};

const NONE: ModifiersState = ModifiersState::empty();

/// A pinned panel, and some tabs of three windows, all awake: the first tab has the panes 1 to 3, the second 4 to 6.
struct Pinned {
    stage: Stage,
    here: u32,
    told: HashMap<u32, Told>,
    _servers: Vec<UnixStream>,
}

impl Pinned {
    fn new(name: &str, tabs: u32) -> Self {
        let mut stage = Stage::new(name, tabs + 2);
        stage.panes.iter_mut().for_each(|pane| pane.visited = pane.number.into());
        stage.tabs = (0..tabs).map(|index| tab(&stage.panes, &format!("garden-{index:02}"))).collect();
        let mut servers = vec![];
        for view in stage.tabs.iter_mut().flat_map(|tab| &mut tab.views) {
            let (stream, server) = sofya_kernel::pair().unwrap();
            view.link_to(stream, |_| ());
            servers.push(server);
        }
        let mut pinned = Self { stage, here: 0, told: HashMap::new(), _servers: servers };
        pinned.stage.open([true, false]);
        pinned.go(3);
        pinned
    }

    fn go(&mut self, pane: u32) {
        let last = self.stage.panes.iter().map(|pane| pane.visited).max().unwrap();
        self.stage.panes.iter_mut().find(|one| one.number == pane).unwrap().visited = last + 1;
        self.here = pane;
        self.list();
    }

    /// The list changed.
    fn list(&mut self) {
        self.stage.panel.take(self.stage.panes.clone(), &self.stage.tabs, &self.stage.list, |_, _| ());
        self.follow();
    }

    fn follow(&mut self) {
        self.stage.panel.follow(&self.stage.tabs, self.here, &self.told);
    }

    fn sign(&mut self, pane: u32, sign: Option<Sign>) {
        self.told.insert(pane, Told { sign, ..Told::default() });
        self.follow();
    }

    fn sleep(&mut self, pane: u32) {
        let mut views = self.stage.tabs.iter_mut().flat_map(|tab| &mut tab.views);
        views.find(|view| view.pane.number == pane).unwrap().end(None);
        self.follow();
    }

    fn rows(&self) -> &Rows {
        &self.stage.panel.open.as_ref().unwrap().rows
    }

    /// Those that show, from the top.
    fn panes(&self) -> Vec<u32> {
        self.rows().groups().iter().flat_map(|group| &group.rows).map(|row| row.entry.pane).collect()
    }

    fn point(&mut self) {
        let [left, top, ..] = self.stage.panel.area().unwrap();
        self.stage.panel.point([f64::from(left + 60), f64::from(top + 150)]);
    }
}

fn tab(panes: &[Pane], session: &str) -> Tab {
    Tab::new(&SavedTab { session: session.into(), ..SavedTab::default() }, panes).unwrap()
}

#[test]
fn a_pinned_panel_follows_what_its_user_does_with_nobody_in_it() {
    let mut pinned = Pinned::new("live", 1);
    assert_eq!(pinned.panes(), [3, 2, 1]);
    pinned.go(1);
    assert_eq!(pinned.panes(), [1, 3, 2], "the last used first");
    pinned.sign(2, Some(Sign::Needs));
    assert_eq!(pinned.panes(), [2, 1, 3], "and before it who needs them");
    pinned.sign(2, Some(Sign::Works));
    assert_eq!(pinned.panes(), [1, 3, 2]);
    pinned.stage.tabs[0].views[1].printed = true;
    pinned.sign(3, Some(Sign::Works));
    pinned.sign(2, Some(Sign::Ended));
    assert_eq!(pinned.panes(), [1, 3, 2], "nothing moves for what a program prints or says that it did");
}

#[test]
fn nothing_moves_under_the_hand_of_its_user_and_all_of_it_does_when_they_leave() {
    let mut pinned = Pinned::new("still", 1);
    pinned.point();
    pinned.go(1);
    pinned.sign(2, Some(Sign::Needs));
    assert_eq!(pinned.panes(), [3, 2, 1], "the mouse is in it");
    assert!(pinned.stage.panel.forget_mouse());
    assert_eq!(pinned.panes(), [2, 1, 3]);
    pinned.stage.panel.begin_typing();
    pinned.go(3);
    pinned.sign(2, None);
    assert_eq!(pinned.panes(), [2, 1, 3], "the keyboard is");
    pinned.point();
    pinned.stage.panel.leave();
    assert_eq!(pinned.panes(), [2, 1, 3], "and the mouse still is");
    pinned.stage.panel.forget_mouse();
    assert_eq!(pinned.panes(), [3, 1, 2]);
}

/// Whoever types in the terminal may have left the mouse over the panel.
#[test]
fn a_click_of_a_mouse_that_rests_goes_nowhere_once_the_rows_have_moved() {
    for moves_later in [false, true] {
        let mut pinned = Pinned::new(&format!("rests-{moves_later}"), 1);
        pinned.point();
        if moves_later {
            pinned.stage.panel.forget_mouse();
            assert!(matches!(pinned.stage.panel.click(false), Wish::Go { .. }), "nothing has moved");
        }
        pinned.go(1);
        pinned.sign(2, Some(Sign::Needs));
        pinned.stage.panel.forget_mouse();
        assert_eq!(pinned.panes(), [2, 1, 3]);
        assert_eq!(pinned.stage.panel.click(false), Wish::Nothing, "{moves_later}");
        pinned.point();
        assert!(matches!(pinned.stage.panel.click(false), Wish::Go { .. }), "it moved, and its user saw what's there");
    }
}

#[test]
fn the_wheel_stays_where_it_was_when_the_order_changes() {
    let mut pinned = Pinned::new("wheel-stays", 12);
    pinned.stage.panel.scroll(60.0);
    let scroll = |pinned: &Pinned| pinned.stage.panel.open.as_ref().unwrap().scroll;
    assert_eq!(scroll(&pinned), 60);
    pinned.go(1);
    pinned.sign(2, Some(Sign::Needs));
    assert_eq!((scroll(&pinned), pinned.panes()[0]), (60, 2));
}

#[test]
fn one_put_to_sleep_leaves_those_awake_at_once() {
    let mut pinned = Pinned::new("sleeps", 2);
    let asleep = |pinned: &Pinned| pinned.rows().fold().unwrap().windows;
    assert_eq!((pinned.panes(), asleep(&pinned)), (vec![3, 2, 1, 6, 5, 4], 6));
    pinned.told.insert(2, Told { sign: Some(Sign::Works), ..Told::default() });
    pinned.sleep(2);
    assert_eq!((pinned.panes(), asleep(&pinned)), (vec![3, 1, 6, 5, 4], 7));
    pinned.point();
    pinned.sleep(5);
    assert_eq!(pinned.panes(), [3, 1, 6, 5, 4], "it stays under the mouse");
    let group = pinned.rows().groups().iter().find(|group| group.has(&Item::Window(5))).unwrap();
    assert!(group.asleep && !group.rows[0].entry.awake, "but it shows that it sleeps");
    pinned.stage.panel.forget_mouse();
    assert_eq!((pinned.panes(), asleep(&pinned)), (vec![3, 1, 6, 4], 8));
}

#[test]
fn what_sleeps_stays_listed_until_its_user_closes_it() {
    let mut pinned = Pinned::new("listed", 1);
    let is_open = |pinned: &Pinned| pinned.rows().fold().unwrap().is_open;
    assert!(!is_open(&pinned) && !pinned.stage.panel.is_unfolded());
    pinned.stage.panel.begin_typing();
    assert_eq!(pinned.stage.press(&Key::Named(NamedKey::End), None, NONE), Wish::Nothing);
    assert_eq!(pinned.stage.enter(), Wish::Keep, "for the next time that the app opens too");
    assert!(is_open(&pinned));
    pinned.stage.write("garden");
    pinned.stage.panel.leave();
    assert!(is_open(&pinned), "after a search");
    pinned.go(1);
    pinned.stage.panel.begin_typing();
    assert!(is_open(&pinned), "after a jump");
    pinned.stage.panel.close();
    pinned.stage.open([true, false]);
    pinned.follow();
    assert!(is_open(&pinned), "after it was closed");
    pinned.stage.panel.begin_typing();
    pinned.stage.press(&Key::Named(NamedKey::End), None, NONE);
    let at = pinned.rows().cursor().cloned();
    assert_eq!((at, pinned.stage.enter()), (Some(Item::Fold), Wish::Keep));
    assert!(!is_open(&pinned) && !pinned.stage.panel.is_unfolded());
}

#[test]
fn each_window_is_with_the_tab_where_it_is_or_would_open() {
    let pane = |(number, session): (u32, &str)| Pane { number, session: session.into(), ..Pane::default() };
    let begin = |names: &[&str]| {
        let panes: Vec<_> = (1..).zip(names.iter().copied()).map(pane).collect();
        names.iter().map(|name| tab(&panes, name)).collect::<Vec<_>>()
    };
    let there = |name: &str, slot: u32| far::session_like(Far::pane(slot, 1), name);
    let [one, other, third] = [String::from("docs"), there("docs", 1), there("docs", 2)];
    let tabs = begin(&[&one, &other, &third]);
    assert_eq!([&one, &other, &third].map(|name| place(&tabs, name)), [0, 1, 2]);
    let loose = [String::from("notes"), there("notes", 1), there("notes", 2), there("notes", 3)];
    let places = |tabs: &[Tab]| loose.iter().map(|name| place(tabs, name)).collect::<Vec<_>>();
    assert_eq!(places(&tabs), [0, 1, 2, 3], "each machine has one tab, and the last has none");
    let tabs = begin(&[&other, "garden", &one]);
    assert_eq!(places(&tabs), [3, 0, 3, 3], "it would open in either, and is in none");
    assert_eq!(places(&begin(&["garden"])), [0; 4], "there's nowhere else");
}

#[test]
fn a_tab_has_its_windows_together_and_a_new_one_goes_to_its_own() {
    let session = |pane: u32, name: &str, tab, awake, visited| {
        let entry = Entry { pane, number: 1, awake, visited, ..Entry::default() };
        Session { key: name.into(), name: name.into(), tab, entries: vec![entry], ..Session::default() }
    };
    let order = |rows: &Rows| rows.groups().iter().map(|group| (group.tab, group.name.clone())).collect::<Vec<_>>();
    let named = |all: &[(usize, &str)]| all.iter().map(|(tab, name)| (*tab, (*name).into())).collect::<Vec<_>>();
    let mut all = vec![
        session(1, "shed", 0, true, 1),
        session(2, "attic", 1, true, 9),
        session(3, "barn", 0, true, 5),
        session(4, "yard", 1, false, 0),
        session(5, "well", 0, false, 0),
    ];
    let mut rows = Rows::default();
    rows.follow(all.clone());
    rows.sort();
    assert_eq!(order(&rows), named(&[(0, "barn"), (0, "shed"), (1, "attic"), (0, "well"), (1, "yard")]));
    assert_eq!(rows.cursor(), Some(&Item::Window(2)), "Enter goes to the last one, whatever its tab");
    // The tabs change places, and a window comes: only the new one looks for its place.
    for session in &mut all {
        session.tab = 1 - session.tab;
    }
    all.push(session(6, "gate", 0, true, 0));
    rows.follow(all);
    let still = [(0, "barn"), (0, "shed"), (0, "gate"), (1, "attic"), (0, "well"), (1, "yard")];
    assert_eq!(order(&rows), named(&still));
    rows.order();
    let after = [(0, "attic"), (0, "gate"), (1, "barn"), (1, "shed"), (0, "yard"), (1, "well")];
    assert_eq!(order(&rows), named(&after));
}

#[test]
fn what_sleeps_on_two_machines_is_not_mixed_in_a_group() {
    let session = |pane: u32, name: &str, host: Option<&str>| {
        let entry = Entry { pane, number: 1, ..Entry::default() };
        let (key, name, host) = (pane.to_string(), name.into(), host.map(Into::into));
        Session { key, name, host, entries: vec![entry], ..Session::default() }
    };
    let mut rows = Rows::default();
    rows.follow(vec![
        session(1, "barn · studio", Some("studio")),
        session(2, "shed", None),
        session(3, "attic · studio", Some("studio")),
        session(4, "barn", None),
    ]);
    rows.sort();
    let panes = rows.groups().iter().map(|group| group.rows[0].entry.pane);
    assert_eq!(panes.collect::<Vec<_>>(), [4, 2, 3, 1], "this one first");
}
