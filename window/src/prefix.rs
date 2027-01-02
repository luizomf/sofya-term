//! Control B and the key after it, for the panes of a session. The keys are those of tmux.

use std::mem;

use sofya_panes::Side;
use winit::{
    event::ElementState,
    keyboard::{Key, ModifiersState, NamedKey, NativeKeyCode, PhysicalKey},
};

use crate::keys::toward;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Open,
    /// Goes to the pane with this number, from 1.
    Go(usize),
    Next,
    Previous,
    /// Goes to the pane before this one.
    Last,
    /// Goes to the session that this tab showed before.
    LastSession,
    Leave,
    MoveLeft,
    MoveRight,
    NameWindow,
    NameSession,
    Panel,
    Sleep,
    /// Ends the window for good, with all its panes.
    End,
    /// Closes the tab, with all its panes.
    CloseTab,
    /// Opens another shell at this side of the pane in front.
    Split(Side),
    /// Makes the pane in front a window of its own.
    BreakOff,
    /// Goes to the pane at this side.
    Toward(Side),
    NextShell,
    /// Gives all the room to the pane in front, or back to the others.
    Zoom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// It goes wherever it would go without this.
    Through,
    Taken,
    /// It means nothing after Control B.
    Unknown,
    Do(Command),
}

#[derive(Clone, Copy, Debug)]
pub struct Press<'a> {
    pub physical: PhysicalKey,
    /// The key without its modifiers.
    pub key: &'a Key,
    pub text: Option<&'a str>,
    /// It only puts an accent on the next key, or on a space gives the accent alone.
    pub dead: bool,
    pub modifiers: ModifiersState,
    pub state: ElementState,
    pub repeat: bool,
}

#[derive(Debug, Default)]
pub struct Prefix {
    waiting: bool,
    /// A dead key came since, so what the next one gives with it is what was awaited.
    accented: bool,
    /// The keys that were handled and are still down. No program heard of them, so none hears of their release either.
    held: Vec<PhysicalKey>,
}

impl Prefix {
    pub const fn is_waiting(&self) -> bool {
        self.waiting
    }

    pub const fn give_up(&mut self) {
        self.waiting = false;
    }

    /// `passes` tells whether Control B belongs to the program in front.
    pub fn press(&mut self, press: Press<'_>, passes: bool) -> Step {
        let Press { physical, key, modifiers, .. } = press;
        let held = self.held.iter().position(|one| *one == physical);
        if press.state == ElementState::Released {
            return held.map_or(Step::Through, |held| {
                self.held.swap_remove(held);
                Step::Taken
            });
        }
        if press.repeat {
            return if held.is_some() { Step::Taken } else { Step::Through };
        }
        let is_prefix = modifiers == ModifiersState::CONTROL && matches!(key.as_ref(), Key::Character("b"));
        if !self.waiting {
            if !is_prefix || passes {
                return Step::Through;
            }
            (self.waiting, self.accented) = (true, false);
            self.held.push(physical);
            return Step::Taken;
        }
        if is_modifier(key) {
            return Step::Through; // for a `&`, for example
        }
        self.waiting = false;
        if is_prefix || modifiers.super_key() {
            return Step::Through; // for the program or for the window
        }
        self.held.push(physical);
        if press.dead && !modifiers.control_key() {
            (self.waiting, self.accented) = (true, true);
            return Step::Taken;
        }
        // Escape and Control keys only end the wait.
        let gives_up = matches!(key, Key::Named(NamedKey::Escape)) || modifiers.control_key();
        let nothing = if gives_up { Step::Taken } else { Step::Unknown };
        let command = if self.accented && !gives_up { press.text.and_then(meant) } else { find(press) };
        command.map_or(nothing, Step::Do)
    }

    /// Text that an input method composed, such as the quote of a dead key and a space. It comes without a key.
    pub fn compose(&mut self, text: &str) -> Step {
        if !mem::take(&mut self.waiting) {
            return Step::Through;
        }
        meant(text).map_or(Step::Unknown, Step::Do)
    }
}

/// Whether a key does nothing alone.
pub const fn is_modifier(key: &Key) -> bool {
    matches!(
        key,
        Key::Named(
            NamedKey::Shift
                | NamedKey::Control
                | NamedKey::Alt
                | NamedKey::AltGraph
                | NamedKey::Super
                | NamedKey::CapsLock
        )
    )
}

/// All commands, each with its key.
pub fn commands() -> Vec<(String, Command)> {
    let press = |key: Key, text: Option<&str>, modifiers| {
        let physical = PhysicalKey::Unidentified(NativeKeyCode::Unidentified);
        find(Press { physical, key: &key, text, dead: false, modifiers, state: ElementState::Pressed, repeat: false })
    };
    let type_it = |character: char, modifiers| {
        let text = character.to_string();
        press(Key::Character(text.as_str().into()), Some(&text), modifiers)
    };
    let alone = ('!'..='~').map(|key| (key.to_string(), type_it(key, ModifiersState::empty())));
    let control =
        ('a'..='z').map(|key| (format!("Control {}", key.to_uppercase()), type_it(key, ModifiersState::CONTROL)));
    let arrows =
        [("←", NamedKey::ArrowLeft), ("→", NamedKey::ArrowRight), ("↑", NamedKey::ArrowUp), ("↓", NamedKey::ArrowDown)];
    let arrows = arrows.map(|(name, key)| (name.to_owned(), press(Key::Named(key), None, ModifiersState::empty())));
    alone.chain(control).chain(arrows).filter_map(|(key, command)| Some((key, command?))).collect()
}

fn find(Press { key, text, modifiers, .. }: Press<'_>) -> Option<Command> {
    if modifiers.control_key() {
        let is_panel = modifiers == ModifiersState::CONTROL && matches!(key.as_ref(), Key::Character("l"));
        return is_panel.then_some(Command::Panel);
    }
    if let Key::Named(named) = key
        && modifiers.is_empty()
    {
        return toward(*named).map(Command::Toward);
    }
    // A capital is another key, unless Caps Lock made it.
    let plain = if let Key::Character(plain) = key { Some(plain.as_str()) } else { None };
    meant(if modifiers.is_empty() { plain } else { text }?)
}

/// The command of a key that types this.
fn meant(text: &str) -> Option<Command> {
    Some(match text {
        "c" => Command::Open,
        "n" => Command::Next,
        "p" => Command::Previous,
        "l" => Command::Last,
        "L" => Command::LastSession,
        "d" => Command::Leave,
        "<" => Command::MoveLeft,
        ">" => Command::MoveRight,
        "," => Command::NameWindow,
        "$" => Command::NameSession,
        "s" | "w" => Command::Panel,
        "x" => Command::Sleep,
        "X" => Command::CloseTab,
        "%" => Command::Split(Side::Right),
        "\"" => Command::Split(Side::Down),
        "!" => Command::BreakOff,
        "&" => Command::End,
        "z" => Command::Zoom,
        "o" => Command::NextShell,
        digit => Command::Go(digit.parse().ok().filter(|digit| (1..=9).contains(digit))?),
    })
}

#[cfg(test)]
mod tests {
    use winit::keyboard::{KeyCode, NativeKey};

    use super::*;

    const NONE: ModifiersState = ModifiersState::empty();
    const CONTROL: ModifiersState = ModifiersState::CONTROL;

    fn press(prefix: &mut Prefix, code: KeyCode, key: &str, text: &str, modifiers: ModifiersState) -> Step {
        let key = Key::Character(key.into());
        let (physical, state) = (PhysicalKey::Code(code), ElementState::Pressed);
        prefix
            .press(Press { physical, key: &key, text: Some(text), dead: false, modifiers, state, repeat: false }, false)
    }

    fn after_prefix(code: KeyCode, key: &str, text: &str, modifiers: ModifiersState) -> Step {
        let mut prefix = Prefix::default();
        assert_eq!(press(&mut prefix, KeyCode::KeyB, "b", "\u{2}", CONTROL), Step::Taken);
        assert!(prefix.is_waiting());
        let step = press(&mut prefix, code, key, text, modifiers);
        assert!(!prefix.is_waiting(), "one key and no more");
        step
    }

    #[test]
    fn the_keys_after_it_are_those_of_tmux() {
        for (code, key, text, modifiers, wanted) in [
            (KeyCode::KeyC, "c", "c", NONE, Command::Open),
            (KeyCode::KeyC, "c", "C", NONE, Command::Open), // with Caps Lock
            (KeyCode::Digit1, "1", "1", NONE, Command::Go(1)),
            (KeyCode::Digit9, "9", "9", NONE, Command::Go(9)),
            (KeyCode::KeyN, "n", "n", NONE, Command::Next),
            (KeyCode::KeyP, "p", "p", NONE, Command::Previous),
            (KeyCode::KeyL, "l", "l", NONE, Command::Last),
            (KeyCode::KeyL, "l", "L", NONE, Command::Last), // with Caps Lock
            (KeyCode::KeyL, "l", "L", ModifiersState::SHIFT, Command::LastSession),
            (KeyCode::KeyD, "d", "d", NONE, Command::Leave),
            (KeyCode::Comma, ",", "<", ModifiersState::SHIFT, Command::MoveLeft),
            (KeyCode::Period, ".", ">", ModifiersState::SHIFT, Command::MoveRight),
            (KeyCode::IntlBackslash, "<", "<", NONE, Command::MoveLeft), // it has its own key on European keyboards
            (KeyCode::Comma, ",", ",", NONE, Command::NameWindow),
            (KeyCode::Digit4, "4", "$", ModifiersState::SHIFT, Command::NameSession),
            (KeyCode::KeyL, "l", "\u{c}", CONTROL, Command::Panel),
            (KeyCode::KeyS, "s", "s", NONE, Command::Panel),
            (KeyCode::KeyW, "w", "w", NONE, Command::Panel),
            (KeyCode::KeyX, "x", "x", NONE, Command::Sleep),
            (KeyCode::KeyX, "x", "X", ModifiersState::SHIFT, Command::CloseTab),
            (KeyCode::KeyZ, "z", "z", NONE, Command::Zoom),
            (KeyCode::KeyO, "o", "o", NONE, Command::NextShell),
            (KeyCode::Digit7, "7", "&", ModifiersState::SHIFT, Command::End),
            (KeyCode::Digit5, "5", "%", ModifiersState::SHIFT, Command::Split(Side::Right)),
            (KeyCode::Quote, "'", "\"", ModifiersState::SHIFT, Command::Split(Side::Down)),
            (KeyCode::Digit1, "1", "!", ModifiersState::SHIFT, Command::BreakOff),
        ] {
            assert_eq!(after_prefix(code, key, text, modifiers), Step::Do(wanted), "{text}");
        }
    }

    /// Where a key is dead, its character only comes with a space, and from an input method it comes without a key.
    #[test]
    fn a_key_that_comes_composed_is_the_same_key() {
        let after = |text: &str| {
            let mut prefix = Prefix::default();
            assert_eq!(prefix.compose(text), Step::Through, "nothing waits for it");
            press(&mut prefix, KeyCode::KeyB, "b", "\u{2}", CONTROL);
            let step = prefix.compose(text);
            assert!(!prefix.is_waiting(), "{text}");
            step
        };
        let letters = commands().into_iter().filter(|(key, _)| key.len() == 1);
        for (key, command) in letters {
            assert_eq!(after(&key), Step::Do(command), "{key}");
        }
        for text in ["'", "~", "^", "`", "\u{b4}", "\u{a8}", "\u{e9}", "\"x", "\" ", "x ", " ", ""] {
            assert_eq!(after(text), Step::Unknown, "{text}");
        }
    }

    /// As on Wayland with no input method, where a dead key is a key, and the next one types what came of both.
    #[test]
    fn after_a_dead_key_what_the_next_one_types_with_it_counts_and_no_program_hears_of_either() {
        let (dead, space) = (Key::Unidentified(NativeKey::Unidentified), Key::Named(NamedKey::Space));
        let letter = Key::Character("c".into());
        let escape = Key::Named(NamedKey::Escape);
        for (next, text, step) in [
            (&space, Some("\""), Step::Do(Command::Split(Side::Down))),
            (&space, Some("'"), Step::Unknown),
            (&space, Some("~"), Step::Unknown),
            (&space, Some("^"), Step::Unknown),
            (&space, Some("`"), Step::Unknown),
            (&letter, Some("\u{107}"), Step::Unknown), // and not the command of its letter
            (&letter, None, Step::Unknown),            // they make nothing together
            (&escape, None, Step::Taken),
        ] {
            let mut prefix = Prefix::default();
            press(&mut prefix, KeyCode::KeyB, "b", "\u{2}", CONTROL);
            let mut act = |key, code, text, dead, modifiers, state| {
                let physical = PhysicalKey::Code(code);
                let step = prefix.press(Press { physical, key, text, dead, modifiers, state, repeat: false }, false);
                (step, prefix.is_waiting())
            };
            let (down, up) = (ElementState::Pressed, ElementState::Released);
            let (shift, shifted) = (Key::Named(NamedKey::Shift), ModifiersState::SHIFT);
            assert_eq!(act(&shift, KeyCode::ShiftLeft, None, false, NONE, down), (Step::Through, true));
            assert_eq!(act(&dead, KeyCode::Quote, None, true, shifted, down), (Step::Taken, true));
            assert_eq!(act(&dead, KeyCode::Quote, None, false, shifted, up), (Step::Taken, true));
            assert_eq!(act(next, KeyCode::Space, text, false, NONE, down), (step, false), "{text:?}");
            assert_eq!(act(next, KeyCode::Space, None, false, NONE, up), (Step::Taken, false));
        }
    }

    #[test]
    fn a_dead_key_of_another_time_changes_nothing() {
        let mut prefix = Prefix::default();
        let b = || Key::Character("b".into());
        let (physical, state) = (PhysicalKey::Code(KeyCode::Quote), ElementState::Pressed);
        let dead = Press { physical, key: &b(), text: None, dead: true, modifiers: NONE, state, repeat: false };
        assert_eq!(prefix.press(dead, false), Step::Through, "nothing waits for it");
        press(&mut prefix, KeyCode::KeyB, "b", "\u{2}", CONTROL);
        assert_eq!(prefix.press(Press { modifiers: CONTROL | ModifiersState::SHIFT, ..dead }, false), Step::Taken);
        assert!(!prefix.is_waiting(), "with Control it ends the wait, as any other");
        prefix.held.clear();
        press(&mut prefix, KeyCode::KeyB, "b", "\u{2}", CONTROL);
        prefix.press(dead, false);
        prefix.give_up();
        press(&mut prefix, KeyCode::KeyB, "b", "\u{2}", CONTROL);
        assert_eq!(press(&mut prefix, KeyCode::KeyC, "c", "C", NONE), Step::Do(Command::Open), "with Caps Lock");
    }

    #[test]
    fn an_arrow_after_it_is_a_side() {
        let after = |named, modifiers| {
            let mut prefix = Prefix::default();
            press(&mut prefix, KeyCode::KeyB, "b", "\u{2}", CONTROL);
            let (physical, key) = (PhysicalKey::Code(KeyCode::ArrowLeft), Key::Named(named));
            let state = ElementState::Pressed;
            prefix.press(Press { physical, key: &key, text: None, dead: false, modifiers, state, repeat: false }, false)
        };
        assert_eq!(after(NamedKey::ArrowLeft, NONE), Step::Do(Command::Toward(Side::Left)));
        assert_eq!(after(NamedKey::ArrowDown, NONE), Step::Do(Command::Toward(Side::Down)));
        assert_eq!(after(NamedKey::ArrowLeft, ModifiersState::SHIFT), Step::Unknown);
        assert_eq!(after(NamedKey::Enter, NONE), Step::Unknown);
    }

    #[test]
    fn a_key_that_means_nothing_does_nothing_and_types_nothing() {
        for (code, key, text, modifiers, step) in [
            (KeyCode::KeyQ, "q", "q", NONE, Step::Unknown),
            (KeyCode::Digit0, "0", "0", NONE, Step::Unknown),
            (KeyCode::KeyC, "c", "C", ModifiersState::SHIFT, Step::Unknown),
            (KeyCode::Digit5, "5", "5", CONTROL, Step::Taken),
            (KeyCode::KeyC, "c", "\u{3}", CONTROL, Step::Taken), // it ends the wait, and there's nothing to say
            (KeyCode::KeyN, "n", "\u{e}", CONTROL, Step::Taken),
        ] {
            assert_eq!(after_prefix(code, key, text, modifiers), step, "{text}");
        }
    }

    #[test]
    fn twice_it_is_one_for_the_program_and_with_command_the_window_has_its_key() {
        assert_eq!(after_prefix(KeyCode::KeyB, "b", "\u{2}", CONTROL), Step::Through);
        assert_eq!(after_prefix(KeyCode::KeyT, "t", "t", ModifiersState::SUPER), Step::Through);
    }

    #[test]
    fn no_program_hears_that_a_key_it_never_had_is_up() {
        let mut prefix = Prefix::default();
        let mut act = |key: &Key, code, state, repeat, modifiers| {
            let text = if let Key::Character(text) = key { Some(text.as_str()) } else { None };
            prefix.press(
                Press { physical: PhysicalKey::Code(code), key, text, dead: false, modifiers, state, repeat },
                false,
            )
        };
        let (b, n, shift) = (Key::Character("b".into()), Key::Character("n".into()), Key::Named(NamedKey::Shift));
        let (down, up) = (ElementState::Pressed, ElementState::Released);
        assert_eq!(act(&b, KeyCode::KeyB, down, false, CONTROL), Step::Taken);
        assert_eq!(act(&b, KeyCode::KeyB, down, true, CONTROL), Step::Taken, "held down a little long");
        assert_eq!(act(&shift, KeyCode::ShiftLeft, down, false, NONE), Step::Through, "a modifier isn't the key");
        assert_eq!(act(&n, KeyCode::KeyN, down, false, NONE), Step::Do(Command::Next));
        assert_eq!(act(&n, KeyCode::KeyN, down, true, NONE), Step::Taken);
        assert_eq!(act(&b, KeyCode::KeyB, up, false, NONE), Step::Taken, "whichever goes up first");
        assert_eq!(act(&n, KeyCode::KeyN, up, false, NONE), Step::Taken);
        assert_eq!(act(&n, KeyCode::KeyN, down, false, NONE), Step::Through);
        assert_eq!(act(&n, KeyCode::KeyN, up, false, NONE), Step::Through);
    }

    #[test]
    fn a_program_that_has_it_gets_all_of_it() {
        let mut prefix = Prefix::default();
        for state in [ElementState::Pressed, ElementState::Released] {
            let key = Key::Character("b".into());
            let physical = PhysicalKey::Code(KeyCode::KeyB);
            let press = Press {
                physical,
                key: &key,
                text: Some("\u{2}"),
                dead: false,
                modifiers: CONTROL,
                state,
                repeat: false,
            };
            assert_eq!(prefix.press(press, true), Step::Through);
            assert!(!prefix.is_waiting());
        }
    }
}
