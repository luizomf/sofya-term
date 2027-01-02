//! Tests of a window with several shells in the panel: one entry, with a line for each of them.

use std::collections::HashMap;

use winit::keyboard::{
    Key, ModifiersState,
    NamedKey::{self, ArrowDown, ArrowLeft},
};

use super::{
    Wish,
    menu::{Choice, Menu},
    rows::{Item, Rows},
    tests::Stage,
};
use crate::{
    calls::{Sign, Told},
    keys::Shortcut,
    quit::{Ending, Fate, Whole},
    shells::Listed,
    tab::Tab,
};

const NONE: ModifiersState = ModifiersState::empty();

/// Two sessions of three panes, where the first two of each are one window, whose only name is what runs there. The user
/// is in the third, and the links of these panes are open.
struct Several {
    stage: Stage,
    told: HashMap<u32, Told>,
    _servers: Vec<std::os::unix::net::UnixStream>,
}

impl Several {
    fn new(name: &str, awake: &[u32]) -> Self {
        let mut stage = Stage::new(name, 2);
        for pane in &mut stage.panes {
            pane.name = if pane.number % 3 == 0 { "notes".into() } else { String::new() };
            pane.command = vec![["make", "vim"][pane.number as usize % 2].into()];
            pane.rerun = true;
        }
        let shape = |first: u32| format!(r#"{{"shape":{{"across":0.5,"first":{first},"second":{}}}}}"#, first + 1);
        let splits = serde_json::from_str(&format!(r#"{{"windows":[{},{}]}}"#, shape(1), shape(4))).unwrap();
        stage.splits = splits;
        let listed = stage.listed();
        let windows = listed.windows();
        let tab = |session: &str, pane| {
            let tab = crate::saved::SavedTab { session: session.into(), pane, ..Default::default() };
            Tab::new(&tab, &windows).unwrap()
        };
        stage.tabs = vec![tab("garden-00", 3), tab("garden-01", 4)];
        let mut servers = vec![];
        for tab in &mut stage.tabs {
            tab.views_mut().filter(|view| awake.contains(&view.pane.number)).for_each(|view| {
                let (stream, server) = sofya_kernel::pair().unwrap();
                view.link_to(stream, |_| ());
                servers.push(server);
            });
        }
        Self { stage, told: HashMap::new(), _servers: servers }
    }

    fn open(&mut self, beside: bool) {
        self.stage.open([beside, true]);
        self.follow();
        self.stage.panel.begin_typing();
    }

    fn follow(&mut self) {
        self.stage.panel.follow(&self.stage.tabs, 3, &self.told);
    }

    fn rows(&mut self) -> &mut Rows {
        &mut self.stage.panel.open.as_mut().unwrap().rows
    }

    fn items(&mut self) -> Vec<Item> {
        self.rows().groups().iter().flat_map(|group| &group.rows).map(|row| row.item.clone()).collect()
    }

    fn end(&mut self, item: Item) -> Ending {
        self.rows().point_to(item);
        let key = Key::Character("w".into());
        let wish = self.stage.panel.press_key(&key, None, ModifiersState::SUPER, Some(Shortcut::End), false);
        let Wish::End(ending) = wish else { panic!("{wish:?}") };
        ending
    }

    fn press(&mut self, key: NamedKey) -> Wish {
        self.stage.press(&Key::Named(key), None, NONE)
    }
}

#[test]
fn a_window_is_one_entry_with_a_line_for_each_of_its_shells() {
    let mut several = Several::new("several", &[3, 4, 5, 6]);
    for beside in [false, true] {
        several.open(beside);
        let asleep = if beside { vec![] } else { vec![Item::Window(1)] }; // in one line, with no room for more
        assert_eq!(
            several.items(),
            [vec![Item::Window(3), Item::Window(4), Item::Split(4), Item::Split(5), Item::Window(6)], asleep].concat()
        );
        let numbers: Vec<_> = several.rows().groups().iter().map(|group| group.rows[0].entry.number).collect();
        assert_eq!(numbers[..3], [2, 1, 2], "the numbers of the windows, as in the row");
    }
}

/// What asks most in any of its shells is what the window says, and takes it to the top with all of them.
#[test]
fn a_window_goes_to_the_top_when_one_of_its_shells_needs_its_user() {
    let mut several = Several::new("needs", &[3, 4, 5, 6]);
    several.told.insert(4, Told { sign: Some(Sign::Works), ..Told::default() });
    several.told.insert(5, Told { sign: Some(Sign::Needs), ..Told::default() });
    several.open(true);
    assert_eq!(several.items()[..3], [Item::Window(4), Item::Split(4), Item::Split(5)]);
    several.told.insert(5, Told { sign: Some(Sign::Works), ..Told::default() });
    several.follow();
    assert_eq!(several.items()[0], Item::Window(4), "nothing moves while its user is there");
    several.rows().order();
    assert_eq!(several.items()[0], Item::Window(3));
}

/// One that stands still until another agent answers it goes before one that only works.
#[test]
fn a_window_has_the_sign_that_its_tab_shows() {
    for (signs, shown) in [
        ([Sign::Works, Sign::OtherAsks], Sign::OtherAsks),
        ([Sign::OtherAsks, Sign::Ended], Sign::Ended),
        ([Sign::OtherWorks, Sign::Works], Sign::Works),
    ] {
        let mut several = Several::new("signs", &[3, 4, 5, 6]);
        several.told = (4..).zip(signs.map(|sign| Told { sign: Some(sign), ..Told::default() })).collect();
        several.open(true);
        let rows = several.rows().groups().iter().flat_map(|group| &group.rows);
        let sign = rows.filter(|row| row.item == Item::Window(4)).find_map(|row| row.entry.sign);
        assert_eq!(sign, Some(shown), "{signs:?}");
    }
}

/// The line of a window marks the shell whose sign it shows, and the last one used if none has any.
#[test]
fn a_mark_is_for_the_shell_that_the_line_speaks_of() {
    let mut several = Several::new("marks", &[3, 4, 5, 6]);
    several.stage.panes[3].visited = 70;
    for (signs, unseen, pane) in [
        (vec![], Some(false), 4),
        (vec![(4, Sign::Ended)], Some(true), 4),
        (vec![(4, Sign::Works), (5, Sign::Ended)], Some(true), 5),
        (vec![(4, Sign::Needs), (5, Sign::Ended)], None, 4),
    ] {
        several.told = signs.iter().map(|&(pane, sign)| (pane, Told { sign: Some(sign), ..Told::default() })).collect();
        several.open(true);
        let mut mark = |item: Item| {
            several.rows().point_to(item.clone());
            let entry = several.rows().chosen().unwrap().1.entry.clone();
            let has_line = Menu::new(several.rows(), &entry, item, [true, false], [0; 2]);
            let has_line = has_line.lines.iter().any(|line| line.choice == Choice::Mark);
            assert_eq!(has_line, entry.unseen.is_some());
            let key = Key::Character("u".into());
            let wish = several.stage.panel.press_key(&key, None, ModifiersState::SUPER, Some(Shortcut::NotSeen), false);
            let Wish::Mark(pane, _) = wish else { panic!("{wish:?}") };
            (entry.unseen, pane)
        };
        assert_eq!(mark(Item::Window(4)), (unseen, pane), "{signs:?}");
        assert_eq!([4, 5].map(|one| mark(Item::Split(one)).1), [4, 5]);
        several.stage.panel.close();
    }
}

#[test]
fn a_search_finds_one_of_several_shells_and_enter_goes_there() {
    let mut several = Several::new("found", &[3, 4, 5, 6]);
    for beside in [false, true] {
        several.open(beside);
        several.stage.write("vim 01");
        assert_eq!(several.items()[..2], [Item::Window(4), Item::Split(5)], "its window, with that one alone");
        assert_eq!(several.stage.enter(), Wish::Go { pane: 5, new_tab: false });
        several.stage.panel.close();

        // The name of the window or of its session is no more about one than about the other.
        several.stage.panes[4].visited = 70;
        several.open(beside);
        several.stage.write("garden-01:1");
        assert_eq!(several.items()[..3], [Item::Window(4), Item::Split(4), Item::Split(5)]);
        assert_eq!(several.stage.enter(), Wish::Go { pane: 5, new_tab: false }, "where somebody was last");
        several.stage.panel.close();
        several.stage.panes[4].visited = 0;
    }
}

#[test]
fn a_window_ends_with_all_its_shells_and_a_line_with_its_own() {
    let mut several = Several::new("ends-several", &[3, 4, 5, 6]);
    several.open(true);
    let ending = several.end(Item::Split(5));
    assert_eq!(ending, Ending::new("garden-01:1.2".into(), Whole::Shell, vec![5], Fate::End));
    assert!(several.stage.panel.note_ended(&ending, &[5]));
    let rows = several.rows();
    assert_eq!(rows.farewell().unwrap(), "Ended garden-01:1.2");
    assert!(rows.is_over_item(&Item::Split(5)) && !rows.is_over_item(&Item::Window(4)), "the other goes on");
    assert!(rows.undo() && rows.cursor() == Some(&Item::Split(5)));

    let ending = several.end(Item::Window(4));
    assert_eq!(ending, Ending::new("garden-01:1".into(), Whole::Window, vec![4, 5], Fate::End));
    assert!(several.stage.panel.note_ended(&ending, &[4, 5]));
    let rows = several.rows();
    assert_eq!(rows.farewell().unwrap(), "Ended garden-01:1, 2 shells");
    assert!(rows.is_over_item(&Item::Window(4)) && !rows.is_over_item(&Item::Window(6)));
    assert!(rows.undo() && rows.cursor() == Some(&Item::Window(4)));

    several.rows().point_to(Item::Window(4));
    several.press(ArrowLeft);
    let ending = several.end(Item::Session(4));
    assert_eq!(ending, Ending::new("garden-01".into(), Whole::Session(2), vec![4, 5, 6], Fate::End));
    assert!(several.stage.panel.note_ended(&ending, &[4, 5, 6]));
    assert_eq!(several.rows().farewell().unwrap(), "Ended garden-01, 2 windows");
}

/// Another program may split the window, or take it apart, while the menu is open.
#[test]
fn the_menu_ends_no_more_shells_of_a_window_than_it_says() {
    let mut several = Several::new("split-menu", &[3, 4, 5, 6]);
    several.open(true);
    several.rows().point_to(Item::Window(6));
    let open = several.stage.panel.open.as_mut().unwrap();
    let entry = open.rows.chosen().unwrap().1.entry.clone();
    let menu = |rows: &Rows, item| Menu::new(rows, &entry, item, [true, false], [0, 0]);
    let [one, two] = [Item::Window(6), Item::Window(4)].map(|item| menu(&open.rows, item));
    assert_eq!((one.shells, two.shells), (vec![6], vec![4, 5]));
    for (shells, ends) in [(vec![4], vec![4]), (vec![4, 5], vec![4, 5])] {
        several.rows().point_to(Item::Window(4));
        let open = several.stage.panel.open.as_mut().unwrap();
        open.menu = Some(Menu { shells, ..menu(&open.rows, Item::Window(4)) });
        let Wish::End(ending) = several.stage.panel.choose(Some(Choice::End)) else { panic!("it ends nothing") };
        assert_eq!(ending.panes, ends);
    }
}

#[test]
fn up_and_down_go_through_the_shells_and_left_to_their_window() {
    let mut several = Several::new("walked", &[3, 4, 5, 6]);
    several.open(true);
    several.rows().point_to(Item::Window(3));
    let mut go = |key| {
        several.press(key);
        several.rows().cursor().cloned().unwrap()
    };
    assert_eq!([go(ArrowDown), go(ArrowDown), go(ArrowDown)], [Item::Window(4), Item::Split(4), Item::Split(5)]);
    assert_eq!([go(ArrowLeft), go(ArrowLeft)], [Item::Window(4), Item::Session(4)]);
}

/// The first shell of a window is how the panel knows it, and it may end or go away.
#[test]
fn a_window_whose_first_shell_ended_stays_in_its_place_with_the_cursor() {
    let mut several = Several::new("first", &[3, 4, 5, 6]);
    several.open(true);
    several.rows().point_to(Item::Window(4));
    several.stage.panes.retain(|pane| pane.number != 4);
    let listed: Listed = several.stage.listed();
    for tab in &mut several.stage.tabs {
        tab.follow(&listed, |_| false);
    }
    several.stage.take();
    several.follow();
    assert_eq!(several.items()[..3], [3, 5, 6].map(Item::Window));
    assert_eq!(several.rows().cursor(), Some(&Item::Window(5)));
}

/// A shell beside another may end by itself at any moment, and its line goes. The key that ends, and Enter, were for
/// what their user saw there.
#[test]
fn a_key_is_not_for_the_line_that_took_the_place_of_a_shell_that_left_by_itself() {
    for ends in [true, false] {
        let mut several = Several::new("left-beside", &[3, 4, 5, 6]);
        several.open(true);
        several.rows().point_to(Item::Split(5));
        several.stage.panes.retain(|pane| pane.number != 5);
        let listed: Listed = several.stage.listed();
        for tab in &mut several.stage.tabs {
            tab.follow(&listed, |_| false);
        }
        several.stage.take();
        several.follow();
        let now = several.rows().cursor().cloned();
        assert!(now.is_some() && now != Some(Item::Split(5)), "it's on another line: {now:?}");
        let key = Key::Character("w".into());
        let wish = if ends {
            several.stage.panel.press_key(&key, None, ModifiersState::SUPER, Some(Shortcut::End), false)
        } else {
            several.stage.enter()
        };
        assert_eq!(wish, Wish::Nothing, "the cursor is on {now:?}");
        assert_ne!(several.stage.enter(), Wish::Nothing, "the next key is for what is there, on {now:?}");
    }
}

/// The card of the windows used last knows each by the shell where its user was, and lists it by its first one.
#[test]
fn the_card_shows_the_window_that_is_lit_whichever_of_its_shells_it_is_known_by() {
    let mut several = Several::new("card-several", &[1, 2, 3, 4, 5, 6]);
    for (visited, pane) in [6, 1, 3, 4, 2, 5].into_iter().enumerate() {
        several.stage.panes[pane - 1].visited = 1 + visited as u64;
    }
    let (mut card, Stage { tabs, list, .. }) = (super::recent::Card::default(), &several.stage);
    let order = card.open(several.stage.listed(), (tabs, 5, &several.told), list, |_, _| ());
    assert_eq!(order, [5, 2, 3, 6], "a window is there once, by the shell where they were last");
    // So low that it shows one window at a time.
    let low = [0, 0, 1400, 260];
    for lit in order.iter().chain(order.iter().rev()) {
        card.show(&order, *lit, low, 2.0);
        let [left, top, width, height] = card.area().unwrap();
        let leads = |y: &i32| card.find([f64::from(left + width / 2), f64::from(*y)]) == Some(*lit);
        assert!((top..top + height).any(|y| leads(&y)), "{lit} is out of sight");
    }
    // A click on the line of a window, or on that of any of its shells, leads to that one shell of it.
    card.show(&order, 5, [0, 0, 2600, 2000], 2.0);
    let [left, top, width, height] = card.area().unwrap();
    let mut found: Vec<_> =
        (top..top + height).filter_map(|y| card.find([f64::from(left + width / 2), f64::from(y)])).collect();
    found.dedup();
    assert_eq!(found, order, "each of its lines is the window, and none is another way in");
    // Going there wakes every shell that the window shows, so one that sleeps beside makes it no place to go.
    assert!(card.is_all_awake(5, |pane| pane != 1) && !card.is_all_awake(5, |pane| pane != 4));
    assert!(card.is_all_awake(3, |pane| pane == 3) && !card.is_all_awake(9, |_| false), "alone, and unknown");
}

#[test]
fn a_window_with_no_name_is_called_by_what_runs_in_it_and_each_is_said_once() {
    use super::look::each_once;
    assert_eq!(each_once(["zsh", "vim", "zsh"].into_iter()), "zsh, vim");
    assert_eq!(each_once(["zsh", "zsh"].into_iter()), "zsh");
}

#[test]
fn the_menu_says_how_many_shells_go_with_the_window() {
    let mut several = Several::new("menu-several", &[3, 4, 5, 6]);
    several.open(true);
    let mut lines = |item: Item| {
        several.rows().point_to(item.clone());
        let rows = several.rows();
        let entry = rows.chosen().unwrap().1.entry.clone();
        let menu = Menu::new(rows, &entry, item, [true, false], [0; 2]);
        let of = |choice| menu.lines.iter().find(|line| line.choice == choice).map(|line| line.text.clone()).unwrap();
        [of(Choice::Sleep), of(Choice::End), of(Choice::EndSession)]
    };
    let session = "End Session garden-01, 2 Windows";
    assert_eq!(lines(Item::Window(4)), ["Sleep All 2 Shells", "End All 2 Shells", session]);
    assert_eq!(lines(Item::Split(5)), ["Sleep", "End", session]);
}
