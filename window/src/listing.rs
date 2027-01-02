//! The output of `sofya list-keys`. It asks the code that handles the keys about each possible one, so it can't be
//! wrong. The keys come in groups, and a word brings only those that answer to it.

use sofya_panes::Side;
use sofya_wire::{Scroll, Seek};
use winit::keyboard::{Key, ModifiersState, NamedKey};

use crate::{
    keys::{MAC, Shortcut, find},
    prefix::{Command, commands},
    walk::Way,
};

/// The named keys that a shortcut may have.
const NAMED: [(NamedKey, &str); 13] = [
    (NamedKey::Enter, "Enter"),
    (NamedKey::Tab, "Tab"),
    (NamedKey::Space, "Space"),
    (NamedKey::Backspace, "Backspace"),
    (NamedKey::Insert, "Insert"),
    (NamedKey::Home, "Home"),
    (NamedKey::End, "End"),
    (NamedKey::PageUp, "Page Up"),
    (NamedKey::PageDown, "Page Down"),
    (NamedKey::ArrowLeft, "←"),
    (NamedKey::ArrowRight, "→"),
    (NamedKey::ArrowUp, "↑"),
    (NamedKey::ArrowDown, "↓"),
];
const F11: (NamedKey, &str) = (NamedKey::F11, "F11");

/// Characters that Shift makes of others. If both do the same, the list only has the second.
const SHIFTED: [(&str, &str); 3] = [("{", "["), ("}", "]"), ("<", ",")];

/// Without Super, which belongs to the desktop on other systems.
const TRIED: usize = if MAC { 4 } else { 3 };
const MODIFIERS: [(ModifiersState, &str); 4] = [
    (ModifiersState::CONTROL, "Control"),
    (ModifiersState::SHIFT, "Shift"),
    (ModifiersState::ALT, if MAC { "Option" } else { "Alt" }),
    (ModifiersState::SUPER, "Command"),
];

/// This runs in a shell, which may be far from the keyboard, so it can't say what is on the key.
const ABOVE_TAB: &str = "Control and the key above Tab";

/// The first eight tabs, and the nine panes, share a line.
const TABS: usize = 8;
const WINDOWS: usize = 9;

/// What a key is for. The list has a title for each, and so has the table of `docs/using.md`, in this order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    Tabs,
    /// Only keys after Control B are for these, and the doc has a table of their own for them.
    Windows,
    /// The parts of a window that has several.
    Splits,
    Around,
    Search,
    Line,
    App,
}

impl Group {
    const ALL: [Self; 7] = [Self::Tabs, Self::Windows, Self::Splits, Self::Around, Self::Search, Self::Line, Self::App];

    const fn title(self) -> &'static str {
        match self {
            Self::Tabs => "Tabs",
            Self::Windows => "Sessions and windows",
            Self::Splits => "Splits",
            Self::Around => "Get around",
            Self::Search => "Search and copy",
            Self::Line => "Edit the line",
            Self::App => "The app",
        }
    }

    /// What people call it, besides the words of its title.
    const fn also(self) -> &'static [&'static str] {
        match self {
            Self::Splits => &["pane"],
            Self::Tabs | Self::Windows | Self::Around | Self::Search | Self::Line | Self::App => &[],
        }
    }

    /// Whether somebody who types this word means all of it.
    fn is_called(self, word: &str) -> bool {
        words(self.title()).any(|its| its == word) || self.also().contains(&word)
    }
}

/// What people look for, and the word that the list has for it.
const MEANT: [(&str, &str); 2] = [("font", "letter"), ("zoom", "room")];

/// The word that the list has for this one.
fn meant(word: &str) -> &str {
    MEANT.iter().find(|(looked, _)| *looked == word).map_or(word, |(_, meant)| meant)
}

/// The words of a text as one looks for them: in small letters, and one or many alike.
fn words(text: &str) -> impl Iterator<Item = String> {
    let parts = text.split(|letter: char| !letter.is_alphanumeric()).filter(|part| !part.is_empty());
    parts.map(|part| {
        let word = part.to_lowercase();
        word.strip_suffix('s').filter(|one| one.len() > 2).map_or_else(|| word.clone(), ToOwned::to_owned)
    })
}

/// What each shortcut does, in the order of the list: a test holds them to it.
pub const SHORTCUTS: [(Shortcut, &str); 59] = [
    (Shortcut::OpenTab, "a new tab"),
    (Shortcut::Open, "a new window of the app"),
    (Shortcut::Close, "close the tab, whose shell goes on, or this shell of several in it"),
    (Shortcut::CloseTab, "close the tab with all its shells"),
    (Shortcut::CloseAll, "close the window of the app, with all its tabs"),
    (Shortcut::Reopen, "bring back the last tab that was closed"),
    (Shortcut::End, "end the shell of the tab, or the window that is lit in the panel"),
    (Shortcut::Tab(0), "to that tab"),
    (Shortcut::Tab(usize::MAX), "to the last tab"),
    (Shortcut::NextTab, "to the next tab"),
    (Shortcut::PreviousTab, "to the tab before"),
    (Shortcut::Split(Side::Right), "a new split, at the right of this one"),
    (Shortcut::Split(Side::Down), "a new split, below this one"),
    (Shortcut::Go(Side::Left), "to the split at that side"),
    (Shortcut::NextShell, "to the next split of this window"),
    (Shortcut::PreviousShell, "to the one before"),
    (Shortcut::Stretch(Side::Left), "move the line beside this split to that side"),
    (Shortcut::Even, "give all the splits of this window the same room"),
    (Shortcut::Zoom, "give all the room to this split, or back to the others"),
    (Shortcut::Panel, "the panel, with every session and window"),
    (Shortcut::Pin, "the panel, beside the terminal"),
    (Shortcut::NextCall, "to the next window whose agent needs you, or answered"),
    (Shortcut::LastUsed, "back to the window used before; hold Control for a list of them, where Shift goes up"),
    (Shortcut::Walk(Way::Down), "to the next awake window, in the order of the panel"),
    (Shortcut::Walk(Way::Up), "to the one before"),
    (Shortcut::NotSeen, "mark the window as not seen, or as seen; in the panel, the one that is lit"),
    (Shortcut::Scroll(Scroll::PageUp), "a page up"),
    (Shortcut::Scroll(Scroll::PageDown), "a page down"),
    (Shortcut::Scroll(Scroll::Top), "to the beginning of what scrolled away"),
    (Shortcut::Scroll(Scroll::Bottom), "back to the end"),
    (Shortcut::Scroll(Scroll::PromptUp), "to where the command above began"),
    (Shortcut::Scroll(Scroll::PromptDown), "to where the command below began"),
    (Shortcut::Search, "look for something"),
    (Shortcut::Seek(Seek::Older), "to the match above"),
    (Shortcut::Seek(Seek::Newer), "to the match below"),
    (Shortcut::SearchSelected, "look for what is selected"),
    (Shortcut::EndSearch, "close the search"),
    (Shortcut::Copy, "copy what is selected"),
    (Shortcut::Paste, "paste"),
    (Shortcut::CopyOutput, "copy what the last command printed"),
    (Shortcut::SelectAll, "select everything"),
    (Shortcut::Clear, "empty the screen, and forget what scrolled away"),
    (Shortcut::Type("\x01"), "to the beginning of the line"),
    (Shortcut::Type("\x05"), "to the end of the line"),
    (Shortcut::Type("\x1bb"), "a word back"),
    (Shortcut::Type("\x1bf"), "a word on"),
    (Shortcut::Type("\x15"), "delete to the beginning of the line"),
    (Shortcut::Emoji, "pick an emoji"),
    (Shortcut::Bigger, "larger letters"),
    (Shortcut::Smaller, "smaller letters"),
    (Shortcut::OwnSize, "letters of the size in the settings"),
    (Shortcut::FullScreen, "full screen, and back"),
    (Shortcut::Bar, "show the title bar, or hide it"),
    (Shortcut::Row, "hide the row of tabs, or show it"),
    (Shortcut::Status, "hide the status line, with the windows of the session, or show it"),
    (Shortcut::Minimize, "minimize the window"),
    (Shortcut::Settings, "open the settings, or the page about them while there are none"),
    (Shortcut::Reload, "read the settings again"),
    (Shortcut::Quit, "quit; the next time the windows are back with their tabs"),
];

pub const COMMANDS: [(Command, &str); 21] = [
    (Command::CloseTab, "close the tab with all its shells"),
    (Command::Open, "open a window in this session"),
    (Command::Go(1), "to that window"),
    (Command::Next, "to the next window"),
    (Command::Previous, "to the window before"),
    (Command::Last, "to the last awake window that you were in"),
    (Command::LastSession, "to the last awake session that you were in"),
    (Command::Leave, "leave the session"),
    (Command::MoveLeft, "move the window to the left"),
    (Command::MoveRight, "move the window to the right"),
    (Command::NameWindow, "name the window"),
    (Command::NameSession, "name the session"),
    (Command::Sleep, "put the window to sleep"),
    (Command::End, "end the window for good"),
    (Command::Split(Side::Right), "a new split, at the right of this one"),
    (Command::Split(Side::Down), "a new split, below this one"),
    (Command::BreakOff, "make this split a window of its own"),
    (Command::Toward(Side::Left), "to the split at that side"),
    (Command::NextShell, "to the next split of this window"),
    (Command::Zoom, "give all the room to this split, or back to the others"),
    (Command::Panel, "the panel, with every session and window"),
];

const AFTER: &str = "Control B, and then (twice, one is for the program there):";
const MORE: &str = "The search, the panel and the mouse have more: docs/using.md, where Sofya's code is.";

/// A group with the keys that it has here, each with what it does.
struct Section {
    title: &'static str,
    lines: Vec<(String, &'static str)>,
}

/// The keys of the app and then those after Control B, each under the title of its group. With words, only what
/// answers to all of them, and if nothing does, the names of the groups, to say so. Nothing answers to what has no
/// word in it, such as a question mark.
pub fn keys(asked: &[String]) -> Result<String, String> {
    let wanted: Vec<_> = asked.iter().flat_map(|word| words(word)).collect();
    let direct = sections(&SHORTCUTS, &shortcuts(), &wanted);
    let after = sections(&COMMANDS, &commands(), &wanted);
    if direct.is_empty() && after.is_empty() || wanted.is_empty() && !asked.is_empty() {
        let titles: Vec<_> = Group::ALL.into_iter().map(Group::title).collect();
        return Err(format!("no key answers to {}. The groups: {}", asked.join(" "), titles.join(", ")));
    }
    Ok(write(&direct, &after, wanted.is_empty()))
}

/// The only place that knows how the list looks.
fn write(direct: &[Section], after: &[Section], is_whole: bool) -> String {
    let mut parts = vec![];
    parts.extend((!direct.is_empty()).then(|| table(direct)));
    parts.extend((!after.is_empty()).then(|| format!("{AFTER}\n\n{}", table(after))));
    parts.extend(is_whole.then(|| format!("{MORE}\n")));
    parts.join("\n")
}

/// The groups of one part, with a line between them, and the keys of all in one column.
fn table(sections: &[Section]) -> String {
    let keys = sections.iter().flat_map(|section| &section.lines).map(|(keys, _)| keys.chars().count());
    let width = keys.max().unwrap_or(0);
    let line = |(keys, what): &(String, &str)| format!("    {keys:width$}  {what}\n");
    let section =
        |section: &Section| format!("{}\n{}", section.title, section.lines.iter().map(line).collect::<String>());
    sections.iter().map(section).collect::<Vec<_>>().join("\n")
}

/// What is told of these, by group. It leaves out what has no key on this system, and a group that has nothing left.
fn sections<T: Told>(told: &[(T, &'static str)], keys: &[(String, T)], wanted: &[String]) -> Vec<Section> {
    let section = |group: Group| {
        let its = told.iter().filter(|(one, what)| one.group() == group && answers(group, what, wanted));
        let lines: Vec<_> =
            its.map(|(one, what)| (of(keys, *one), *what)).filter(|(keys, _)| !keys.is_empty()).collect();
        (!lines.is_empty()).then(|| Section { title: group.title(), lines })
    };
    Group::ALL.into_iter().filter_map(section).collect()
}

/// Whether each of these words is a name of the group, or in what the line says.
fn answers(group: Group, what: &str, wanted: &[String]) -> bool {
    let said: Vec<_> = words(what).collect();
    wanted.iter().all(|word| group.is_called(word) || said.iter().any(|one| one == word || one == meant(word)))
}

fn of<T: Told>(all: &[(String, T)], wanted: T) -> String {
    let its = all.iter().filter(|(_, found)| *found == wanted);
    let its: Vec<_> =
        its.map(|(key, _)| wanted.told().map_or_else(|| key.clone(), |with| with.replace("{}", key))).collect();
    its.join(", ")
}

/// What the list needs to know of a shortcut, or of a command after Control B.
trait Told: Copy + PartialEq {
    /// The title that it goes under. No arm takes whatever is left, so a new one doesn't compile before it has a group.
    fn group(self) -> Group;

    /// Those that differ only by a number or a side share a line: what to say of all of them, if this is the first.
    /// `{}` is for its key.
    fn told(self) -> Option<String>;
}

impl Told for Shortcut {
    fn group(self) -> Group {
        match self {
            Self::OpenTab
            | Self::Open
            | Self::Close
            | Self::CloseTab
            | Self::CloseAll
            | Self::Reopen
            | Self::End
            | Self::Tab(_)
            | Self::NextTab
            | Self::PreviousTab => Group::Tabs,
            Self::Split(_)
            | Self::Go(_)
            | Self::NextShell
            | Self::PreviousShell
            | Self::Stretch(_)
            | Self::Even
            | Self::Zoom => Group::Splits,
            Self::Panel
            | Self::Pin
            | Self::NextCall
            | Self::LastUsed
            | Self::Walk(_)
            | Self::NotSeen
            | Self::Scroll(_) => Group::Around,
            Self::Search
            | Self::Seek(_)
            | Self::SearchSelected
            | Self::EndSearch
            | Self::Copy
            | Self::Paste
            | Self::CopyOutput
            | Self::SelectAll
            | Self::Clear => Group::Search,
            Self::Type(_) | Self::Emoji => Group::Line,
            Self::Bigger
            | Self::Smaller
            | Self::OwnSize
            | Self::FullScreen
            | Self::Bar
            | Self::Row
            | Self::Status
            | Self::Minimize
            | Self::Settings
            | Self::Reload
            | Self::Quit => Group::App,
        }
    }

    fn told(self) -> Option<String> {
        match self {
            Self::Tab(0) => Some(format!("{{}} to {TABS}")),
            Self::Go(Side::Left) | Self::Stretch(Side::Left) => Some("{} or another arrow".into()),
            _ => None,
        }
    }
}

impl Told for Command {
    fn group(self) -> Group {
        match self {
            Self::CloseTab => Group::Tabs,
            Self::Open
            | Self::Go(_)
            | Self::Next
            | Self::Previous
            | Self::Last
            | Self::LastSession
            | Self::Leave
            | Self::MoveLeft
            | Self::MoveRight
            | Self::NameWindow
            | Self::NameSession
            | Self::Sleep
            | Self::End => Group::Windows,
            Self::Split(_) | Self::BreakOff | Self::Toward(_) | Self::NextShell | Self::Zoom => Group::Splits,
            Self::Panel => Group::Around,
        }
    }

    fn told(self) -> Option<String> {
        match self {
            Self::Go(1) => Some(format!("{{}} to {WINDOWS}")),
            Self::Toward(Side::Left) => Some("an arrow".into()),
            _ => None,
        }
    }
}

/// Every key with the fewest modifiers that make it do something.
fn shortcuts() -> Vec<(String, Shortcut)> {
    let characters = (' '..='~').filter(|character| !character.is_ascii_uppercase() && *character != ' ');
    let characters = characters
        .map(|character| (Key::Character(String::from(character).into()), character.to_uppercase().to_string()));
    let named = NAMED.into_iter().chain([F11]).map(|(key, name)| (Key::Named(key), name.to_owned()));
    let mut all = vec![(ABOVE_TAB.to_owned(), Shortcut::LastUsed)];
    for (key, name) in characters.chain(named) {
        for modifiers in 0..1 << TRIED {
            let Some(shortcut) = found(&key, modifiers) else { continue };
            let is_more =
                (0..modifiers).any(|fewer| fewer & modifiers == fewer && found(&key, fewer) == Some(shortcut));
            let first =
                SHIFTED.iter().find(|(shifted, _)| *shifted == name).map(|(_, first)| Key::Character((*first).into()));
            let is_shifted = first.is_some_and(|first| found(&first, modifiers) == Some(shortcut));
            if !is_more && !is_shifted {
                all.push((format!("{}{name}", held(modifiers)), shortcut));
            }
        }
    }
    all
}

/// The modifiers of this number, which has a bit for each of `MODIFIERS`.
fn state(modifiers: usize) -> impl Iterator<Item = (ModifiersState, &'static str)> {
    MODIFIERS.into_iter().enumerate().filter(move |(bit, _)| modifiers >> bit & 1 == 1).map(|(_, one)| one)
}

fn found(key: &Key, modifiers: usize) -> Option<Shortcut> {
    find(key, state(modifiers).map(|(modifier, _)| modifier).collect())
}

fn held(modifiers: usize) -> String {
    state(modifiers).flat_map(|(_, name)| [name, " "]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_key_that_does_something_is_told_with_what_it_does() {
        for (key, shortcut) in shortcuts() {
            let is_told = SHORTCUTS.iter().any(|(told, _)| *told == shortcut);
            assert!(
                is_told || matches!(shortcut, Shortcut::Tab(1..TABS) | Shortcut::Go(_) | Shortcut::Stretch(_)),
                "{key}: {shortcut:?}"
            );
        }
        for (key, command) in commands() {
            let is_told = COMMANDS.iter().any(|(told, _)| *told == command);
            assert!(is_told || matches!(command, Command::Go(2..=WINDOWS) | Command::Toward(_)), "{key}: {command:?}");
        }
        for (command, _) in COMMANDS {
            assert_ne!(of(&commands(), command), "", "{command:?}");
        }
    }

    /// A key that isn't tried could do something, and the list wouldn't have it.
    #[test]
    fn every_key_with_a_name_that_is_looked_for_is_tried() {
        let code = include_str!("keys.rs").split("#[cfg(test)]").next().unwrap();
        let tried: Vec<_> = NAMED.iter().chain([&F11]).map(|(key, _)| format!("{key:?}")).collect();
        for part in code.split("NamedKey::").skip(1) {
            let name: String = part.chars().take_while(char::is_ascii_alphanumeric).collect();
            assert!(tried.contains(&name), "{name}");
        }
    }

    fn said(words: &[&str]) -> String {
        keys(&words.iter().map(|word| (*word).to_owned()).collect::<Vec<_>>()).unwrap()
    }

    /// The lines that aren't of a key: the titles, and what stands between the two parts and at the end.
    fn titles(said: &str) -> Vec<&str> {
        said.lines().filter(|line| !line.is_empty() && !line.starts_with(' ')).collect()
    }

    /// So whoever reads the code finds a key where the list has it.
    #[test]
    fn the_code_tells_them_in_the_order_of_the_list() {
        assert!(SHORTCUTS.is_sorted_by_key(|(shortcut, _)| shortcut.group()));
        assert!(COMMANDS.is_sorted_by_key(|(command, _)| command.group()));
    }

    #[test]
    fn each_group_has_a_title_over_its_keys_and_those_after_control_b_have_the_same() {
        let all = said(&[]);
        let direct = ["Tabs", "Splits", "Get around", "Search and copy", "Edit the line", "The app"];
        let after = ["Tabs", "Sessions and windows", "Splits", "Get around"];
        let wanted: Vec<_> = direct.into_iter().chain([AFTER]).chain(after).chain([MORE]).collect();
        assert_eq!(titles(&all), wanted);
        let under = |title: &str, part: &str| {
            let from = part.split(&format!("{title}\n")).nth(1).unwrap();
            from.lines().take_while(|line| line.starts_with("    ")).map(str::to_owned).collect::<Vec<_>>()
        };
        let [app, then] = all.split(AFTER).collect::<Vec<_>>()[..] else { panic!("{all}") };
        let ends = |lines: &[String], what: &str| lines.iter().any(|line| line.ends_with(&format!("  {what}")));
        assert!(ends(&under("Splits", app), "a new split, below this one"));
        assert!(ends(&under("Get around", app), "a page up"), "as in the table of the doc");
        assert!(!ends(&under("Splits", app), "a page up"));
        assert!(ends(&under("Splits", then), "make this split a window of its own"));
        assert!(ends(&under("Sessions and windows", then), "name the session"));
        // In letters: the name of a key may be an arrow, which is more than one byte.
        let column = |line: &String| line.rfind("  ").map(|at| line[..at].chars().count());
        let columns: Vec<_> = under("Tabs", app).iter().chain(&under("The app", app)).map(column).collect();
        assert!(columns.windows(2).all(|two| two[0] == two[1]), "what the keys do starts in one column: {columns:?}");
    }

    /// Nobody calls them shells side by side, or knows that a line says letters.
    #[test]
    fn a_word_brings_what_answers_to_it_and_nothing_else() {
        for word in ["split", "pane", "tab", "window", "panel", "search", "copy", "font", "zoom"] {
            assert!(said(&[word]).lines().count() > 2, "{word}");
            assert!(!said(&[word]).contains(MORE), "{word}: that's for whoever reads all of it");
        }
        let split = said(&["split"]);
        assert_eq!(titles(&split), ["Splits", AFTER, "Splits"], "a group by its name, with all its keys");
        // Some of its keys need a modifier that only a Mac has here, so these are two that every system has.
        assert!(split.contains("to the split at that side") && split.contains("a window of its own"));
        assert!(!split.contains("tab"));
        assert_eq!(
            [said(&["pane"]), said(&["Splits"]), said(&["splits"])],
            [&split, &split, &split].map(String::clone)
        );
        assert!(!said(&["pane"]).contains("panel"), "a pane is no panel");
        let panel = said(&["panel"]);
        assert!(panel.contains("the panel, beside the terminal") && !panel.contains("a new split"));
        let font = said(&["font"]);
        assert_eq!(titles(&font), ["The app"], "a line by what it says");
        assert_eq!(font.lines().filter(|line| line.contains("letters")).count(), font.lines().count() - 1);
        assert!(said(&["zoom"]).contains("give all the room to this split"), "{}", said(&["zoom"]));
        let tab = said(&["tab"]);
        assert!(
            tab.contains("to the last tab") && tab.contains("hide the row of tabs"),
            "a group, and a line of another"
        );
        // Where quitting has a key in the list, its line has both words too.
        let next = said(&["next", "tab"]);
        assert!(next.contains("  to the next tab\n"), "{next}");
        assert!(!next.contains("to the last tab") && !next.contains("to the next split"), "all the words: {next}");
        assert_eq!(said(&["next tab"]), next, "also when they come as one");
        let copy = said(&["copy"]);
        assert!(copy.contains("paste") && copy.contains("look for something") && !copy.contains("a new tab"));
    }

    #[test]
    fn a_word_that_nothing_answers_to_gets_the_names_of_the_groups() {
        let why = keys(&["xyzzy".into()]).unwrap_err();
        assert!(Group::ALL.iter().all(|group| why.contains(group.title())), "{why}");
        assert!(keys(&["split".into(), "xyzzy".into()]).is_err(), "one of the words");
        for marks in ["?", "", " - "] {
            assert!(keys(&[marks.into()]).is_err(), "{marks:?} is no word, and not the same as no word at all");
        }
        assert!(keys(&[]).is_ok_and(|all| all.contains(MORE)));
    }

    /// A group with no key on this system has no title, and the part after Control B no heading over nothing.
    #[test]
    fn nothing_is_said_over_no_keys() {
        assert!(sections(&[(Shortcut::Emoji, "pick an emoji")], &[], &[]).is_empty());
        let copy = sections(&SHORTCUTS, &shortcuts(), &["paste".into()]);
        assert_eq!(write(&copy, &[], false).lines().count(), 2, "a title and a key");
        assert!(!write(&copy, &[], false).contains(AFTER));
    }

    /// The doc has the keys of both systems under the same titles, in the same order.
    #[test]
    fn the_table_of_the_doc_has_the_groups_of_the_list() {
        let doc = include_str!("../../docs/using.md");
        let table = doc.split("## Keys and mouse").nth(1).unwrap().split("With the mouse").next().unwrap();
        let bold = table.lines().filter_map(|line| line.strip_prefix("| **")?.split("**").next());
        let here = Group::ALL.into_iter().filter(|group| SHORTCUTS.iter().any(|(one, _)| one.group() == *group));
        assert_eq!(bold.collect::<Vec<_>>(), here.map(Group::title).collect::<Vec<_>>());
    }

    #[test]
    fn a_key_is_told_as_it_is_pressed() {
        let said = keys(&[]).unwrap();
        let line = |what: &str| {
            let line = said.lines().find(|line| line.ends_with(&format!("  {what}")));
            line.unwrap().split("  ").find(|part| !part.is_empty()).unwrap().to_owned()
        };
        let [copy, tab, next, settings, panel] = if MAC {
            [
                "Command C",
                "Command 1 to 8",
                "Shift Command ], Shift Command L, Control Tab",
                "Shift Command ,",
                "Command P",
            ]
        } else {
            [
                "Control Shift C, Control Insert",
                "Control Shift 1 to 8, Alt 1 to 8",
                "",
                "Control Shift ,",
                "Control Shift P",
            ]
        };
        assert_eq!(line("copy what is selected"), copy);
        assert_eq!(line("to that tab"), tab);
        assert!(next.is_empty() || line("to the next tab") == next, "{}", line("to the next tab"));
        assert_eq!(line("read the settings again"), settings);
        assert!(said.contains(&format!("    {panel} ")));
        assert_eq!(line("to that window"), "1 to 9");
        assert_eq!(line("to the last awake session that you were in"), "L");
        assert!(said.contains("s, w, Control L"), "{said}");
        assert_eq!(said.contains("pick an emoji"), MAC, "nothing here has no key");
    }
}
