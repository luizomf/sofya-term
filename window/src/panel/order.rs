//! Tests of what moves by itself in the panel, and when.

use std::{collections::HashMap, os::unix::net::UnixStream, time::Instant};

use sofya_panes::Pane;
use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::{
    Other, Panel, Wish,
    recent::{Card, over},
    rows::{Entry, Item, Rows, Session},
    tests::Stage,
};
use crate::{
    calls::{Sign, Told},
    far::Far,
    saved::SavedTab,
    shells::Listed,
    tab::Tab,
    view::View,
};

const NONE: ModifiersState = ModifiersState::empty();

/// A pinned panel, and tabs of three panes, all awake: the first tab has the panes 1 to 3, the second 4 to 6.
struct Pinned {
    stage: Stage,
    here: u32,
    told: HashMap<u32, Told>,
    /// The other ends of the links. A pane is awake while its own is open.
    servers: Vec<UnixStream>,
}

impl Pinned {
    fn new(name: &str, tabs: u32) -> Self {
        let mut stage = Stage::new(name, tabs + 2);
        stage.panes.iter_mut().for_each(|pane| pane.visited = pane.number.into());
        stage.tabs = (0..tabs).map(|index| tab(&stage.panes, &format!("garden-{index:02}"))).collect();
        let mut servers = vec![];
        for view in stage.tabs.iter_mut().flat_map(Tab::views_mut) {
            let (stream, server) = sofya_kernel::pair().unwrap();
            view.link_to(stream, |_| ());
            servers.push(server);
        }
        let mut pinned = Self { stage, here: 0, told: HashMap::new(), servers };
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

    fn list(&mut self) {
        self.stage.panel.take(self.stage.panes.clone().into(), &self.stage.tabs, &self.stage.list, |_, _| ());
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
        let views = self.stage.tabs.iter_mut().flat_map(Tab::views_mut);
        views.filter(|view| view.pane.number == pane).for_each(|view| view.end(None));
        self.follow();
    }

    fn rows(&self) -> &Rows {
        &self.stage.panel.open.as_ref().unwrap().rows
    }

    fn panes(&self) -> Vec<u32> {
        self.rows().groups().iter().flat_map(|group| &group.rows).map(|row| row.entry.pane).collect()
    }

    fn point_at(&mut self, right: i32) {
        let [left, top, ..] = self.stage.panel.area().unwrap();
        self.stage.panel.point([f64::from(left + right), f64::from(top + 150)]);
    }

    fn point(&mut self) {
        self.point_at(60);
    }

    /// A click as a Mac sends it: first the place of the mouse, and then the button.
    fn click(&mut self) -> Wish {
        self.point();
        self.stage.panel.click(false)
    }
}

fn tab(panes: &[Pane], session: &str) -> Tab {
    Tab::new(&SavedTab { session: session.into(), ..SavedTab::default() }, &Listed::from(panes.to_vec()).windows())
        .unwrap()
}

#[test]
fn a_window_is_where_it_was_unless_it_needs_its_user() {
    let mut pinned = Pinned::new("live", 1);
    assert_eq!(pinned.panes(), [1, 2, 3], "by number, and they're in the third");
    pinned.go(2);
    assert_eq!(pinned.panes(), [1, 2, 3], "to go somewhere moves nothing");
    pinned.sign(3, Some(Sign::Needs));
    assert_eq!(pinned.panes(), [3, 1, 2], "with nobody in the panel");
    pinned.sign(3, Some(Sign::Works));
    assert_eq!(pinned.panes(), [1, 2, 3]);
    pinned.stage.tabs[0].views_mut().nth(1).unwrap().printed = true;
    pinned.sign(2, Some(Sign::Ended));
    assert_eq!(pinned.panes(), [1, 2, 3], "nor what a program prints or says that it did");
    pinned.sign(3, Some(Sign::OtherAsks));
    assert_eq!(pinned.panes(), [1, 2, 3], "nor what an agent asks another, which may take a second to answer");
}

#[test]
fn nothing_moves_while_its_user_goes_from_one_to_another_and_all_of_it_does_after_that() {
    let mut pinned = Pinned::new("walk", 2);
    assert_eq!(pinned.stage.panel.on_top(), Some((vec![1, 2, 3, 4, 5, 6], Some(3))));
    assert!(!pinned.stage.panel.hold(true));
    pinned.sign(5, Some(Sign::Needs));
    pinned.go(4);
    assert_eq!(pinned.stage.panel.on_top(), Some((vec![1, 2, 3, 4, 5, 6], Some(4))));
    pinned.point();
    pinned.stage.panel.forget_mouse();
    assert_eq!(pinned.panes(), [1, 2, 3, 4, 5, 6], "each of the keys makes it forget the mouse");
    assert!(pinned.stage.panel.hold(false));
    assert_eq!(pinned.panes(), [5, 1, 2, 3, 4, 6]);
    // What sleeps meanwhile stays there too, and only the one who walks knows to leave it out.
    pinned.stage.panel.hold(true);
    pinned.sleep(1);
    assert_eq!(pinned.stage.panel.on_top(), Some((vec![5, 1, 2, 3, 4, 6], Some(4))));
    pinned.stage.panel.hold(false);
    assert_eq!(pinned.stage.panel.on_top(), Some((vec![5, 2, 3, 4, 6], Some(4))));
}

/// The order of a closed panel is that of one that opens for a moment and is never drawn.
#[test]
fn whether_it_is_drawn_or_what_was_typed_in_it_changes_no_order() {
    let mut pinned = Pinned::new("unseen", 2);
    pinned.sign(5, Some(Sign::Needs));
    let wanted = Some((vec![5, 1, 2, 3, 4, 6], Some(3)));
    assert_eq!(pinned.stage.panel.on_top(), wanted);
    let mut unseen = Panel::default();
    assert_eq!(unseen.on_top(), None, "it's closed");
    let Stage { tabs, list, .. } = &pinned.stage;
    unseen.open([false; 2], pinned.stage.listed(), (tabs, 3, &pinned.told), list, |_, _| ());
    assert_eq!(unseen.on_top(), wanted);
    pinned.stage.panel.begin_typing();
    pinned.stage.write("02 notes");
    assert_eq!(pinned.stage.panel.on_top(), wanted);
}

/// A card over this much of a window, as it is for all of them.
fn card_of(pinned: &Pinned) -> (Card, Vec<u32>) {
    let (mut card, Stage { tabs, list, .. }) = (Card::default(), &pinned.stage);
    let order = card.open(pinned.stage.listed(), (tabs, pinned.here, &pinned.told), list, |_, _| ());
    (card, order)
}

const MIDDLE: [i32; 4] = [16, 60, 2600, 2000];

#[test]
fn a_card_lists_what_is_awake_by_its_last_use_and_nothing_moves_in_it_or_in_the_panel() {
    for typing in [false, true] {
        let mut pinned = Pinned::new("recent", 2);
        pinned.go(5);
        pinned.go(2);
        pinned.sleep(6);
        if typing {
            pinned.stage.panel.begin_typing();
            pinned.stage.write("gar");
        }
        let (drawn, panes) = (pinned.stage.panel.marks().to_vec(), pinned.panes());
        let (mut card, order) = card_of(&pinned);
        assert_eq!(order, [2, 5, 3, 4, 1], "where they are, and from there back, with none that sleeps");
        assert!(!card.is_shown() && card.marks().is_empty());
        card.show(&order, 5, MIDDLE, 2.0);
        let before = card.marks().to_vec();
        // They are too long to print.
        assert!(!before.is_empty() && *over(&mut pinned.stage.panel, &mut card) == [&*drawn, &*before].concat());
        card.show(&order, 4, MIDDLE, 2.0);
        assert!(card.marks() != before, "another one is lit");
        card.show(&order, 5, MIDDLE, 2.0);
        assert_eq!(card.marks(), before);
        let places = |card: &Card| order.iter().map(|pane| place_of(card, *pane)).collect::<Vec<_>>();
        let at = places(&card);
        assert!(at.is_sorted() && at.iter().all(Option::is_some), "{at:?}");
        let told = HashMap::from([(4, Told { sign: Some(Sign::Needs), ..Told::default() })]);
        assert!(card.follow(true, &pinned.stage.tabs, 2, &told));
        card.show(&order, 5, MIDDLE, 2.0);
        assert!(card.marks() != before, "it says so");
        assert_eq!(places(&card), at, "where it is");
        card.close();
        assert!(!card.is_shown() && *over(&mut pinned.stage.panel, &mut card) == *drawn);
        assert_eq!(pinned.panes(), panes);
    }
}

/// The height where a click goes to this pane, if it shows.
fn place_of(card: &Card, pane: u32) -> Option<i32> {
    let [left, top, width, height] = card.area().unwrap();
    let at = |y: &i32| card.find([f64::from(left + width / 2), f64::from(*y)]) == Some(pane);
    (top..top + height).find(at)
}

#[test]
fn a_card_is_in_the_middle_and_has_a_limit_and_shows_the_one_that_is_lit() {
    let pinned = Pinned::new("tall", 6);
    let (mut card, order) = card_of(&pinned);
    assert_eq!(order.len(), 18);
    card.show(&order[..3], order[1], MIDDLE, 2.0);
    let [.., small] = card.area().unwrap();
    for middle in [MIDDLE, [0, 0, 700, 500]] {
        for lit in order.iter().chain(order.iter().rev()).chain([&order[9], &order[0]]) {
            card.show(&order, *lit, middle, 2.0);
            let [left, top, width, height] = card.area().unwrap();
            let center = [2 * left + width, 2 * top + height];
            assert!(
                center[0].abs_diff(2 * middle[0] + middle[2]) < 2 && center[1].abs_diff(2 * middle[1] + middle[3]) < 2
            );
            assert!(width < middle[2] && height < middle[3] && height <= 1000, "{width} by {height}");
            assert!(height > small || middle != MIDDLE, "more rows make it higher");
            assert!(place_of(&card, *lit).is_some(), "{lit} is out of sight");
        }
    }
    let first = place_of(&card, order[0]);
    card.scroll(200.0);
    assert_ne!(place_of(&card, order[0]), first);
    let scrolled = place_of(&card, order[3]);
    card.show(&order, order[0], [0, 0, 700, 500], 2.0);
    assert_eq!(place_of(&card, order[3]), scrolled, "it stays where the wheel left it until another one is lit");
}

#[test]
fn a_mouse_chooses_in_a_card_only_when_it_moves() {
    let pinned = Pinned::new("moves", 6);
    let (mut card, order) = card_of(&pinned);
    let low = [0, 0, 1000, 500];
    card.show(&order, order[1], low, 2.0);
    let [left, ..] = card.area().unwrap();
    let place = |card: &Card, pane| [f64::from(left + 60), f64::from(place_of(card, pane).unwrap() + 30)];
    let at = place(&card, order[2]);
    card.rest(Some(at));
    assert_eq!(card.point(at), None, "the card came to the mouse, and a click tells the place again");
    let [x, y] = at;
    assert_eq!(card.point([x + 1.0, y]), Some(order[2]));
    let (before, places) = (card.marks().to_vec(), [1, 2].map(|row| place_of(&card, order[row])));
    card.light(order[2]);
    assert!(card.marks() != before, "it's lit");
    card.show(&order, order[2], low, 2.0);
    assert_eq!([1, 2].map(|row| place_of(&card, order[row])), places, "nothing scrolls under the mouse");
    // Keys scroll the list, and another row is under the mouse.
    card.show(&order, order[9], low, 2.0);
    assert!(card.find([x + 1.0, y]).is_some_and(|pane| pane != order[2]));
    assert_eq!(card.point([x + 1.0, y]), None);
    card.scroll(200.0);
    assert_eq!(card.point([x + 1.0, y]), None, "nor by the wheel");
    let now = card.find([x, y]);
    assert!(now.is_some() && card.point([x, y]) == now);
    assert_eq!(card.point([0.0, 0.0]), None, "beside it there's none");
    card.rest(None);
    assert_eq!(card.point([x, y]), None, "the first place that it hears of may be where the mouse was all along");
    assert!(card.point([x + 1.0, y]).is_some());
}

#[test]
fn nothing_moves_under_the_hand_of_its_user_and_all_of_it_does_when_they_leave() {
    let mut pinned = Pinned::new("still", 1);
    pinned.point();
    pinned.sign(2, Some(Sign::Needs));
    assert_eq!(pinned.panes(), [1, 2, 3], "the mouse is in it");
    assert!(pinned.stage.panel.forget_mouse());
    assert_eq!(pinned.panes(), [2, 1, 3]);
    pinned.stage.panel.begin_typing();
    pinned.sign(2, None);
    assert_eq!(pinned.panes(), [2, 1, 3], "the keyboard is");
    pinned.point();
    pinned.stage.panel.leave();
    assert_eq!(pinned.panes(), [2, 1, 3], "and the mouse still is");
    pinned.stage.panel.forget_mouse();
    assert_eq!(pinned.panes(), [1, 2, 3]);
}

/// Somebody who types in the terminal may have left the mouse over the panel.
#[test]
fn a_click_of_a_mouse_that_rests_goes_nowhere_once_what_is_under_it_moved() {
    for moves_later in [false, true] {
        let mut pinned = Pinned::new(&format!("rests-{moves_later}"), 1);
        pinned.point();
        if moves_later {
            pinned.stage.panel.forget_mouse();
            assert_eq!(pinned.click(), Wish::Go { pane: 1, new_tab: false }, "nothing has moved");
        }
        pinned.sign(2, Some(Sign::Needs));
        pinned.stage.panel.forget_mouse();
        assert_eq!(pinned.panes(), [2, 1, 3]);
        assert_eq!(pinned.click(), Wish::Nothing, "{moves_later}");
        assert_eq!(pinned.click(), Wish::Go { pane: 2, new_tab: false }, "its user saw what's there by now");
    }
    let mut pinned = Pinned::new("rests-aside", 1);
    pinned.point();
    pinned.sleep(2);
    pinned.stage.panel.forget_mouse();
    assert_eq!(pinned.panes(), [1, 3]);
    assert_eq!(pinned.click(), Wish::Go { pane: 1, new_tab: false }, "only others have moved");
    pinned.stage.panel.forget_mouse();
    pinned.sign(3, Some(Sign::Needs));
    pinned.point_at(61);
    assert_eq!(pinned.stage.panel.click(false), Wish::Go { pane: 3, new_tab: false }, "the mouse moved after they did");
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
    assert_eq!((pinned.panes(), asleep(&pinned)), (vec![1, 2, 3, 4, 5, 6], 6));
    pinned.told.insert(2, Told { sign: Some(Sign::Works), ..Told::default() });
    pinned.sleep(2);
    assert_eq!((pinned.panes(), asleep(&pinned)), (vec![1, 3, 4, 5, 6], 7));
    pinned.point();
    pinned.sleep(5);
    assert_eq!(pinned.panes(), [1, 3, 4, 5, 6], "it stays under the mouse");
    let group =
        pinned.rows().groups().iter().find(|group| group.rows.iter().any(|row| row.item == Item::Window(5))).unwrap();
    assert!(!group.is_below && !group.rows[0].entry.awake, "but it shows that it sleeps");
    pinned.stage.panel.forget_mouse();
    assert_eq!((pinned.panes(), asleep(&pinned)), (vec![1, 3, 4, 6], 8));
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
fn machines_are_apart_and_in_each_all_goes_by_name_and_number() {
    let session = |key: &str, name: &str, host: Option<&str>, entries: &[(u32, usize, bool)]| {
        let entry = |&(pane, number, awake): &(u32, usize, bool)| Entry {
            pane,
            number,
            awake,
            visited: pane.into(),
            ..Entry::default()
        };
        let name = host.map_or_else(|| name.into(), |host| format!("{name} · {host}"));
        Session { key: key.into(), name, host: host.map(Into::into), entries: entries.iter().map(entry).collect() }
    };
    let panes = |rows: &Rows| -> Vec<u32> {
        rows.groups().iter().flat_map(|group| &group.rows).map(|row| row.entry.pane).collect()
    };
    let mut all = vec![
        session("1/barn", "barn", Some("studio"), &[(1, 1, true), (2, 2, false)]),
        session("work", "vim", None, &[(3, 0, true)]),
        session("shed", "shed", None, &[(4, 1, true), (5, 2, false), (6, 3, true)]),
        session("2/barn", "barn", Some("Attic"), &[(7, 1, false), (8, 2, true)]),
        session("Barn", "Barn", None, &[(9, 1, false), (10, 2, true)]),
        session("den", "zsh", None, &[(11, 0, true)]),
    ];
    let mut rows = Rows::default();
    rows.follow(all.clone());
    rows.sort();
    let still = [10, 4, 6, 11, 3, 8, 1, /* asleep */ 9, 5, 7, 2];
    assert_eq!(panes(&rows), still, "those that nobody named come last, whatever runs there");
    assert_eq!(rows.cursor(), Some(&Item::Window(11)), "Enter goes to the last one, wherever it is");
    all[1].name = "a program".into();
    all[0].entries[0].sign = Some(Sign::Needs);
    all[2].entries[2].sign = Some(Sign::Needs);
    rows.follow(all.clone());
    assert_eq!(panes(&rows), still, "nothing moves by itself");
    rows.order();
    assert_eq!(panes(&rows)[..7], [6, 10, 4, 11, 3, 8, 1], "who needs them comes first on its machine");
    // A pane that comes later goes to the others of its machine.
    all.push(session("dock", "dock", None, &[(12, 1, true), (13, 2, false)]));
    rows.follow(all);
    assert_eq!(panes(&rows), [6, 10, 4, 11, 3, 12, 8, 1, /* asleep */ 13, 9, 5, 7, 2]);
    rows.order();
    assert_eq!(panes(&rows), [6, 10, 12, 4, 11, 3, 8, 1, /* asleep */ 9, 13, 5, 7, 2]);
}

/// The app connects to each of these for the panel alone.
#[test]
fn what_an_agent_says_is_there_at_once_in_a_window_that_no_tab_has() {
    let mut pinned = Pinned::new("no-tab", 1);
    let far = Far::pane(1, 1);
    pinned.stage.panes.push(Pane { number: far, session: "shed".into(), ..Pane::default() });
    pinned.stage.panel.take(pinned.stage.panes.clone().into(), &pinned.stage.tabs, &pinned.stage.list, |_, _| ());
    for number in [4, far] {
        let (stream, server) = sofya_kernel::pair().unwrap();
        let mut view = View::new(pinned.stage.panes.iter().find(|pane| pane.number == number).unwrap().clone());
        view.link_to(stream, |_| ());
        pinned.servers.push(server);
        pinned.stage.panel.open.as_mut().unwrap().others.push(Other { view, is_mute: false });
        for words in ["reading", "testing"] {
            pinned.told.insert(
                number,
                Told { sign: Some(Sign::Works), words: words.into(), since: Some(1), ..Told::default() },
            );
            assert!(pinned.stage.panel.follow(&pinned.stage.tabs, 3, &pinned.told), "{number} says {words}");
            let row = pinned
                .rows()
                .groups()
                .iter()
                .flat_map(|group| &group.rows)
                .find(|row| row.entry.pane == number)
                .unwrap();
            assert!(row.entry.awake && row.entry.words == words);
        }
    }
}

/// Painted at most every `BETWEEN`, for as long as any of them prints.
#[test]
#[ignore = "it measures, and wants a release build"]
fn an_agent_that_talks_beside_two_hundred_windows_costs_little() {
    let mut pinned = Pinned::new("talks", 4);
    for number in 19..=200 {
        // Half of them are in sessions with no name, which are called by what runs there.
        let session = format!("shed-{}", if number > 110 { number } else { number / 3 });
        let automatic = (number > 110).then(|| session.clone());
        pinned.stage.panes.push(Pane { number, session, automatic, order: number, ..Pane::default() });
    }
    pinned.list();
    pinned.stage.panel.begin_typing();
    pinned.stage.press(&Key::Named(NamedKey::End), None, NONE);
    assert_eq!(pinned.stage.enter(), Wish::Keep);
    pinned.stage.panel.leave();
    pinned.stage.panel.marks();
    assert_eq!(pinned.panes().len(), 200);
    let mut slowest = 0;
    for turn in 0..20 {
        let told =
            Told { sign: Some(Sign::Works), words: format!("reading {turn} of 20"), since: Some(1), ..Told::default() };
        pinned.told.insert(3, told);
        let start = Instant::now();
        pinned.follow();
        let followed = start.elapsed();
        assert_ne!(pinned.stage.panel.marks(), []);
        println!("{followed:?}, and painted {:?}", start.elapsed());
        slowest = slowest.max(start.elapsed().as_millis());
    }
    assert!(slowest < 8, "{slowest} ms");
}

/// What left while nobody was in the panel holds no key back: its user sees the cursor where it is when they come.
#[test]
fn enter_right_after_the_panel_takes_the_keyboard_goes_where_the_cursor_is() {
    let mut pinned = Pinned::new("comes-later", 2);
    let at = pinned.rows().cursor().cloned();
    let Some(Item::Window(pane)) = at else { panic!("{at:?}") };
    pinned.stage.panes.retain(|one| one.number != pane);
    pinned.list();
    pinned.stage.panel.begin_typing();
    assert!(matches!(pinned.stage.enter(), Wish::Go { .. }));
}
