//! What is in the menus of a Mac: everything that Sofya does, by its name and with its key, for somebody who knows none
//! of it yet. Each key is looked up where the keys are handled, so a menu can't show a wrong one.

use std::sync::OnceLock;

use sofya_app::{HELP, Keys, Line, Needs, Titled, WINDOW, key_above_tab};
use sofya_panes::Side;
use sofya_wire::{Scroll, Seek};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::{
    keys::{Shortcut, find, needs_no_window},
    prefix::{Command, commands},
    walk::Way,
};

/// Where the pages of the menu Help are.
const PAGES: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/main/docs/");
const REPORT: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new/choose");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choice {
    Press(Shortcut),
    /// What Control B and a key do.
    After(Command),
    /// One of the pages.
    Page(&'static str),
    Report,
}

impl Choice {
    /// The address to open, for what is on the web.
    pub fn address(self) -> Option<String> {
        match self {
            Self::Page(page) => Some(format!("{PAGES}{page}")),
            Self::Report => Some(REPORT.into()),
            Self::Press(_) | Self::After(_) => None,
        }
    }

    const fn needs(self) -> Needs {
        match self {
            Self::Press(Shortcut::Close) => Needs::Any, // it also closes the window about the app
            Self::Press(shortcut) if needs_no_window(shortcut) => Needs::Nothing,
            Self::Press(_) | Self::After(_) => Needs::Window,
            Self::Page(_) | Self::Report => Needs::Nothing,
        }
    }
}

/// How the window in front is, for the items that say what a click would do to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bars {
    pub bar: Part,
    pub tabs: Part,
    pub status: Part,
    pub panel: Panel,
}

/// Something that a window shows or hides.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Shown,
    Hidden,
    /// Nothing would show now, whatever its user asks for: the tabs of a window with one, the status line of a session
    /// that nobody named, and the title bar in full screen.
    Absent,
}

impl Part {
    /// The title of its item, and whether a click there does anything now.
    const fn says(self, show: &'static str, hide: &'static str) -> (&'static str, bool) {
        match self {
            Self::Shown => (hide, true),
            Self::Hidden => (show, true),
            Self::Absent => (show, false),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Panel {
    Closed,
    /// Over the terminal, with the keyboard.
    Card,
    /// Pinned beside the terminal.
    Beside {
        typing: bool,
    },
}

/// What an item is called in a window that is so, if that changes, and whether a click does anything there: it says
/// what a click would do, as in other apps, and is dim if that is nothing.
const fn said(shortcut: Shortcut, bars: Bars) -> Option<(&'static str, bool)> {
    Some(match (shortcut, bars.panel) {
        (Shortcut::Bar, _) => bars.bar.says("Show Title Bar", "Hide Title Bar"),
        (Shortcut::Row, _) => bars.tabs.says("Show Tabs", "Hide Tabs"),
        (Shortcut::Status, _) => bars.status.says("Show Status Line", "Hide Status Line"),
        (Shortcut::Panel, Panel::Closed) => ("Show Panel with Every Session", true),
        // Only one of the two hides it: its own key while it's over the terminal, and the key that pins it once it's
        // pinned, as its button there. Its own key then takes the keyboard there and back, and the panel stays.
        (Shortcut::Panel, Panel::Card) | (Shortcut::Pin, Panel::Beside { .. }) => ("Hide Panel", true),
        (Shortcut::Panel, Panel::Beside { typing: false }) => ("Go to Panel", true),
        (Shortcut::Panel, Panel::Beside { typing: true }) => ("Leave Panel", true),
        (Shortcut::Pin, Panel::Closed | Panel::Card) => ("Pin Panel", true),
        _ => return None,
    })
}

/// What follows the window: for each such item, its place among all as `menus` counts them, its title, and whether a
/// click there does anything.
pub fn titles(bars: Bars) -> Vec<(usize, &'static str, bool)> {
    static PLACES: OnceLock<Vec<(usize, Shortcut)>> = OnceLock::new();
    let places = PLACES.get_or_init(|| {
        let (_, _, choices) = menus();
        let place = |(place, choice): (usize, &Choice)| match *choice {
            Choice::Press(shortcut) => said(shortcut, bars).map(|_| (place, shortcut)),
            Choice::After(_) | Choice::Page(_) | Choice::Report => None,
        };
        choices.iter().enumerate().filter_map(place).collect()
    });
    let title = |(place, shortcut): &(usize, Shortcut)| {
        let (title, is_of_use) = said(*shortcut, bars)?;
        Some((*place, title, is_of_use))
    };
    places.iter().filter_map(title).collect()
}

enum Row {
    Press(&'static str, Shortcut),
    After(&'static str, Command),
    Other(&'static str, Choice),
    Own(sofya_app::Own),
    Gap,
    Menu(&'static str, &'static [Self]),
}
use Row::{After, Gap, Menu, Other, Own, Press};

/// In the menu of the app, after the line about it.
const FIRST: &[Row] = &[Gap, Press("Settings…", Shortcut::Settings), Press("Reload Settings", Shortcut::Reload)];

const MENUS: &[(&str, &[Row])] = &[
    (
        "File",
        &[
            Press("New Window", Shortcut::Open),
            Press("New Tab", Shortcut::OpenTab),
            Press("Reopen Closed Tab", Shortcut::Reopen),
            Gap,
            Press("Split Right", Shortcut::Split(Side::Right)),
            Press("Split Down", Shortcut::Split(Side::Down)),
            Gap,
            Press("Close", Shortcut::Close), // one of several splits, or the tab
            Press("Close Tab", Shortcut::CloseTab),
            Press("Close Window", Shortcut::CloseAll),
            Gap,
            Press("End Shell", Shortcut::End),
        ],
    ),
    (
        "Edit",
        &[
            Press("Copy", Shortcut::Copy),
            Press("Copy Output of Last Command", Shortcut::CopyOutput),
            Press("Paste", Shortcut::Paste),
            Press("Select All", Shortcut::SelectAll),
            Gap,
            Menu(
                "Find",
                &[
                    Press("Find…", Shortcut::Search),
                    Press("Find Above", Shortcut::Seek(Seek::Older)),
                    Press("Find Below", Shortcut::Seek(Seek::Newer)),
                    Press("Use Selection for Find", Shortcut::SearchSelected),
                    Press("Close Search", Shortcut::EndSearch),
                ],
            ),
            Press("Clear Screen and Scrollback", Shortcut::Clear),
        ],
    ),
    (
        "View",
        &[
            // These five say what a click does to a new window, and then follow the one in front: `said` has the others.
            Press("Show Panel with Every Session", Shortcut::Panel),
            Press("Pin Panel", Shortcut::Pin),
            Gap,
            Press("Larger Letters", Shortcut::Bigger),
            Press("Smaller Letters", Shortcut::Smaller),
            Press("Normal Size", Shortcut::OwnSize),
            Gap,
            Menu(
                "Scroll",
                &[
                    Press("To Previous Command", Shortcut::Scroll(Scroll::PromptUp)),
                    Press("To Next Command", Shortcut::Scroll(Scroll::PromptDown)),
                    Gap,
                    Press("Page Up", Shortcut::Scroll(Scroll::PageUp)),
                    Press("Page Down", Shortcut::Scroll(Scroll::PageDown)),
                    Press("To Top", Shortcut::Scroll(Scroll::Top)),
                    Press("To End", Shortcut::Scroll(Scroll::Bottom)),
                ],
            ),
            Gap,
            Press("Show Tabs", Shortcut::Row),
            Press("Show Status Line", Shortcut::Status),
            Press("Show Title Bar", Shortcut::Bar),
            Press("Full Screen", Shortcut::FullScreen),
        ],
    ),
    (
        "Session",
        &[
            After("New Window in This Session", Command::Open),
            After("Next Window", Command::Next),
            After("Previous Window", Command::Previous),
            After("Last Window", Command::Last),
            After("Last Session", Command::LastSession),
            Gap,
            Press("Next Split", Shortcut::NextShell),
            Press("Previous Split", Shortcut::PreviousShell),
            Menu(
                "Go to Split",
                &[
                    Press("Left", Shortcut::Go(Side::Left)),
                    Press("Right", Shortcut::Go(Side::Right)),
                    Press("Above", Shortcut::Go(Side::Up)),
                    Press("Below", Shortcut::Go(Side::Down)),
                ],
            ),
            Press("Zoom Split", Shortcut::Zoom), // away from the Zoom of macOS, which is for the whole window
            Menu(
                "Resize Splits",
                &[
                    Press("Same Room for All", Shortcut::Even),
                    Gap,
                    Press("Move Line Left", Shortcut::Stretch(Side::Left)),
                    Press("Move Line Right", Shortcut::Stretch(Side::Right)),
                    Press("Move Line Up", Shortcut::Stretch(Side::Up)),
                    Press("Move Line Down", Shortcut::Stretch(Side::Down)),
                ],
            ),
            After("Make Split a Window", Command::BreakOff),
            Gap,
            After("Rename Window…", Command::NameWindow),
            After("Rename Session…", Command::NameSession),
            After("Move Window Left", Command::MoveLeft),
            After("Move Window Right", Command::MoveRight),
            Gap,
            After("Put Window to Sleep", Command::Sleep),
            After("End Window", Command::End),
            After("Leave Session", Command::Leave),
        ],
    ),
    (
        WINDOW,
        &[
            Press("Minimize", Shortcut::Minimize),
            Own(sofya_app::Own::Zoom),
            Gap,
            Press("Next Tab", Shortcut::NextTab),
            Press("Previous Tab", Shortcut::PreviousTab),
            Gap,
            Press("Last Used Window", Shortcut::LastUsed),
            Press("Next Window in the Panel", Shortcut::Walk(Way::Down)),
            Press("Previous Window in the Panel", Shortcut::Walk(Way::Up)),
            Press("Next Window That Needs You", Shortcut::NextCall),
            Press("Mark as Not Seen", Shortcut::NotSeen),
            Gap,
            Own(sofya_app::Own::BringAllToFront),
        ],
    ),
    (
        HELP,
        &[
            Other("Using Sofya", Choice::Page("using.md")),
            Other("All the Keys", Choice::Page("using.md#keys-and-mouse")),
            Other("Agents in Sofya", Choice::Page("agents.md")),
            Gap,
            Other("Report a Bug…", Choice::Report),
        ],
    ),
];

/// The lines for the menu of the app, the other menus, and what each item of them all does, in order.
pub fn menus() -> (Vec<Line>, Vec<Titled>, Vec<Choice>) {
    let mut choices = vec![];
    let first = lines(FIRST, &mut choices);
    let menus = MENUS.iter().map(|(title, rows)| (*title, lines(rows, &mut choices))).collect();
    (first, menus, choices)
}

fn lines(rows: &[Row], choices: &mut Vec<Choice>) -> Vec<Line> {
    let line = |row: &Row| {
        let (title, choice) = match *row {
            Press(title, shortcut) => (title, Choice::Press(shortcut)),
            After(title, command) => (title, Choice::After(command)),
            Other(title, choice) => (title, choice),
            Own(own) => return Line::Own(own),
            Gap => return Line::Gap,
            Menu(title, rows) => return Line::Menu((title, lines(rows, choices))),
        };
        choices.push(choice);
        Line::Item { title, keys: keys(choice), needs: choice.needs() }
    };
    rows.iter().map(line).collect()
}

fn keys(choice: Choice) -> Keys {
    match choice {
        // Told, so that the window gets the key, and hears when Control is up.
        Choice::Press(Shortcut::LastUsed) => {
            let key = key_above_tab().unwrap_or_else(|| " and the key above Tab".into());
            Keys::Told(format!("⌃{key}"))
        }
        Choice::Press(shortcut) => key(shortcut),
        Choice::After(command) => {
            let all = commands();
            let key = all.iter().find(|(_, found)| *found == command).map(|(key, _)| key);
            key.map_or(Keys::None, |key| Keys::Told(format!("⌃B {key}")))
        }
        Choice::Page(_) | Choice::Report => Keys::None,
    }
}

/// The named keys that a menu can show, as `AppKit` writes them.
const NAMED: [(NamedKey, char); 9] = [
    (NamedKey::Enter, '\r'),
    (NamedKey::ArrowUp, '\u{f700}'),
    (NamedKey::ArrowDown, '\u{f701}'),
    (NamedKey::ArrowLeft, '\u{f702}'),
    (NamedKey::ArrowRight, '\u{f703}'),
    (NamedKey::Home, '\u{f729}'),
    (NamedKey::End, '\u{f72b}'),
    (NamedKey::PageUp, '\u{f72c}'),
    (NamedKey::PageDown, '\u{f72d}'),
];

/// What a menu calls this in a window whose panel is so, for something else that does the same: a button of the
/// title bar says what its item says. Nothing here asks it of an item that follows another part of the window.
pub fn name(shortcut: Shortcut, panel: Panel) -> Option<&'static str> {
    fn among(rows: &'static [Row], shortcut: Shortcut) -> Option<&'static str> {
        rows.iter().find_map(|row| match row {
            Press(name, its) if *its == shortcut => Some(*name),
            Menu(_, rows) => among(rows, shortcut),
            _ => None,
        })
    }
    let bars = Bars { bar: Part::Absent, tabs: Part::Absent, status: Part::Absent, panel };
    let follows = said(shortcut, bars).map(|(name, _)| name);
    follows.or_else(|| MENUS.iter().find_map(|(_, rows)| among(rows, shortcut)))
}

/// Its key as a menu shows it, such as `⇧⌘S`. Empty if it has none with Command.
pub fn hint(shortcut: Shortcut) -> String {
    let Keys::Command { key, shift, option, control } = key(shortcut) else { return String::new() };
    let held = [(control, '⌃'), (option, '⌥'), (shift, '⇧'), (true, '⌘')];
    held.into_iter().filter(|(is_held, _)| *is_held).map(|(_, sign)| sign).chain([key.to_ascii_uppercase()]).collect()
}

/// The key with Command that does this. Of two, the one with fewer modifiers, and of two letters the later one: S for
/// the panel at the side, and not P.
fn key(shortcut: Shortcut) -> Keys {
    const SHIFT: ModifiersState = ModifiersState::SHIFT;
    const OPTION: ModifiersState = ModifiersState::ALT;
    const CONTROL: ModifiersState = ModifiersState::CONTROL;
    let letters = ('!'..='`').chain(('a'..='z').rev()).filter(|key| !key.is_ascii_uppercase());
    let letters = letters.map(|key| (Key::Character(String::from(key).into()), key));
    let all: Vec<_> = letters.chain(NAMED.map(|(name, key)| (Key::Named(name), key))).collect();
    for more in [ModifiersState::empty(), SHIFT, OPTION, CONTROL, SHIFT | OPTION, SHIFT | CONTROL] {
        if let Some((_, key)) = all.iter().find(|(key, _)| find(key, ModifiersState::SUPER | more) == Some(shortcut)) {
            let [shift, option, control] = [SHIFT, OPTION, CONTROL].map(|one| more.contains(one));
            return Keys::Command { key: *key, shift, option, control };
        }
    }
    Keys::None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::listing::{COMMANDS, SHORTCUTS};

    /// The three that show or hide a part of the window are found together.
    #[test]
    fn the_title_bar_the_tabs_and_the_status_line_have_option_and_command() {
        for (shortcut, letter) in [(Shortcut::Bar, 't'), (Shortcut::Row, 'b'), (Shortcut::Status, '/')] {
            let keys = Keys::Command { key: letter, shift: false, option: true, control: false };
            assert_eq!(key(shortcut), keys, "{shortcut:?}");
        }
    }

    /// What no menu has, and why.
    const LEFT_OUT: [Shortcut; 9] = [
        Shortcut::Quit,   // winit's menu of the app has it
        Shortcut::Emoji,  // macOS adds it to the menu Edit by itself
        Shortcut::Tab(0), // the tabs are on the screen
        Shortcut::Tab(usize::MAX),
        Shortcut::Type("\x01"), // these are for hands that are on the keyboard already
        Shortcut::Type("\x05"),
        Shortcut::Type("\x1bb"),
        Shortcut::Type("\x1bf"),
        Shortcut::Type("\x15"),
    ];

    /// A new window: one tab, and a session that nobody named.
    const NEW: Bars = Bars {
        bar: if crate::system::BAR { Part::Shown } else { Part::Hidden },
        tabs: Part::Absent,
        status: Part::Absent,
        panel: Panel::Closed,
    };

    /// The title of each item, in the order of the choices.
    fn written(lines: &[Line]) -> Vec<&'static str> {
        let written = |line: &Line| match line {
            Line::Item { title, .. } => vec![*title],
            Line::Menu((_, lines)) => written(lines),
            Line::Own(_) | Line::Gap => vec![],
        };
        lines.iter().flat_map(written).collect()
    }

    #[test]
    fn an_item_that_shows_or_hides_says_which_of_the_two_a_click_would_do() {
        let with = |panel| Bars { panel, ..NEW };
        let pinned = |typing| with(Panel::Beside { typing });
        let all = [
            (Shortcut::Bar, Bars { bar: Part::Hidden, ..NEW }, "Show Title Bar"),
            (Shortcut::Bar, Bars { bar: Part::Shown, ..NEW }, "Hide Title Bar"),
            (Shortcut::Row, Bars { tabs: Part::Shown, ..NEW }, "Hide Tabs"),
            (Shortcut::Row, Bars { tabs: Part::Hidden, ..NEW }, "Show Tabs"),
            (Shortcut::Status, Bars { status: Part::Hidden, ..NEW }, "Show Status Line"),
            (Shortcut::Status, Bars { status: Part::Shown, ..NEW }, "Hide Status Line"),
            (Shortcut::Panel, with(Panel::Closed), "Show Panel with Every Session"),
            (Shortcut::Panel, with(Panel::Card), "Hide Panel"),
            (Shortcut::Panel, pinned(false), "Go to Panel"), // it's there already, and stays
            (Shortcut::Panel, pinned(true), "Leave Panel"),
            (Shortcut::Pin, with(Panel::Closed), "Pin Panel"),
            (Shortcut::Pin, with(Panel::Card), "Pin Panel"),
            (Shortcut::Pin, pinned(false), "Hide Panel"),
            (Shortcut::Pin, pinned(true), "Hide Panel"),
        ];
        for (shortcut, bars, title) in all {
            assert_eq!(said(shortcut, bars), Some((title, true)), "{shortcut:?} with {bars:?}");
        }
        assert_eq!(said(Shortcut::FullScreen, NEW), None, "the others are called the same however the window is");
    }

    /// Nobody clicks for nothing, or looks for what changed.
    #[test]
    fn an_item_is_dim_where_nothing_would_show_whatever_is_asked_for() {
        let absent = Bars { bar: Part::Absent, ..NEW };
        for (shortcut, title) in
            [(Shortcut::Bar, "Show Title Bar"), (Shortcut::Row, "Show Tabs"), (Shortcut::Status, "Show Status Line")]
        {
            assert_eq!(said(shortcut, absent), Some((title, false)), "{shortcut:?}");
        }
        let dim = |bars| titles(bars).iter().filter(|(_, _, is_of_use)| !is_of_use).count();
        assert_eq!([dim(absent), dim(NEW)], [3, 2], "a new window has a title bar to show");
    }

    /// Two of them would leave whoever looks for one to guess.
    #[test]
    fn only_one_item_hides_the_panel_however_it_is() {
        for panel in [Panel::Closed, Panel::Card, Panel::Beside { typing: false }, Panel::Beside { typing: true }] {
            let titles = titles(Bars { panel, ..NEW });
            let hide = titles.iter().filter(|(_, title, _)| *title == "Hide Panel").count();
            assert_eq!(hide, usize::from(panel != Panel::Closed), "{panel:?}: {titles:?}");
        }
    }

    #[test]
    fn the_titles_that_follow_the_window_are_for_their_own_items_which_begin_as_in_a_new_one() {
        let (first, menus, choices) = menus();
        let lines = menus.iter().flat_map(|(_, lines)| written(lines));
        let written: Vec<_> = written(&first).into_iter().chain(lines).collect();
        assert_eq!(written.len(), choices.len());
        let shown = if NEW.bar == Part::Shown { Part::Hidden } else { Part::Shown };
        let other = Bars { bar: shown, tabs: Part::Shown, status: Part::Shown, panel: Panel::Beside { typing: false } };
        let keys = [Shortcut::Panel, Shortcut::Pin, Shortcut::Row, Shortcut::Status, Shortcut::Bar];
        for bars in [NEW, other] {
            let titles = titles(bars);
            let items: Vec<_> = titles.iter().map(|(place, ..)| choices[*place]).collect();
            assert_eq!(items, keys.map(Choice::Press), "each with the place of what does it, for {bars:?}");
            let same = titles.iter().filter(|(place, title, _)| written[*place] == *title).count();
            assert_eq!(same, if bars == NEW { keys.len() } else { 0 }, "the menus are made for a new window");
        }
        assert!(written.iter().all(|title| !title.contains(" or ")), "none says two things: {written:?}");
    }

    #[test]
    fn whatever_has_a_key_is_in_a_menu_with_it() {
        let (_, _, choices) = menus();
        for (shortcut, what) in SHORTCUTS {
            let is_there = choices.contains(&Choice::Press(shortcut));
            assert!(is_there != LEFT_OUT.contains(&shortcut), "{what}: it goes in a menu, or is left out for a reason");
            assert!(!is_there || keys(Choice::Press(shortcut)) != Keys::None, "{what}: a menu shows its key");
        }
        for (command, what) in COMMANDS {
            let is_there = choices.contains(&Choice::After(command));
            // These have a key of their own, and the item shows that.
            let has_key = match command {
                Command::Panel => Some(Shortcut::Panel),
                Command::Split(side) => Some(Shortcut::Split(side)),
                Command::Toward(side) => Some(Shortcut::Go(side)),
                Command::NextShell => Some(Shortcut::NextShell),
                Command::Zoom => Some(Shortcut::Zoom),
                Command::CloseTab => Some(Shortcut::CloseTab),
                _ => None,
            };
            assert!(has_key.is_none_or(|key| choices.contains(&Choice::Press(key))), "{what}");
            assert!(is_there != (has_key.is_some() || matches!(command, Command::Go(_))), "{what}");
        }
        // The list of keys has one line for all four.
        for side in [Side::Left, Side::Right, Side::Up, Side::Down] {
            for shortcut in [Shortcut::Go(side), Shortcut::Stretch(side)] {
                assert!(choices.contains(&Choice::Press(shortcut)) && key(shortcut) != Keys::None, "{shortcut:?}");
            }
        }
    }

    #[test]
    fn a_menu_shows_the_key_that_people_learn() {
        let told = |choice| match keys(choice) {
            Keys::None => String::new(),
            Keys::Told(keys) => keys,
            Keys::Command { key, shift, option, control } => {
                let held = [(control, '⌃'), (option, '⌥'), (shift, '⇧'), (true, '⌘')];
                held.into_iter().filter(|(is_held, _)| *is_held).map(|(_, sign)| sign).chain([key]).collect()
            }
        };
        for (shortcut, keys) in [
            (Shortcut::Panel, "⌘p"),
            (Shortcut::Pin, "⇧⌘s"),
            (Shortcut::Close, "⌘w"),
            (Shortcut::CloseTab, "⌃⌘w"),
            (Shortcut::CloseAll, "⌥⌘w"),
            (Shortcut::Split(Side::Down), "⇧⌘d"),
            (Shortcut::NextShell, "⌘]"),
            (Shortcut::Zoom, "⇧⌘\r"),
            (Shortcut::Go(Side::Left), "⌥⌘\u{f702}"),
            (Shortcut::Stretch(Side::Right), "⌃⌘\u{f703}"),
            (Shortcut::Even, "⌃⌘="),
            (Shortcut::NextTab, "⇧⌘]"),
            (Shortcut::Walk(Way::Down), "⇧⌘j"),
            (Shortcut::Bigger, "⌘+"),
            (Shortcut::Settings, "⌘,"),
            (Shortcut::Reload, "⇧⌘,"),
            (Shortcut::FullScreen, "⌘\r"),
            (Shortcut::Scroll(Scroll::PromptUp), "⌘\u{f700}"),
        ] {
            assert_eq!(told(Choice::Press(shortcut)), keys, "{shortcut:?}");
        }
        assert_eq!(told(Choice::After(Command::NameSession)), "⌃B $");
    }

    #[test]
    fn no_item_is_there_twice_and_each_page_exists() {
        let (_, _, choices) = menus();
        for (place, choice) in choices.iter().enumerate() {
            assert!(!choices[..place].contains(choice), "{choice:?}");
        }
        let addresses = choices.iter().filter_map(|choice| choice.address());
        for address in addresses.chain([crate::settings::PAGE.into()]) {
            if let Some(page) = address.strip_prefix(PAGES) {
                let (file, heading) = page.split_once('#').unwrap_or((page, ""));
                let docs = concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/");
                let text = std::fs::read_to_string(format!("{docs}{file}")).unwrap();
                let has = |line: &str| {
                    let words = line.trim_start_matches('#').trim().to_lowercase().replace(' ', "-");
                    line.starts_with('#') && words == heading
                };
                assert!(heading.is_empty() || text.lines().any(has), "{page}");
            }
        }
    }
}
