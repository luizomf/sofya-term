//! What moves by itself in the panel, and when: tests of all of it together.

use std::{collections::HashMap, os::unix::net::UnixStream};

use sofya_panes::Pane;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::{
    Machine, Wish, in_order,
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

    /// Has the mouse in the first row, this far from its left.
    fn point_at(&mut self, right: i32) {
        let [left, top, ..] = self.stage.panel.area().unwrap();
        self.stage.panel.point([f64::from(left + right), f64::from(top + 150)]);
    }

    fn point(&mut self) {
        self.point_at(60);
    }

    /// As it comes from a Mac: where the mouse is, and that it clicked.
    fn click(&mut self) -> Wish {
        self.point();
        self.stage.panel.click(false)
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
            assert_eq!(pinned.click(), Wish::Go { pane: 3, new_tab: false }, "nothing has moved");
        }
        pinned.go(1);
        pinned.sign(2, Some(Sign::Needs));
        pinned.stage.panel.forget_mouse();
        assert_eq!(pinned.panes(), [2, 1, 3]);
        assert_eq!(pinned.click(), Wish::Nothing, "{moves_later}");
        assert_eq!(pinned.click(), Wish::Go { pane: 2, new_tab: false }, "its user saw what's there by now");
    }
    let mut pinned = Pinned::new("rests-aside", 1);
    pinned.point();
    pinned.stage.panes[0].visited = 3;
    pinned.list();
    pinned.stage.panel.forget_mouse();
    assert_eq!(pinned.panes(), [3, 1, 2]);
    assert_eq!(pinned.click(), Wish::Go { pane: 3, new_tab: false }, "only others have moved");
    pinned.stage.panel.forget_mouse();
    pinned.go(2);
    pinned.point_at(61);
    assert_eq!(pinned.stage.panel.click(false), Wish::Go { pane: 2, new_tab: false }, "the mouse moved after they did");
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
fn this_machine_comes_first_then_those_with_a_tab_and_then_the_others_by_name() {
    let there = |slot: u32| far::session_like(Far::pane(slot, 1), "docs");
    let begin = |names: &[&str]| {
        let pane = |(number, session): (u32, &str)| Pane { number, session: session.into(), ..Pane::default() };
        let panes: Vec<_> = (1..).zip(names.iter().copied()).map(pane).collect();
        names.iter().map(|name| tab(&panes, name)).collect::<Vec<_>>()
    };
    let machine = |(slot, host): (u32, &str)| (slot, Machine { host: host.into(), ..Machine::default() });
    let machines = [(1, "studio"), (2, "attic"), (3, "well"), (4, "barn")].map(machine).into();
    let order = |tabs: &[&str]| in_order(&machines, &begin(tabs)).into_iter().map(Option::unwrap_or_default);
    let [studio, well] = [there(1), there(3)];
    assert_eq!(order(&["docs"]).collect::<Vec<_>>(), [0, 2, 4, 1, 3]);
    for tabs in [&[&well, "docs", &studio][..], &[&well, &studio], &[&well, "docs", &studio, "garden", "shed"]] {
        assert_eq!(order(tabs).collect::<Vec<_>>(), [0, 3, 1, 2, 4], "{tabs:?}");
    }
}

#[test]
fn a_machine_has_who_needs_its_user_first_and_then_each_tab_with_its_windows() {
    let session = |name: &str, [place, tab]: [usize; 2], entries: &[(u32, bool, u64)]| {
        let entry = |(pane, awake, visited): &(u32, bool, u64)| Entry {
            pane: *pane,
            number: 1,
            awake: *awake,
            visited: *visited,
            ..Entry::default()
        };
        let host = (place > 0).then(|| "attic".into());
        Session { key: name.into(), name: name.into(), host, place, tab, entries: entries.iter().map(entry).collect() }
    };
    let panes = |rows: &Rows| -> Vec<u32> {
        rows.groups().iter().flat_map(|group| &group.rows).map(|row| row.entry.pane).collect()
    };
    const NO_TAB: usize = usize::MAX;
    let mut all = vec![
        session("yard", [1, NO_TAB], &[(1, true, 30), (2, false, 0)]),
        session("shed", [0, NO_TAB], &[(3, true, 20), (4, false, 0)]),
        session("well", [0, 2], &[(5, true, 1), (6, true, 9)]),
        session("barn", [0, 0], &[(7, true, 8), (8, true, 3), (9, false, 0)]),
        session("gate", [1, 1], &[(10, true, 2)]),
    ];
    let mut rows = Rows::default();
    rows.follow(all.clone());
    rows.sort();
    assert_eq!(panes(&rows), [7, 8, 6, 5, 3, 10, 1, /* asleep */ 9, 4, 2]);
    assert_eq!(rows.cursor(), Some(&Item::Window(1)), "Enter goes to the last one, wherever it is");
    all[1].entries[0].sign = Some(Sign::Needs);
    rows.follow(all.clone());
    rows.order();
    assert_eq!(panes(&rows)[..6], [3, 7, 8, 6, 5, 10], "it waits for them, and has no tab");
    // The machines change places while its user is there, and windows come: only the new ones look for their place.
    for session in &mut all {
        session.place = 1 - session.place;
    }
    all.push(session("dock", [1, NO_TAB], &[(11, true, 0), (12, false, 0)]));
    all.last_mut().unwrap().host = None;
    rows.follow(all);
    assert_eq!(panes(&rows), [3, 7, 8, 6, 5, 11, 10, 1, /* asleep */ 12, 9, 4, 2]);
    rows.order();
    assert_eq!(panes(&rows), [10, 1, 3, 7, 8, 6, 5, 11, /* asleep */ 2, 9, 12, 4]);
}
