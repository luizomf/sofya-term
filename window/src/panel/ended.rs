//! Tests of what is done to windows from the panel: the keys that end and mark them, the menu and the way back.

use std::collections::{HashMap, HashSet};

use winit::keyboard::{Key, ModifiersState, NamedKey};

use super::{
    Wish, look,
    menu::{
        Choice::{self, End, EndSession, Go, GoInNewTab, Mark},
        Menu,
    },
    rows::{Entry, Item, Session},
    tests::Stage,
};
use crate::{
    calls::{Sign, Told},
    far::Far,
    keys::Shortcut,
    quit::{Ending, Fate, Whole},
};

const NONE: ModifiersState = ModifiersState::empty();

fn end_key(stage: &mut Stage) -> Wish {
    stage.panel.press_key(&Key::Character("w".into()), None, ModifiersState::SUPER, Some(Shortcut::End), false)
}

fn mark_key(stage: &mut Stage) -> Wish {
    stage.panel.press_key(&Key::Character("u".into()), None, ModifiersState::SUPER, Some(Shortcut::NotSeen), false)
}

fn undo(stage: &mut Stage) {
    assert_eq!(stage.press(&Key::Character("z".into()), None, ModifiersState::SUPER), Wish::Nothing);
}

fn named(stage: &mut Stage, key: NamedKey) -> Wish {
    stage.press(&Key::Named(key), None, NONE)
}

fn cursor(stage: &Stage) -> Option<Item> {
    stage.panel.open.as_ref().unwrap().rows.cursor().cloned()
}

fn farewell(stage: &Stage) -> Option<String> {
    stage.panel.open.as_ref().unwrap().rows.farewell()
}

fn one(name: &str, pane: u32, fate: Fate) -> Ending {
    Ending::new(name.into(), Whole::Shell, vec![pane], fate)
}

/// Moves the mouse to the first place where this is.
fn point(stage: &mut Stage, is_it: impl Fn(&Stage) -> bool) {
    let [left, top, width, height] = stage.panel.area().unwrap();
    for y in (top..top + height).step_by(4) {
        for x in (left..left + width).step_by(16) {
            stage.panel.point([x.into(), y.into()]);
            if is_it(stage) {
                return;
            }
        }
    }
    panic!("it's nowhere");
}

fn point_to(stage: &mut Stage, pane: u32) {
    point(stage, |stage| stage.panel.find() == Some(Item::Window(pane)));
}

fn choices(stage: &Stage) -> Vec<Choice> {
    let menu = stage.panel.open.as_ref().unwrap().menu.as_ref();
    menu.map_or_default(|menu| menu.lines.iter().map(|line| line.choice).collect())
}

#[test]
fn the_key_ends_the_chosen_window_and_another_brings_it_back() {
    let mut stage = Stage::new("ends", 2);
    stage.open([false, true]);
    let ending = one("garden-00:2", 2, Fate::End);
    assert_eq!(end_key(&mut stage), Wish::End(ending.clone()));
    assert_eq!(farewell(&stage), None, "not before it sleeps");
    assert!(stage.panel.note_ended(&ending, &[2]));
    assert_eq!(farewell(&stage).unwrap(), "Ended garden-00:2");
    assert_eq!(cursor(&stage), Some(Item::Window(3)), "the next press is for the next one");
    undo(&mut stage);
    assert_eq!((farewell(&stage), cursor(&stage)), (None, Some(Item::Window(2))));
    undo(&mut stage);
    assert!(stage.panel.note_ended(&ending, &[2]));
    assert_eq!(stage.panel.take_ended(), [2]);
    undo(&mut stage);
    assert_eq!(farewell(&stage), None, "its user has left, and it's gone");
    stage.panel.leave();
    assert!(!stage.panel.note_ended(&ending, &[2]), "nor can they have back what ends later");
}

#[test]
fn whatever_is_no_window_ends_nothing() {
    let mut stage = Stage::new("no-window", 2);
    stage.open([false, true]);
    stage.write("zzz");
    assert_eq!(end_key(&mut stage), Wish::Nothing);
    stage.press(&Key::Named(NamedKey::Escape), None, NONE);
    let far = Far::pane(1, 1);
    stage.panes.push(sofya_panes::Pane { number: far, session: "home".into(), order: far, ..Default::default() });
    stage.panel.close();
    stage.open([false, true]);
    stage.panel.open.as_mut().unwrap().rows.point_to(Item::Window(far));
    assert!(matches!(end_key(&mut stage), Wish::Say(_)), "nobody here knows what runs there by now");
}

#[test]
fn the_name_of_a_session_ends_all_of_it() {
    let mut stage = Stage::new("whole", 2);
    stage.open([false, true]);
    stage.panel.open.as_mut().unwrap().rows.point_to(Item::Window(4));
    named(&mut stage, NamedKey::ArrowLeft);
    let ending = Ending::new("garden-01".into(), Whole::Session(3), vec![4, 5, 6], Fate::End);
    assert_eq!(end_key(&mut stage), Wish::End(ending.clone()));
    assert!(stage.panel.note_ended(&ending, &[4, 6]), "5 was busy, and goes on");
    assert_eq!(farewell(&stage).unwrap(), "Ended garden-01, 2 windows");
    let rows = &stage.panel.open.as_ref().unwrap().rows;
    assert_eq!([4, 5, 6].map(|pane| rows.is_over_item(&Item::Window(pane))), [true, false, true]);
}

#[test]
fn the_menu_does_what_its_line_says_to_the_window_under_the_mouse() {
    let mut stage = Stage::new("menu", 2);
    stage.panel.unfolded = true;
    stage.open([true, false]);
    point_to(&mut stage, 5);
    stage.panel.open_menu();
    assert!(stage.panel.is_typing() && cursor(&stage) == Some(Item::Window(5)));
    assert_eq!(choices(&stage), [Go, GoInNewTab, Mark, End, EndSession], "it sleeps already");
    let mut choose = |downs: usize| {
        point_to_menu_of(&mut stage, 5);
        (0..downs).for_each(|_| assert_eq!(named(&mut stage, NamedKey::ArrowDown), Wish::Nothing));
        let wish = named(&mut stage, NamedKey::Enter);
        assert!(choices(&stage).is_empty(), "it closes");
        wish
    };
    assert_eq!(choose(0), Wish::Nothing, "no line is lit");
    assert_eq!(choose(1), Wish::Go { pane: 5, new_tab: false });
    assert_eq!(choose(2), Wish::Go { pane: 5, new_tab: true });
    assert_eq!(choose(3), Wish::Mark(5, "garden-01:2".into()));
    assert_eq!(choose(4), Wish::End(one("garden-01:2", 5, Fate::End)));
    assert_eq!(choose(5), Wish::End(Ending::new("garden-01".into(), Whole::Session(3), vec![4, 5, 6], Fate::End)));
}

fn menu(stage: &Stage) -> &Menu {
    stage.panel.open.as_ref().unwrap().menu.as_ref().unwrap()
}

/// Moves the mouse to this line of the menu.
fn point_to_line(stage: &mut Stage, line: usize) {
    point(stage, |stage| {
        let (open, look) = (stage.panel.open.as_ref().unwrap(), stage.panel.look.as_ref().unwrap());
        look::menu::find(menu(stage), super::whole(stage.panel.mouse), &open.frame, look) == Some(line)
    });
}

/// A session has one tab, and whoever goes to a window of it goes to that tab, whatever the key. So the line would do
/// what the one above it does, and on the window in front nothing at all.
#[test]
fn the_line_of_a_new_tab_is_dim_and_does_nothing_where_a_tab_shows_the_session_already() {
    let mut stage = Stage::new("dim-line", 2);
    stage.panel.unfolded = true;
    stage.open([true, false]);
    let dim = |stage: &Stage| -> Vec<Choice> {
        menu(stage).lines.iter().filter(|line| line.is_dim).map(|line| line.choice).collect()
    };
    point_to_menu_of(&mut stage, 2);
    assert_eq!(choices(&stage), [Go, GoInNewTab, Mark, End, EndSession], "it keeps its place");
    assert_eq!(dim(&stage), [GoInNewTab], "the tab of this window shows another window of its session");
    let lit_after = |stage: &mut Stage, key| (named(stage, key), menu(stage).lit).1;
    assert_eq!(lit_after(&mut stage, NamedKey::ArrowDown), Some(0));
    assert_eq!(lit_after(&mut stage, NamedKey::ArrowDown), Some(2), "the arrows pass it");
    assert_eq!(lit_after(&mut stage, NamedKey::ArrowUp), Some(0), "both ways");
    point_to_line(&mut stage, 1);
    assert_eq!(menu(&stage).lit, None, "the mouse doesn't light it");
    assert_eq!(stage.panel.click(false), Wish::Nothing);
    assert_eq!(choices(&stage).len(), 5, "and a click there leaves the menu open");
    stage.panel.open.as_mut().unwrap().menu.as_mut().unwrap().lit = Some(1);
    assert_eq!(named(&mut stage, NamedKey::Enter), Wish::Nothing, "nor would Enter do it");
    point_to_menu_of(&mut stage, 5);
    assert_eq!(dim(&stage), [], "no tab shows this session");
    point_to_line(&mut stage, 1);
    assert_eq!(menu(&stage).lit, Some(1));
    assert_eq!(stage.panel.click(false), Wish::Go { pane: 5, new_tab: true });
    stage.panel.note_tabs(&HashSet::from([4, 5, 6]));
    point_to_menu_of(&mut stage, 5);
    assert_eq!(dim(&stage), [GoInNewTab], "a tab of another window of the app shows it");
}

fn point_to_menu_of(stage: &mut Stage, pane: u32) {
    if stage.panel.open.as_ref().unwrap().menu.is_some() {
        named(stage, NamedKey::Escape);
    }
    point_to(stage, pane);
    stage.panel.open_menu();
}

/// The cursor goes to the one beside it then, and nobody asked for the end of that.
#[test]
fn the_menu_does_nothing_once_its_window_has_left_the_list() {
    for downs in 1..=5 {
        let mut stage = Stage::new("gone-menu", 2);
        stage.open([false, true]);
        point_to_menu_of(&mut stage, 5);
        stage.panes.retain(|pane| pane.number != 5);
        stage.panel.take(stage.panes.clone().into(), &stage.tabs, &stage.list, |_, _| ());
        stage.panel.follow(&stage.tabs, 3, &HashMap::new());
        assert!(!choices(&stage).is_empty() && cursor(&stage) != Some(Item::Window(5)));
        (0..downs).for_each(|_| drop(named(&mut stage, NamedKey::ArrowDown)));
        assert_eq!(named(&mut stage, NamedKey::Enter), Wish::Nothing, "line {downs}");
        assert_eq!(choices(&stage), []);
    }
}

#[test]
fn the_menu_ends_no_more_windows_of_a_session_than_it_says() {
    let mut stage = Stage::new("joined-menu", 2);
    stage.open([false, true]);
    point_to_menu_of(&mut stage, 5);
    let joined = sofya_panes::Pane { number: 7, order: 7, ..stage.panes[4].clone() };
    stage.panes.push(joined);
    stage.panel.take(stage.panes.clone().into(), &stage.tabs, &stage.list, |_, _| ());
    stage.panel.follow(&stage.tabs, 3, &HashMap::new());
    (0..5).for_each(|_| drop(named(&mut stage, NamedKey::ArrowDown)));
    let ending = Ending::new("garden-01".into(), Whole::Session(3), vec![4, 5, 6], Fate::End);
    assert_eq!(named(&mut stage, NamedKey::Enter), Wish::End(ending));
}

#[test]
fn a_window_is_marked_from_the_panel_unless_it_needs_its_user() {
    let mut stage = Stage::new("mark", 2);
    stage.open([false, true]);
    assert_eq!(mark_key(&mut stage), Wish::Mark(2, "garden-00:2".into()), "the one that is lit");
    let mut line = |told: Told| {
        stage.panel.follow(&stage.tabs, 3, &HashMap::from([(5, told)]));
        point_to_menu_of(&mut stage, 5);
        let menu = stage.panel.open.as_ref().unwrap().menu.as_ref().unwrap();
        menu.lines.iter().find(|line| line.choice == Mark).map(|line| line.text.clone())
    };
    let told = |sign| Told { sign: Some(sign), ..Told::default() };
    assert_eq!(line(told(Sign::Works)).unwrap(), "Mark as Not Seen");
    assert_eq!(line(Told { marked: true, ..told(Sign::Works) }).unwrap(), "Mark as Seen");
    assert_eq!(line(told(Sign::Ended)).unwrap(), "Mark as Seen");
    assert_eq!(line(told(Sign::Needs)), None);
    named(&mut stage, NamedKey::Escape);
    named(&mut stage, NamedKey::ArrowLeft);
    named(&mut stage, NamedKey::ArrowLeft);
    assert!(matches!(cursor(&stage), Some(Item::Session(_))));
    assert_eq!(mark_key(&mut stage), Wish::Nothing, "a whole session has no answer");
}

/// A tap with two fingers on a trackpad is a click with the right button, and may also scroll by nothing, or by very
/// little.
#[test]
fn the_wheel_leaves_an_open_menu_alone() {
    let mut stage = Stage::new("wheel-menu", 2);
    stage.open([false, true]);
    point_to_menu_of(&mut stage, 5);
    for down in [0.0, 0.4, 0.7, 30.0, -30.0] {
        stage.panel.scroll(down);
        assert_ne!(choices(&stage), [], "{down}");
    }
}

/// The button of a title bar pins it with no key, and so with no word from the panel, which closes its menu at a key.
#[test]
fn a_panel_that_goes_beside_the_terminal_leaves_its_menu_behind() {
    let mut stage = Stage::new("pinned-menu", 2);
    stage.open([false, true]);
    point_to_menu_of(&mut stage, 5);
    assert_ne!(choices(&stage), []);
    stage.panel.pin(true);
    assert_eq!(choices(&stage), [], "it was beside a row that is elsewhere now");
}

#[test]
fn a_click_beside_the_menu_and_any_other_key_only_close_it() {
    let mut stage = Stage::new("beside-menu", 2);
    stage.open([false, true]);
    point_to_menu_of(&mut stage, 5);
    let [left, top, width, _] = stage.panel.area().unwrap();
    stage.panel.point([f64::from(left + width - 3), f64::from(top + 3)]);
    assert_eq!((stage.panel.click(false), choices(&stage)), (Wish::Nothing, vec![]));
    point_to_menu_of(&mut stage, 5);
    assert_eq!((named(&mut stage, NamedKey::Escape), choices(&stage)), (Wish::Nothing, vec![]));
    point_to_menu_of(&mut stage, 5);
    stage.write("g");
    assert_eq!(choices(&stage), []);
}

#[test]
fn all_of_the_menu_is_inside_of_the_panel_and_each_line_is_where_it_shows() {
    let mut stage = Stage::new("inside-menu", 2);
    stage.panel.unfolded = true;
    for how in [[true, false], [false, true]] {
        stage.open(how);
        let [left, top, width, height] = stage.panel.area().unwrap();
        for at in [[left, top], [left + width, top + height]] {
            point_to_menu_of(&mut stage, 2);
            stage.panel.open.as_mut().unwrap().menu.as_mut().unwrap().at = at;
            let (open, look) = (stage.panel.open.as_ref().unwrap(), stage.panel.look.as_ref().unwrap());
            let menu = open.menu.as_ref().unwrap();
            let mut found = vec![];
            for y in top..top + height {
                let line = |x| look::menu::find(menu, [x, y], &open.frame, look);
                found.extend((left..left + width).step_by(50).find_map(line));
            }
            found.dedup();
            assert!(found.into_iter().eq(0..menu.lines.len()), "{how:?} {at:?}");
        }
        stage.panel.close();
    }
}

/// A walk and the key that goes back ask for these.
#[test]
fn nobody_goes_to_a_window_that_was_ended_here() {
    let mut stage = Stage::new("ended-order", 2);
    stage.open([false, true]);
    let rows = &mut stage.panel.open.as_mut().unwrap().rows;
    let entries = (1..=3).map(|pane| Entry { pane, awake: true, ..Entry::default() }).collect();
    rows.follow(vec![Session { key: "a".into(), name: "a".into(), entries, ..Session::default() }]);
    rows.sort();
    assert_eq!(rows.top().0, [1, 2, 3]);
    rows.end("a:2".into(), false, vec![2]);
    assert_eq!(rows.top().0, [1, 3]);
    assert_eq!([1, 2, 3].map(|pane| stage.panel.has_ended(pane)), [false, true, false]);
}

#[test]
fn a_click_on_the_foot_undoes_and_one_on_what_ended_does_nothing() {
    let mut stage = Stage::new("click-undo", 2);
    stage.open([false, true]);
    assert!(stage.panel.note_ended(&one("garden-00:2", 2, Fate::End), &[2]));
    point_to(&mut stage, 2);
    assert_eq!(stage.panel.click(false), Wish::Nothing);
    stage.panel.open_menu();
    assert_eq!(choices(&stage), []);
    point(&mut stage, |stage| stage.panel.find() == Some(Item::Undo));
    assert_eq!((stage.panel.click(false), farewell(&stage)), (Wish::Nothing, None));
    stage.panel.follow(&stage.tabs, 3, &HashMap::new());
    assert_ne!(stage.panel.marks(), []);
}

/// Takes the list without these panes, as when their shells end by themselves or their machine says that they're gone.
fn lose(stage: &mut Stage, gone: &[u32]) {
    stage.panes.retain(|pane| !gone.contains(&pane.number));
    stage.panel.take(stage.listed(), &stage.tabs, &stage.list, |_, _| ());
    stage.panel.follow(&stage.tabs, 3, &HashMap::new());
}

/// A click is dropped once the row under the mouse changed by itself (`Open::unsure`). A key has nothing like it.
#[test]
fn a_key_is_not_for_the_row_that_took_the_place_of_one_that_left_by_itself() {
    let mut stage = Stage::new("left", 2);
    let far = Far::pane(1, 7);
    stage.panes.push(sofya_panes::Pane { number: far, session: "shed".into(), order: far, ..Default::default() });
    stage.open([false, true]);
    stage.panel.open.as_mut().unwrap().rows.point_to(Item::Window(far));
    assert!(matches!(end_key(&mut stage), Wish::Say(_)), "it's on another machine, and the key ends nothing");
    // That machine takes the window off its list, which it may do at any moment and as often as it likes.
    lose(&mut stage, &[far]);
    let now = cursor(&stage);
    assert_eq!(end_key(&mut stage), Wish::Nothing, "the key was for what was there, and the cursor is on {now:?}");
}

#[test]
fn enter_is_not_for_the_row_that_took_the_place_of_one_that_left_by_itself() {
    let mut stage = Stage::new("left-enter", 2);
    let far = Far::pane(1, 7);
    stage.panes.push(sofya_panes::Pane { number: far, session: "shed".into(), order: far, ..Default::default() });
    stage.open([false, true]);
    stage.panel.open.as_mut().unwrap().rows.point_to(Item::Window(far));
    assert_eq!(stage.enter(), Wish::Go { pane: far, new_tab: false });
    lose(&mut stage, &[far]);
    assert_eq!(stage.enter(), Wish::Nothing, "the cursor is on {:?}", cursor(&stage));
}

/// `Panel::change` asks `find` what is under the mouse, and the name of a session is nothing to `find`: only
/// `open_menu` looks for it.
#[test]
fn the_right_button_opens_no_menu_for_a_session_that_has_just_come_under_the_mouse() {
    let mut stage = Stage::new("name-moved", 3);
    let far = Far::pane(1, 7);
    stage.panes.push(sofya_panes::Pane { number: far, session: "shed".into(), order: far, ..Default::default() });
    stage.open([false, true]);
    let named = |stage: &Stage| match stage.panel.find_session() {
        Some(Item::Session(pane)) => {
            stage.panel.open.as_ref().unwrap().rows.whole(pane).map(|(name, _)| name.to_owned())
        }
        _ => None,
    };
    point(&mut stage, |stage| named(stage).as_deref() == Some("garden-01"));
    // The session above ends by itself, and all that is below it moves up. A window of another machine that leaves
    // those awake, which are above all that sleeps, does the same to the sessions of this one.
    lose(&mut stage, &[1, 2, 3]);
    let now = named(&stage);
    assert_ne!(now.as_deref(), Some("garden-01"), "another name is under the mouse");
    stage.panel.open_menu();
    let menu = stage.panel.open.as_ref().unwrap().menu.as_ref().map(|menu| menu.lines.last().unwrap().text.clone());
    assert_eq!(menu, None, "the mouse hasn't moved since garden-01 was under it, and now {now:?} is");
}
