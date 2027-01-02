//! Turns a key into a shortcut of the window, or into a request for the server.

use sofya_panes::Side as Toward;
use sofya_wire::{Action, Key, Request, Scroll, Seek};
use winit::{
    event::{ElementState, KeyEvent, Modifiers},
    keyboard::{Key as Logical, KeyCode, ModifiersKeyState, ModifiersState, NamedKey, PhysicalKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
};

use crate::{calls::Hand, walk::Way};

pub const MAC: bool = cfg!(target_os = "macos");

/// What the panel shows for the keys that open a pane in a new tab, search, and pin the panel.
pub const HINTS: [&str; 3] =
    if MAC { ["⌘⏎", "⌘P", "⇧⌘S"] } else { ["Ctrl+Shift+Enter", "Ctrl+Shift+P", "Ctrl+Shift+Alt+S"] };

/// The same for those that end the chosen pane, and undo that.
pub const ENDS: &str = if MAC { "⇧⌘W" } else { "Ctrl+Shift+Alt+W" };
pub const UNDOES: &str = if MAC { "⌘Z" } else { "Ctrl+Shift+Z" };

/// The same for the one that marks it as not seen.
pub const MARKS: &str = if MAC { "⇧⌘U" } else { "Ctrl+Shift+Alt+U" };

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Copy,
    CopyOutput,
    Paste,
    SelectAll,
    Clear,
    Scroll(Scroll),
    Search,
    SearchSelected,
    Seek(Seek),
    EndSearch,
    Bigger,
    Smaller,
    OwnSize,
    /// Opens the file with the settings.
    Settings,
    /// Reads that again.
    Reload,
    FullScreen,
    Bar,
    Row,
    /// Shows or hides the status line.
    Status,
    Panel,
    /// Opens the panel pinned, or pins the open one, or closes a pinned one.
    Pin,
    /// Goes to the next pane whose agent needs its user, or has answered.
    NextCall,
    /// Marks the pane as not seen, or as seen.
    NotSeen,
    Emoji,
    Minimize,
    Open,
    OpenTab,
    /// Opens another shell at this side.
    Split(Toward),
    /// Goes to the shell at this side.
    Go(Toward),
    /// Goes to the next shell of this window, or to the one before.
    NextShell,
    PreviousShell,
    /// Gives all the room to one of several shells, or back to the others.
    Zoom,
    /// Moves the line beside this shell, or above or below it, to this side.
    Stretch(Toward),
    /// Gives all the shells of this window the same room.
    Even,
    /// Counted from 0. One that doesn't exist means the last.
    Tab(usize),
    NextTab,
    PreviousTab,
    /// Goes to the next pane that is awake, in the order of the panel.
    Walk(Way),
    /// Goes back to the pane that was used before, and from there back again. Only a menu asks for it in this way: see
    /// `recalls` for the key.
    LastUsed,
    /// Reopens the last tab or window that was closed.
    Reopen,
    /// Closes one of several shells, or the tab if there's no other, and with the last tab the window.
    Close,
    /// Closes the tab with all its shells.
    CloseTab,
    /// Closes the window with all its tabs, as its red button does.
    CloseAll,
    /// Ends the shell of the tab, which closes with it.
    End,
    /// Quits the app, whose windows come back the next time. On a Mac this is in the menu, and never comes by here.
    Quit,
    /// Types this, as other terminals on a Mac do for this key.
    Type(&'static str),
}

impl Shortcut {
    /// What it is while a shell is alone in its window. Those for several are none then, and the key is its program's.
    pub const fn with_one_shell(self) -> Option<Self> {
        match self {
            Self::Even => Some(Self::Bigger),
            _ if self.needs_several() => None,
            _ => Some(self),
        }
    }

    /// Whether it does something only where several shells share a window.
    pub const fn needs_several(self) -> bool {
        matches!(self, Self::Go(_) | Self::NextShell | Self::PreviousShell | Self::Zoom | Self::Stretch(_) | Self::Even)
    }
}

pub fn shortcut(event: &KeyEvent, modifiers: ModifiersState) -> Option<Shortcut> {
    let key = event.key_without_modifiers();
    find(&key, modifiers)
}

/// Whether this goes back to the pane that was used before, with Control and the key above Tab, or the other way with
/// Shift. What is on that key depends on the keyboard, so only its place counts.
///
/// winit says the same of two keys of a European keyboard of Apple: the one above Tab, and the one beside the left Shift,
/// which has on it what an American one has above Tab.
pub fn recalls(key: PhysicalKey, modifiers: ModifiersState) -> Option<Way> {
    const CONTROL: ModifiersState = ModifiersState::CONTROL;
    const BOTH: ModifiersState = CONTROL.union(ModifiersState::SHIFT);
    match modifiers {
        CONTROL if key == KeyCode::Backquote => Some(Way::Down),
        BOTH if key == KeyCode::Backquote => Some(Way::Up),
        _ => None,
    }
}

/// `key` is the key without its modifiers.
pub fn find(key: &Logical, modifiers: ModifiersState) -> Option<Shortcut> {
    if MAC { find_shortcut(key, modifiers) } else { find_elsewhere(key, modifiers) }
}

/// Whether a key that is held repeats this. If not, no program gets it either. Not if it would end one shell after
/// another, close all windows, open and close the panel, skip a pane that calls, rush through all that are awake, put a
/// mark and take it off, have all the lines move up and down, or open the settings many times. `Close` is not here,
/// since `window.rs` knows when another one would go: among several shells, or after the press that closed one.
pub const fn may_repeat(shortcut: Shortcut) -> bool {
    !matches!(
        shortcut,
        Shortcut::End
            | Shortcut::CloseTab
            | Shortcut::CloseAll
            | Shortcut::Quit
            | Shortcut::Panel
            | Shortcut::Pin
            | Shortcut::NextCall
            | Shortcut::Walk(_)
            | Shortcut::NotSeen
            | Shortcut::Status
            | Shortcut::CopyOutput
            | Shortcut::Split(_)
            | Shortcut::Zoom
            | Shortcut::Settings
    )
}

/// What a letter with Command does when there's no window.
pub fn without_window(letter: &str, shift: bool) -> Option<Shortcut> {
    let modifiers = if shift { ModifiersState::SUPER | ModifiersState::SHIFT } else { ModifiersState::SUPER };
    let shortcut = find_shortcut(&Logical::Character(letter.into()), modifiers);
    shortcut.filter(|shortcut| needs_no_window(*shortcut))
}

/// Whether it does something while there's no window.
pub const fn needs_no_window(shortcut: Shortcut) -> bool {
    matches!(shortcut, Shortcut::Open | Shortcut::OpenTab | Shortcut::Reopen | Shortcut::Settings)
}

fn find_shortcut(key: &Logical, modifiers: ModifiersState) -> Option<Shortcut> {
    let (command, option) = (modifiers.super_key(), modifiers.alt_key());
    let more = modifiers.control_key() || modifiers.shift_key();
    Some(match key.as_ref() {
        Logical::Character("f") if command && modifiers.control_key() => Shortcut::FullScreen,
        Logical::Named(NamedKey::Space) if command && modifiers.control_key() => Shortcut::Emoji,
        Logical::Character("=") if modifiers == ModifiersState::SUPER | ModifiersState::CONTROL => Shortcut::Even,
        Logical::Character("=" | "+") if command => Shortcut::Bigger,
        Logical::Character("d") if modifiers == ModifiersState::SUPER => Shortcut::Split(Toward::Right),
        Logical::Character("d") if modifiers == ModifiersState::SUPER | ModifiersState::SHIFT => {
            Shortcut::Split(Toward::Down)
        }
        // T as in toolbar, which other apps hide with it. What shows or hides a part of the window has these two: B as
        // in the bar of tabs, and the status line further down.
        Logical::Character("t") if modifiers == ModifiersState::SUPER | ModifiersState::ALT => Shortcut::Bar,
        Logical::Character("b") if modifiers == ModifiersState::SUPER | ModifiersState::ALT => Shortcut::Row,
        Logical::Character("t") if command && modifiers.shift_key() => Shortcut::Reopen,
        // S as in sidebar.
        Logical::Character("s" | "p") if modifiers == ModifiersState::SUPER | ModifiersState::SHIFT => Shortcut::Pin,
        Logical::Character("c") if modifiers == ModifiersState::SUPER | ModifiersState::SHIFT => Shortcut::CopyOutput,
        // U as in unread, as in Apple's Mail.
        Logical::Character("u") if modifiers == ModifiersState::SUPER | ModifiersState::SHIFT => Shortcut::NotSeen,
        Logical::Character("," | "<") if command && modifiers.shift_key() => Shortcut::Reload,
        Logical::Character("f") if command && modifiers.shift_key() => Shortcut::EndSearch,
        Logical::Character("g") if command && modifiers.shift_key() => Shortcut::Seek(Seek::Newer),
        Logical::Named(NamedKey::Enter) if modifiers == ModifiersState::SUPER | ModifiersState::SHIFT => Shortcut::Zoom,
        // Only with these modifiers, since it can't be undone.
        Logical::Character("w") if modifiers == ModifiersState::SUPER | ModifiersState::SHIFT => Shortcut::End,
        Logical::Character("w") if modifiers == ModifiersState::SUPER | ModifiersState::ALT => Shortcut::CloseAll,
        Logical::Character("w") if modifiers == ModifiersState::SUPER | ModifiersState::CONTROL => Shortcut::CloseTab,
        // The Finder and Safari have it without Option, which is how an editor comments a line.
        Logical::Character("/") if modifiers == ModifiersState::SUPER | ModifiersState::ALT => Shortcut::Status,
        // H and L as in vim: left and right.
        Logical::Character("[" | "{" | "h") if command && modifiers.shift_key() => Shortcut::PreviousTab,
        Logical::Character("]" | "}" | "l") if command && modifiers.shift_key() => Shortcut::NextTab,
        Logical::Character("[") if modifiers == ModifiersState::SUPER => Shortcut::PreviousShell,
        Logical::Character("]") if modifiers == ModifiersState::SUPER => Shortcut::NextShell,
        // And J and K: down and up in the panel.
        Logical::Character("j") if modifiers == ModifiersState::SUPER | ModifiersState::SHIFT => {
            Shortcut::Walk(Way::Down)
        }
        Logical::Character("k") if modifiers == ModifiersState::SUPER | ModifiersState::SHIFT => {
            Shortcut::Walk(Way::Up)
        }
        Logical::Named(NamedKey::Tab) if modifiers == ModifiersState::CONTROL => Shortcut::NextTab,
        Logical::Named(NamedKey::Tab) if modifiers == ModifiersState::CONTROL | ModifiersState::SHIFT => {
            Shortcut::PreviousTab
        }
        Logical::Named(arrow) if modifiers == ModifiersState::SUPER | ModifiersState::ALT => {
            Shortcut::Go(toward(arrow)?)
        }
        Logical::Named(arrow) if modifiers == ModifiersState::SUPER | ModifiersState::CONTROL => {
            Shortcut::Stretch(toward(arrow)?)
        }
        _ if more || command == option => return None,
        Logical::Named(NamedKey::ArrowLeft) => Shortcut::Type(if command { "\x01" } else { "\x1bb" }),
        Logical::Named(NamedKey::ArrowRight) => Shortcut::Type(if command { "\x05" } else { "\x1bf" }),
        _ if option => return None,
        Logical::Named(NamedKey::Backspace) => Shortcut::Type("\x15"),
        Logical::Named(NamedKey::Enter) => Shortcut::FullScreen,
        Logical::Named(NamedKey::Home) => Shortcut::Scroll(Scroll::Top),
        Logical::Named(NamedKey::End) => Shortcut::Scroll(Scroll::Bottom),
        Logical::Named(NamedKey::ArrowUp) => Shortcut::Scroll(Scroll::PromptUp),
        Logical::Named(NamedKey::ArrowDown) => Shortcut::Scroll(Scroll::PromptDown),
        Logical::Named(NamedKey::PageUp) => Shortcut::Scroll(Scroll::PageUp),
        Logical::Named(NamedKey::PageDown) => Shortcut::Scroll(Scroll::PageDown),
        Logical::Character("a") => Shortcut::SelectAll,
        Logical::Character("k") => Shortcut::Clear,
        Logical::Character("f") => Shortcut::Search,
        Logical::Character("e") => Shortcut::SearchSelected,
        Logical::Character("g") => Shortcut::Seek(Seek::Older),
        Logical::Character("c") => Shortcut::Copy,
        Logical::Character("v") => Shortcut::Paste,
        Logical::Character("-") => Shortcut::Smaller,
        Logical::Character("0") => Shortcut::OwnSize,
        Logical::Character(",") => Shortcut::Settings,
        Logical::Character("m") => Shortcut::Minimize,
        Logical::Character("n") => Shortcut::Open,
        Logical::Character("t") => Shortcut::OpenTab,
        Logical::Character("p") => Shortcut::Panel,
        // J as in jump.
        Logical::Character("j") => Shortcut::NextCall,
        Logical::Character("9") => Shortcut::Tab(usize::MAX),
        Logical::Character(key) if matches!(key.as_bytes(), [b'1'..=b'8']) => {
            Shortcut::Tab(usize::from(key.as_bytes()[0] - b'1'))
        }
        Logical::Character("w") => Shortcut::Close,
        _ => return None,
    })
}

/// The side of an arrow.
pub const fn toward(key: NamedKey) -> Option<Toward> {
    Some(match key {
        NamedKey::ArrowLeft => Toward::Left,
        NamedKey::ArrowRight => Toward::Right,
        NamedKey::ArrowUp => Toward::Up,
        NamedKey::ArrowDown => Toward::Down,
        _ => return None,
    })
}

/// The modifiers that would be down on a Mac.
pub fn as_on_a_mac(modifiers: ModifiersState) -> ModifiersState {
    if MAC { modifiers } else { with_command(modifiers) }
}

/// Control and Shift together stand for Command on other systems, and with Alt for Shift and Command.
fn with_command(modifiers: ModifiersState) -> ModifiersState {
    if !modifiers.contains(ModifiersState::CONTROL.union(ModifiersState::SHIFT)) {
        return modifiers;
    }
    let shift = if modifiers.alt_key() { ModifiersState::SHIFT } else { ModifiersState::empty() };
    ModifiersState::SUPER | shift
}

/// Whether the mouse points at links with these down.
pub fn points(modifiers: ModifiersState) -> bool {
    if MAC { modifiers.super_key() } else { modifiers.control_key() }
}

/// The shortcuts of a Mac with other modifiers: see `with_command`. Also those that Ghostty has on other systems.
fn find_elsewhere(key: &Logical, modifiers: ModifiersState) -> Option<Shortcut> {
    const NONE: ModifiersState = ModifiersState::empty();
    const ALT: ModifiersState = ModifiersState::ALT;
    const CONTROL: ModifiersState = ModifiersState::CONTROL;
    const SHIFT: ModifiersState = ModifiersState::SHIFT;
    const BOTH: ModifiersState = CONTROL.union(SHIFT);
    Some(match (key.as_ref(), modifiers) {
        (Logical::Named(NamedKey::Tab), CONTROL) | (Logical::Named(NamedKey::ArrowRight), BOTH) => Shortcut::NextTab,
        (Logical::Named(NamedKey::Tab | NamedKey::ArrowLeft), BOTH) => Shortcut::PreviousTab,
        (Logical::Named(NamedKey::F11), NONE) | (Logical::Named(NamedKey::Enter), CONTROL) => Shortcut::FullScreen,
        // Control, Shift and Alt with its letter bring back a tab.
        (Logical::Named(NamedKey::F11), BOTH) => Shortcut::Bar,
        (Logical::Named(arrow), modifiers) if modifiers == CONTROL | ALT => Shortcut::Go(toward(arrow)?),
        (Logical::Named(arrow), modifiers) if modifiers == BOTH | ModifiersState::SUPER => {
            Shortcut::Stretch(toward(arrow)?)
        }
        (Logical::Character("=" | "+"), modifiers) if modifiers == BOTH | ModifiersState::SUPER => Shortcut::Even,
        (Logical::Character("["), modifiers) if modifiers == CONTROL | ModifiersState::SUPER => Shortcut::PreviousShell,
        (Logical::Character("]"), modifiers) if modifiers == CONTROL | ModifiersState::SUPER => Shortcut::NextShell,
        (Logical::Named(NamedKey::Insert), CONTROL) => Shortcut::Copy,
        (Logical::Named(NamedKey::Insert), SHIFT) => Shortcut::Paste,
        (Logical::Named(NamedKey::PageUp), SHIFT) => Shortcut::Scroll(Scroll::PageUp),
        (Logical::Named(NamedKey::PageDown), SHIFT) => Shortcut::Scroll(Scroll::PageDown),
        (Logical::Named(NamedKey::Home), SHIFT) => Shortcut::Scroll(Scroll::Top),
        (Logical::Named(NamedKey::End), SHIFT) => Shortcut::Scroll(Scroll::Bottom),
        (Logical::Named(NamedKey::PageUp), BOTH) => Shortcut::Scroll(Scroll::PromptUp),
        (Logical::Named(NamedKey::PageDown), BOTH) => Shortcut::Scroll(Scroll::PromptDown),
        (Logical::Character("=" | "+"), CONTROL | BOTH) => Shortcut::Bigger,
        (Logical::Character("-"), CONTROL) => Shortcut::Smaller,
        (Logical::Character("0"), CONTROL) => Shortcut::OwnSize,
        (Logical::Character(","), CONTROL) => Shortcut::Settings,
        (Logical::Character("," | "<"), BOTH) => Shortcut::Reload,
        (Logical::Character("q"), BOTH) => Shortcut::Quit,
        (Logical::Character("/" | "?"), BOTH) => Shortcut::Status,
        // A Mac has Option for this, which `with_command` gives to no key here.
        (Logical::Character("b"), modifiers) if modifiers == BOTH | ALT => Shortcut::Row,
        (Logical::Character(digit), ALT) if matches!(digit.as_bytes(), [b'1'..=b'9']) => {
            return find_shortcut(key, ModifiersState::SUPER);
        }
        _ if modifiers.contains(BOTH) => return find_shortcut(key, with_command(modifiers)),
        _ => return None,
    })
}

/// Which Option key is down, on a Mac: the left one is Alt, and the right one types other characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

impl Side {
    /// If both are down the left one counts, as in winit.
    pub fn of(modifiers: Modifiers) -> Self {
        // On other systems the key that types other characters isn't an Alt.
        if !MAC || modifiers.lalt_state() == ModifiersKeyState::Pressed { Self::Left } else { Self::Right }
    }
}

pub fn translate(event: &KeyEvent, modifiers: ModifiersState, option: Side) -> Request {
    let action = match (event.state, event.repeat) {
        (ElementState::Released, _) => Action::Release,
        (ElementState::Pressed, true) => Action::Repeat,
        (ElementState::Pressed, false) => Action::Press,
    };
    let logical = event.key_without_modifiers();
    let mut key = describe(event.physical_key, &logical, event.text.as_deref(), modifiers, option, action);
    let command = [KeyCode::SuperLeft, KeyCode::SuperRight].map(PhysicalKey::Code);
    if is_down(event.physical_key, command, modifiers.super_key(), action) {
        // As on a Mac: with Command, Shift makes no capitals.
        if !modifiers.alt_key() {
            key.text = key.text.and(key.plain).map(String::from);
        }
        Request::Command(key)
    } else {
        Request::Key(key)
    }
}

/// Whether it's an Enter that sends something. With a modifier, agents take it for a line break.
fn is_enter(request: &Request) -> bool {
    let Request::Key(key) = request else { return false };
    let is_plain = !(key.shift || key.ctrl || key.alt);
    is_plain && key.action == Action::Press && ["Enter", "NumpadEnter"].contains(&key.code.as_str())
}

/// None for what no program reads as typed, such as the release of a key.
pub fn hand(request: &Request) -> Option<Hand> {
    let key = match request {
        _ if is_enter(request) => return Some(Hand::Enter),
        Request::Key(key) if key.action == Action::Press => key,
        Request::Text(_) | Request::Paste(_) | Request::PasteAnyway(_) => return Some(Hand::Other),
        _ => return None,
    };
    let is_escape = key.code == "Escape" && !(key.shift || key.ctrl || key.alt);
    Some(if is_escape || key.ctrl && key.plain == Some('c') { Hand::Stop } else { Hand::Other })
}

/// Whether a modifier is down, which has these two keys. winit tells of the key first, and updates the modifiers later.
fn is_down(physical: PhysicalKey, keys: [PhysicalKey; 2], before: bool, action: Action) -> bool {
    if keys.contains(&physical) { action != Action::Release } else { before }
}

fn describe(
    physical: PhysicalKey,
    logical: &Logical,
    text: Option<&str>,
    modifiers: ModifiersState,
    option: Side,
    action: Action,
) -> Key {
    let plain = match logical {
        Logical::Character(text) => text.chars().next(),
        Logical::Named(NamedKey::Space) => Some(' '),
        _ => None,
    };
    let is_down = |modifier: ModifiersState, left: KeyCode, right: KeyCode| {
        is_down(physical, [left, right].map(PhysicalKey::Code), modifiers.contains(modifier), action)
    };
    let typed = text.filter(|text| !text.is_empty() && !text.chars().any(char::is_control)).map(ToOwned::to_owned);
    // Option has done its work when it chose the character, such as a π, or the [ of a German keyboard. On other
    // systems Alt chooses nothing.
    let spent = typed.as_deref().is_some_and(|text| option == Side::Right || MAC && !text.is_ascii());
    // The character before Control made it a control code.
    let text = typed.or_else(|| plain.filter(|_| modifiers.control_key()).map(String::from));
    Key {
        code: match physical {
            // winit names keys after the W3C values.
            PhysicalKey::Code(code) => format!("{code:?}"),
            PhysicalKey::Unidentified(_) => String::new(),
        },
        action,
        shift: is_down(ModifiersState::SHIFT, KeyCode::ShiftLeft, KeyCode::ShiftRight),
        ctrl: is_down(ModifiersState::CONTROL, KeyCode::ControlLeft, KeyCode::ControlRight),
        alt: is_down(ModifiersState::ALT, KeyCode::AltLeft, KeyCode::AltRight) && !spent,
        plain,
        text,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_hand_gave_says_whether_a_program_got_something_or_stops() {
        let key = |code: &str, plain: Option<char>, ctrl, action| {
            let text = plain.map(String::from);
            Request::Key(Key { code: code.into(), action, shift: false, ctrl, alt: false, plain, text })
        };
        let press = |code: &str, plain, ctrl| hand(&key(code, plain, ctrl, Action::Press));
        assert_eq!(press("Enter", None, false), Some(Hand::Enter));
        assert_eq!(press("NumpadEnter", None, false), Some(Hand::Enter));
        assert_eq!(press("Enter", None, true), Some(Hand::Other), "a line break for an agent");
        assert_eq!(press("Escape", None, false), Some(Hand::Stop));
        assert_eq!(press("KeyC", Some('c'), true), Some(Hand::Stop));
        assert_eq!(press("KeyC", Some('c'), false), Some(Hand::Other));
        assert_eq!(press("Digit1", Some('1'), false), Some(Hand::Other), "the number of a choice");
        assert_eq!(hand(&Request::Text("é".into())), Some(Hand::Other));
        assert_eq!(hand(&key("Escape", None, false, Action::Release)), None);
        assert_eq!(hand(&key("Enter", None, false, Action::Release)), None);
        assert_eq!(hand(&Request::Focus(true)), None);
    }

    fn letter(plain: &str, code: KeyCode, text: &str, modifiers: ModifiersState) -> Key {
        beside(Side::Left, plain, code, text, modifiers)
    }

    fn beside(option: Side, plain: &str, code: KeyCode, text: &str, modifiers: ModifiersState) -> Key {
        let logical = Logical::Character(plain.into());
        describe(PhysicalKey::Code(code), &logical, Some(text), modifiers, option, Action::Press)
    }

    #[test]
    fn a_key_goes_by_its_w3c_name_with_what_it_typed() {
        let key = letter("a", KeyCode::KeyA, "A", ModifiersState::SHIFT);
        assert_eq!((key.code.as_str(), key.plain, key.text.as_deref()), ("KeyA", Some('a'), Some("A")));
        assert!(key.shift && !key.ctrl && !key.alt);

        let tab = Logical::Named(NamedKey::Tab);
        let key =
            describe(PhysicalKey::Code(KeyCode::Tab), &tab, None, ModifiersState::SHIFT, Side::Left, Action::Press);
        assert_eq!((key.code.as_str(), key.plain, key.text), ("Tab", None, None));
    }

    #[test]
    fn control_codes_become_the_letter_again() {
        let key = letter("c", KeyCode::KeyC, "\u{3}", ModifiersState::CONTROL);
        assert_eq!(key.text.as_deref(), Some("c"));
    }

    #[test]
    fn a_space_is_a_character_too() {
        let space = |text, modifiers| {
            let logical = Logical::Named(NamedKey::Space);
            describe(PhysicalKey::Code(KeyCode::Space), &logical, text, modifiers, Side::Left, Action::Press)
        };
        let key = space(Some("\0"), ModifiersState::CONTROL);
        assert_eq!((key.plain, key.text.as_deref(), key.ctrl), (Some(' '), Some(" "), true));
        assert_eq!(space(Some(" "), ModifiersState::empty()).text.as_deref(), Some(" "));
    }

    /// winit still says that it's up as it goes down, and the reverse.
    #[test]
    fn a_modifier_is_down_from_its_own_press_to_its_own_release() {
        let shift = |action, modifiers| {
            let logical = Logical::Named(NamedKey::Shift);
            let key = PhysicalKey::Code(KeyCode::ShiftRight);
            describe(key, &logical, None, modifiers, Side::Left, action)
        };
        assert!(shift(Action::Press, ModifiersState::empty()).shift);
        let up = shift(Action::Release, ModifiersState::SHIFT | ModifiersState::CONTROL);
        assert_eq!((up.shift, up.ctrl), (false, true));
    }

    #[test]
    fn option_is_alt_unless_it_typed_a_symbol() {
        assert!(letter("b", KeyCode::KeyB, "b", ModifiersState::ALT).alt);
        assert_eq!(letter("p", KeyCode::KeyP, "π", ModifiersState::ALT).alt, !MAC, "a keyboard that has it, elsewhere");
    }

    /// A German keyboard has [ on the 5, with Option.
    #[test]
    fn the_right_option_types_and_the_left_is_alt_whatever_the_key_has() {
        let (option, shift) = (ModifiersState::ALT, ModifiersState::SHIFT);
        let typed = beside(Side::Right, "5", KeyCode::Digit5, "[", option);
        assert_eq!((typed.text.as_deref(), typed.alt), (Some("["), false));
        assert!(!beside(Side::Right, "7", KeyCode::Digit7, "\\", option | shift).alt);
        assert!(beside(Side::Left, "5", KeyCode::Digit5, "5", option).alt);
        assert!(beside(Side::Left, "2", KeyCode::Digit2, "@", option | shift).alt, "Alt and an @");
        let control = beside(Side::Right, "c", KeyCode::KeyC, "\u{3}", option | ModifiersState::CONTROL);
        assert!(control.alt, "it typed nothing");
        let arrow = Logical::Named(NamedKey::ArrowUp);
        let code = PhysicalKey::Code(KeyCode::ArrowUp);
        assert!(describe(code, &arrow, None, option, Side::Right, Action::Press).alt);
    }

    /// On a key of its own, or made with Option.
    #[test]
    fn a_letter_with_a_cedilla_is_typed_as_it_is_in_each_repeat() {
        for (plain, code, modifiers) in
            [("ç", KeyCode::Semicolon, ModifiersState::empty()), ("c", KeyCode::KeyC, ModifiersState::ALT)]
        {
            for action in [Action::Press, Action::Repeat] {
                let logical = Logical::Character(plain.into());
                let key = describe(PhysicalKey::Code(code), &logical, Some("ç"), modifiers, Side::Right, action);
                assert_eq!((key.text.as_deref(), key.alt, key.action), (Some("ç"), false, action));
            }
        }
    }

    #[test]
    fn command_goes_from_its_own_press_to_its_own_release() {
        let command = [KeyCode::SuperLeft, KeyCode::SuperRight].map(PhysicalKey::Code);
        let is_down = |code, before, action| is_down(PhysicalKey::Code(code), command, before, action);
        assert!(is_down(KeyCode::SuperRight, false, Action::Press) && is_down(KeyCode::KeyS, true, Action::Press));
        assert!(!is_down(KeyCode::SuperLeft, true, Action::Release) && !is_down(KeyCode::KeyS, false, Action::Press));
    }

    #[test]
    fn shortcuts_are_the_ones_of_a_mac() {
        let find = |key: &str, modifiers| find_shortcut(&Logical::Character(key.into()), modifiers);
        let command = ModifiersState::SUPER;
        assert_eq!(find("c", command), Some(Shortcut::Copy));
        assert_eq!(find("c", command | ModifiersState::SHIFT), Some(Shortcut::CopyOutput));
        assert_eq!(find("u", command | ModifiersState::SHIFT), Some(Shortcut::NotSeen));
        assert_eq!(find("c", ModifiersState::CONTROL), None, "which interrupts");
        assert_eq!(find("c", ModifiersState::ALT), None);
        assert_eq!(find("=", command | ModifiersState::SHIFT), Some(Shortcut::Bigger), "typed as a +");
        assert_eq!(find("f", command | ModifiersState::CONTROL), Some(Shortcut::FullScreen));
        assert_eq!(find("t", command | ModifiersState::ALT), Some(Shortcut::Bar));
        assert_eq!(find("d", command | ModifiersState::SHIFT), Some(Shortcut::Split(Toward::Down)));
        assert_eq!(find("d", command), Some(Shortcut::Split(Toward::Right)));
        assert_eq!(find("d", ModifiersState::CONTROL), None, "which ends a shell");
        assert_eq!(find("/", command | ModifiersState::ALT), Some(Shortcut::Status));
        assert_eq!(find("b", command | ModifiersState::ALT), Some(Shortcut::Row), "the three that show or hide a part");
        assert_eq!(find("b", command | ModifiersState::SHIFT), None, "where it was before, which is free again");
        for more in [ModifiersState::SHIFT, ModifiersState::CONTROL] {
            assert_eq!(find("b", command | ModifiersState::ALT | more), None, "only these two: {more:?}");
        }
        assert_eq!(find("/", command), None, "a program may want it");
        assert_eq!(find(",", command), Some(Shortcut::Settings));
        assert!(!may_repeat(Shortcut::Settings), "a key that is held opens them once");
        assert_eq!(find(",", command | ModifiersState::SHIFT), Some(Shortcut::Reload));
        let space = |modifiers| find_shortcut(&Logical::Named(NamedKey::Space), modifiers);
        assert_eq!(space(command | ModifiersState::CONTROL), Some(Shortcut::Emoji));
        assert_eq!(space(ModifiersState::CONTROL), None, "which programs know");
        assert_eq!(find("t", command | ModifiersState::SHIFT), Some(Shortcut::Reopen));
        assert_eq!(find("t", command), Some(Shortcut::OpenTab));
        let left = |modifiers| find_shortcut(&Logical::Named(NamedKey::ArrowLeft), modifiers);
        assert_eq!(left(ModifiersState::ALT), Some(Shortcut::Type("\x1bb")), "a word back");
        assert_eq!(left(command | ModifiersState::ALT), Some(Shortcut::Go(Toward::Left)));
        assert_eq!(left(command), Some(Shortcut::Type("\x01")), "to the start of the line");
        assert_eq!(left(ModifiersState::empty()), None);
        assert_eq!((find("a", command), find("k", command)), (Some(Shortcut::SelectAll), Some(Shortcut::Clear)));
        assert_eq!(find("k", ModifiersState::CONTROL), None, "which shells know");
        assert_eq!((find("f", command), find("e", command)), (Some(Shortcut::Search), Some(Shortcut::SearchSelected)));
        assert_eq!(find("f", command | ModifiersState::SHIFT), Some(Shortcut::EndSearch));
        assert_eq!(find("g", command), Some(Shortcut::Seek(Seek::Older)));
        assert_eq!(find("g", command | ModifiersState::SHIFT), Some(Shortcut::Seek(Seek::Newer)));
        assert_eq!(find("f", ModifiersState::CONTROL), None);
        let page = |modifiers| find_shortcut(&Logical::Named(NamedKey::PageUp), modifiers);
        assert_eq!(page(command), Some(Shortcut::Scroll(Scroll::PageUp)));
        let up = |modifiers| find_shortcut(&Logical::Named(NamedKey::ArrowUp), modifiers);
        assert_eq!(up(command), Some(Shortcut::Scroll(Scroll::PromptUp)));
        assert_eq!((up(ModifiersState::empty()), up(ModifiersState::ALT)), (None, None), "the shell's");
        assert_eq!(page(ModifiersState::empty()), None, "which programs know");
    }

    #[test]
    fn where_there_is_no_command_control_and_shift_stand_for_it() {
        const ALT: ModifiersState = ModifiersState::ALT;
        const CONTROL: ModifiersState = ModifiersState::CONTROL;
        const SHIFT: ModifiersState = ModifiersState::SHIFT;
        const BOTH: ModifiersState = CONTROL.union(SHIFT);
        let find = |key: &str, modifiers| find_elsewhere(&Logical::Character(key.into()), modifiers);
        for (key, shortcut) in [
            ("c", Shortcut::Copy),
            ("v", Shortcut::Paste),
            ("t", Shortcut::OpenTab),
            ("w", Shortcut::Close),
            ("p", Shortcut::Panel),
            ("j", Shortcut::NextCall),
            ("f", Shortcut::Search),
            ("=", Shortcut::Bigger),
            (",", Shortcut::Reload),
            ("/", Shortcut::Status),
            ("q", Shortcut::Quit),
            ("]", Shortcut::NextShell),
        ] {
            assert_eq!(find(key, BOTH), Some(shortcut), "{key}");
        }
        assert_eq!(find("b", BOTH | ALT), Some(Shortcut::Row), "whatever key a Mac has for it");
        assert_eq!(
            find("[", CONTROL | ModifiersState::SUPER),
            Some(Shortcut::PreviousShell),
            "as Ghostty has it there"
        );
        for (key, shortcut) in [
            ("w", Shortcut::End),
            ("t", Shortcut::Reopen),
            ("d", Shortcut::Split(Toward::Down)),
            ("c", Shortcut::CopyOutput),
            ("u", Shortcut::NotSeen),
            ("h", Shortcut::PreviousTab),
            ("j", Shortcut::Walk(Way::Down)),
            ("k", Shortcut::Walk(Way::Up)),
        ] {
            assert_eq!(find(key, BOTH | ALT), Some(shortcut), "{key}");
        }
        assert_eq!((find("3", ALT), find("9", ALT)), (Some(Shortcut::Tab(2)), Some(Shortcut::Tab(usize::MAX))));
        assert_eq!(find(",", CONTROL), Some(Shortcut::Settings), "as in Ghostty");
        let letters = 'a'..='z';
        for letter in letters.map(String::from) {
            for modifiers in [ModifiersState::empty(), CONTROL, ALT, SHIFT, CONTROL | ALT, ModifiersState::SUPER] {
                assert_eq!(find(&letter, modifiers), None, "{letter} is for programs, or for the desktop");
            }
        }
        let named = |key, modifiers| find_elsewhere(&Logical::Named(key), modifiers);
        assert_eq!(named(NamedKey::ArrowUp, CONTROL | ALT), Some(Shortcut::Go(Toward::Up)));
        assert_eq!(named(NamedKey::ArrowUp, BOTH | ModifiersState::SUPER), Some(Shortcut::Stretch(Toward::Up)));
        assert_eq!(find("=", BOTH | ModifiersState::SUPER), Some(Shortcut::Even));
        assert_eq!(named(NamedKey::F11, BOTH), Some(Shortcut::Bar));
        assert_eq!(named(NamedKey::PageUp, SHIFT), Some(Shortcut::Scroll(Scroll::PageUp)));
        for key in [NamedKey::ArrowLeft, NamedKey::Home, NamedKey::PageUp, NamedKey::Enter, NamedKey::Tab] {
            assert_eq!((named(key, ModifiersState::empty()), named(key, ALT)), (None, None), "{key:?}");
        }
    }

    #[test]
    fn tabs_have_the_keys_of_ghostty() {
        let (command, control, shift) = (ModifiersState::SUPER, ModifiersState::CONTROL, ModifiersState::SHIFT);
        let find = |key: &str, modifiers| find_shortcut(&Logical::Character(key.into()), modifiers);
        assert_eq!(find("1", command), Some(Shortcut::Tab(0)));
        assert_eq!(find("8", command), Some(Shortcut::Tab(7)));
        assert_eq!(find("9", command), Some(Shortcut::Tab(usize::MAX)), "the last, however many there are");
        assert_eq!(find("0", command), Some(Shortcut::OwnSize));
        assert_eq!(find("1", ModifiersState::empty()), None);
        assert_eq!(find("[", command | shift), Some(Shortcut::PreviousTab));
        assert_eq!(find("]", command | shift), Some(Shortcut::NextTab));
        assert_eq!(["[", "]"].map(|key| find(key, command)), [Shortcut::PreviousShell, Shortcut::NextShell].map(Some));
        let arrow = find_shortcut(&Logical::Named(NamedKey::ArrowLeft), command | control);
        assert_eq!([arrow, find("=", command | control)], [Shortcut::Stretch(Toward::Left), Shortcut::Even].map(Some));
        assert_eq!(Shortcut::Even.with_one_shell(), Some(Shortcut::Bigger), "as it was before there were several");
        assert_eq!(find("h", command | shift), Some(Shortcut::PreviousTab), "Command H alone hides the app");
        assert_eq!(find("l", command | shift), Some(Shortcut::NextTab));
        for letter in ["h", "l", "b"] {
            assert_eq!((find(letter, command), find(letter, control)), (None, None), "{letter}");
        }
        let enter = |modifiers| find_shortcut(&Logical::Named(NamedKey::Enter), modifiers);
        assert_eq!([command, command | shift].map(enter), [Shortcut::FullScreen, Shortcut::Zoom].map(Some));
        assert_eq!([shift, command | shift | control].map(enter), [None, None]);
        let tab = |modifiers| find_shortcut(&Logical::Named(NamedKey::Tab), modifiers);
        assert_eq!(tab(control), Some(Shortcut::NextTab));
        assert_eq!(tab(control | shift), Some(Shortcut::PreviousTab));
        assert_eq!((tab(ModifiersState::empty()), tab(shift)), (None, None), "which programs know");
    }

    #[test]
    fn j_and_k_go_down_and_up_with_shift() {
        let (command, shift) = (ModifiersState::SUPER, ModifiersState::SHIFT);
        let find = |key: &str, modifiers| find_shortcut(&Logical::Character(key.into()), modifiers);
        assert_eq!(
            ["j", "k"].map(|key| find(key, command | shift)),
            [Way::Down, Way::Up].map(Shortcut::Walk).map(Some)
        );
        assert_eq!(["j", "k"].map(|key| find(key, command)), [Shortcut::NextCall, Shortcut::Clear].map(Some));
        assert_eq!(["j", "k"].map(|key| find(key, ModifiersState::CONTROL)), [None, None], "which programs know");
        assert!(!may_repeat(Shortcut::Walk(Way::Down)), "one window for each press");
    }

    #[test]
    fn control_and_the_key_above_tab_go_back_whatever_is_on_that_key() {
        let (control, shift) = (ModifiersState::CONTROL, ModifiersState::SHIFT);
        let above_tab = PhysicalKey::Code(KeyCode::Backquote);
        assert_eq!([control, control | shift].map(|held| recalls(above_tab, held)), [Way::Down, Way::Up].map(Some));
        for held in [ModifiersState::empty(), shift, ModifiersState::SUPER, control | ModifiersState::ALT] {
            assert_eq!(recalls(above_tab, held), None, "{held:?} is for the system, or a program");
        }
        assert_eq!(recalls(PhysicalKey::Code(KeyCode::Tab), control), None, "that's the next tab");
    }

    #[test]
    fn a_window_closes_once_for_each_press() {
        let find = |key: &str, modifiers| find_shortcut(&Logical::Character(key.into()), modifiers);
        let (command, option) = (ModifiersState::SUPER, ModifiersState::ALT);
        assert_eq!(find("w", command | option), Some(Shortcut::CloseAll));
        assert_eq!((find("w", option), find("w", command | option | ModifiersState::CONTROL)), (None, None));
        assert_eq!(find("w", command | ModifiersState::CONTROL), Some(Shortcut::CloseTab));
        assert!(!may_repeat(Shortcut::CloseAll) && !may_repeat(Shortcut::CloseTab) && !may_repeat(Shortcut::End));
        assert!(!may_repeat(Shortcut::Status), "it would come and go");
        assert!(may_repeat(Shortcut::NextTab));
    }

    #[test]
    fn a_shell_ends_by_no_other_key() {
        let (command, control, shift) = (ModifiersState::SUPER, ModifiersState::CONTROL, ModifiersState::SHIFT);
        let find = |modifiers| find_shortcut(&Logical::Character("w".into()), modifiers);
        assert_eq!((find(command), find(command | shift)), (Some(Shortcut::Close), Some(Shortcut::End)));
        for modifiers in [shift, control | shift, command | control | shift, command | ModifiersState::ALT | shift] {
            assert_eq!(find(modifiers), None);
        }
    }
}
