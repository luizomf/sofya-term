//! The output of `sofya list-keys`. It asks the code that handles the keys about each possible one, so it can't be
//! wrong.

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

pub const SHORTCUTS: [(Shortcut, &str); 59] = [
    (Shortcut::Copy, "copy what is selected"),
    (Shortcut::CopyOutput, "copy what the last command printed"),
    (Shortcut::Paste, "paste"),
    (Shortcut::SelectAll, "select everything"),
    (Shortcut::Clear, "empty the screen, and forget what scrolled away"),
    (Shortcut::Search, "look for something"),
    (Shortcut::SearchSelected, "look for what is selected"),
    (Shortcut::Seek(Seek::Older), "to the match above"),
    (Shortcut::Seek(Seek::Newer), "to the match below"),
    (Shortcut::EndSearch, "close the search"),
    (Shortcut::Scroll(Scroll::Top), "to the beginning of what scrolled away"),
    (Shortcut::Scroll(Scroll::Bottom), "back to the end"),
    (Shortcut::Scroll(Scroll::PageUp), "a page up"),
    (Shortcut::Scroll(Scroll::PageDown), "a page down"),
    (Shortcut::Scroll(Scroll::PromptUp), "to where the command above began"),
    (Shortcut::Scroll(Scroll::PromptDown), "to where the command below began"),
    (Shortcut::Panel, "the panel, with every session and window"),
    (Shortcut::Pin, "the panel, beside the terminal"),
    (Shortcut::NextCall, "to the next window whose agent needs you, or answered"),
    (Shortcut::LastUsed, "back to the window used before; hold Control for a list of them, where Shift goes up"),
    (Shortcut::Walk(Way::Down), "to the next awake window, in the order of the panel"),
    (Shortcut::Walk(Way::Up), "to the one before"),
    (Shortcut::NotSeen, "mark the window as not seen, or as seen; in the panel, the one that is lit"),
    (Shortcut::OpenTab, "a new tab"),
    (Shortcut::Open, "a new window of the app"),
    (Shortcut::Reopen, "bring back the last tab that was closed"),
    (Shortcut::Close, "close the tab, whose shell goes on, or this shell of several in it"),
    (Shortcut::CloseTab, "close the tab with all its shells"),
    (Shortcut::CloseAll, "close the window of the app, with all its tabs"),
    (Shortcut::End, "end the shell of the tab, or the window that is lit in the panel"),
    (Shortcut::Quit, "quit; the next time the windows are back with their tabs"),
    (Shortcut::Tab(0), "to that tab"),
    (Shortcut::Tab(usize::MAX), "to the last tab"),
    (Shortcut::NextTab, "to the next tab"),
    (Shortcut::PreviousTab, "to the tab before"),
    (Shortcut::Split(Side::Right), "another shell, at the right of this one"),
    (Shortcut::Split(Side::Down), "another shell, below this one"),
    (Shortcut::Go(Side::Left), "to the shell at that side"),
    (Shortcut::NextShell, "to the next shell of this window"),
    (Shortcut::PreviousShell, "to the one before"),
    (Shortcut::Zoom, "give all the room to this shell, or back to the others"),
    (Shortcut::Stretch(Side::Left), "move the line beside this shell to that side"),
    (Shortcut::Even, "give all the shells of this window the same room"),
    (Shortcut::Row, "hide the row of tabs, or show it"),
    (Shortcut::Status, "hide the status line, with the windows of the session, or show it"),
    (Shortcut::Bar, "show the title bar, or hide it"),
    (Shortcut::FullScreen, "full screen, and back"),
    (Shortcut::Minimize, "minimize the window"),
    (Shortcut::Bigger, "larger letters"),
    (Shortcut::Smaller, "smaller letters"),
    (Shortcut::OwnSize, "letters of the size in the settings"),
    (Shortcut::Settings, "open the settings, or the page about them while there are none"),
    (Shortcut::Reload, "read the settings again"),
    (Shortcut::Emoji, "pick an emoji"),
    (Shortcut::Type("\x01"), "to the beginning of the line"),
    (Shortcut::Type("\x05"), "to the end of the line"),
    (Shortcut::Type("\x1bb"), "a word back"),
    (Shortcut::Type("\x1bf"), "a word on"),
    (Shortcut::Type("\x15"), "delete to the beginning of the line"),
];

pub const COMMANDS: [(Command, &str); 21] = [
    (Command::Open, "open a window in this session"),
    (Command::Go(1), "to that window"),
    (Command::Next, "to the next window"),
    (Command::Previous, "to the window before"),
    (Command::Last, "to the last awake window that you were in"),
    (Command::LastSession, "to the last awake session that you were in"),
    (Command::Leave, "leave the session"),
    (Command::Split(Side::Right), "another shell, at the right of this one"),
    (Command::Split(Side::Down), "another shell, below this one"),
    (Command::BreakOff, "make this shell a window of its own"),
    (Command::Toward(Side::Left), "to the shell at that side"),
    (Command::NextShell, "to the next shell of this window"),
    (Command::Zoom, "give all the room to this shell, or back to the others"),
    (Command::MoveLeft, "move the window to the left"),
    (Command::MoveRight, "move the window to the right"),
    (Command::NameWindow, "name the window"),
    (Command::NameSession, "name the session"),
    (Command::Panel, "the panel, with every session and window"),
    (Command::Sleep, "put the window to sleep"),
    (Command::End, "end the window for good"),
    (Command::CloseTab, "close the tab with all its shells"),
];

pub fn keys() -> String {
    let shortcuts = shortcuts();
    let lines = SHORTCUTS.iter().map(|(shortcut, what)| (of(&shortcuts, *shortcut), *what));
    let commands = commands();
    let after = COMMANDS.iter().map(|(command, what)| (of(&commands, *command), *what));
    format!(
        "{}\nControl B, and then (twice, one is for the program there):\n\n{}\nThe search, the panel and the mouse have more: docs/using.md, where Sofya's code is.\n",
        table(lines),
        table(after)
    )
}

fn of<T: Copy + PartialEq + Several>(all: &[(String, T)], wanted: T) -> String {
    let its = all.iter().filter(|(_, found)| *found == wanted);
    let its: Vec<_> =
        its.map(|(key, _)| wanted.told().map_or_else(|| key.clone(), |with| with.replace("{}", key))).collect();
    its.join(", ")
}

/// Shortcuts that differ only by a number or a side share a line.
trait Several {
    /// What to say of all of them, if this is the first. `{}` is for its key.
    fn told(self) -> Option<String>;
}

impl Several for Shortcut {
    fn told(self) -> Option<String> {
        match self {
            Self::Tab(0) => Some(format!("{{}} to {TABS}")),
            Self::Go(Side::Left) | Self::Stretch(Side::Left) => Some("{} or another arrow".into()),
            _ => None,
        }
    }
}

impl Several for Command {
    fn told(self) -> Option<String> {
        match self {
            Self::Go(1) => Some(format!("{{}} to {WINDOWS}")),
            Self::Toward(Side::Left) => Some("an arrow".into()),
            _ => None,
        }
    }
}

/// Leaves out what has no key on this system.
fn table<'a>(lines: impl Iterator<Item = (String, &'a str)>) -> String {
    let lines: Vec<_> = lines.filter(|(keys, _)| !keys.is_empty()).collect();
    let width = lines.iter().map(|(keys, _)| keys.chars().count()).max().unwrap_or(0);
    let lines: Vec<_> = lines.into_iter().map(|(keys, what)| format!("    {keys:width$}  {what}\n")).collect();
    lines.concat()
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

    #[test]
    fn a_key_is_told_as_it_is_pressed() {
        let said = keys();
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
