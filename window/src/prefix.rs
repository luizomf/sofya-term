//! Control B, and the key after it, for the windows of a session. The keys are tmux's.

use winit::{
    event::ElementState,
    keyboard::{Key, ModifiersState, NamedKey, NativeKeyCode, PhysicalKey},
};

/// What a key after Control B does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Opens another window in the session.
    Open,
    /// To the window with this number, from 1.
    Go(usize),
    Next,
    Previous,
    /// To the one before this one.
    Last,
    /// To the session that this tab showed before.
    LastSession,
    /// Out of the session, to the terminal that this tab was.
    Leave,
    /// The window changes places with the one at its left, or at its right.
    MoveLeft,
    MoveRight,
    NameWindow,
    NameSession,
    /// Opens the panel with every session, or closes it.
    Panel,
    Sleep,
    /// Ends it for good.
    End,
}

/// What to do about a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// It's for whoever it would be without this.
    Through,
    /// It did what it had to.
    Taken,
    /// After Control B it means nothing.
    Unknown,
    /// It splits a window in tmux, and here nothing does yet.
    Split,
    Do(Command),
}

/// A key, as it matters here.
#[derive(Clone, Copy, Debug)]
pub struct Press<'a> {
    pub physical: PhysicalKey,
    /// Without its modifiers.
    pub key: &'a Key,
    /// What it types.
    pub text: Option<&'a str>,
    pub modifiers: ModifiersState,
    pub state: ElementState,
    pub repeat: bool,
}

#[derive(Debug, Default)]
pub struct Prefix {
    waiting: bool,
    /// Those that were taken and are still down. No program heard of them, and none hears that they're up.
    held: Vec<PhysicalKey>,
}

impl Prefix {
    /// Whether the next key is for this.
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
            self.waiting = true;
            self.held.push(physical);
            return Step::Taken;
        }
        if is_modifier(key) {
            return Step::Through; // on its way to a `&`
        }
        self.waiting = false;
        if is_prefix || modifiers.super_key() {
            return Step::Through; // to the program, and to the window
        }
        self.held.push(physical);
        // Who presses these wants no key after all.
        let gives_up = matches!(key, Key::Named(NamedKey::Escape)) || modifiers.control_key();
        let nothing = match press.text {
            _ if gives_up => Step::Taken,
            Some("%" | "\"") => Step::Split,
            _ => Step::Unknown,
        };
        find(press).map_or(nothing, Step::Do)
    }
}

/// One that does nothing alone.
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

/// All that a key after Control B does, with the key.
pub fn commands() -> Vec<(String, Command)> {
    let press = |character: char, modifiers| {
        let (text, physical) = (character.to_string(), PhysicalKey::Unidentified(NativeKeyCode::Unidentified));
        let key = Key::Character(text.as_str().into());
        find(Press { physical, key: &key, text: Some(&text), modifiers, state: ElementState::Pressed, repeat: false })
    };
    let alone = ('!'..='~').map(|key| (key.to_string(), press(key, ModifiersState::empty())));
    let control =
        ('a'..='z').map(|key| (format!("Control {}", key.to_uppercase()), press(key, ModifiersState::CONTROL)));
    alone.chain(control).filter_map(|(key, command)| Some((key, command?))).collect()
}

fn find(Press { key, text, modifiers, .. }: Press<'_>) -> Option<Command> {
    if modifiers.control_key() {
        let is_panel = modifiers == ModifiersState::CONTROL && matches!(key.as_ref(), Key::Character("l"));
        return is_panel.then_some(Command::Panel);
    }
    // Capitals are other keys, unless it's Caps Lock that makes them.
    let plain = if let Key::Character(plain) = key { Some(plain.as_str()) } else { None };
    Some(match if modifiers.is_empty() { plain } else { text }? {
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
        "&" => Command::End,
        digit => Command::Go(digit.parse().ok().filter(|digit| (1..=9).contains(digit))?),
    })
}

#[cfg(test)]
mod tests {
    use winit::keyboard::KeyCode;

    use super::*;

    const NONE: ModifiersState = ModifiersState::empty();
    const CONTROL: ModifiersState = ModifiersState::CONTROL;

    fn press(prefix: &mut Prefix, code: KeyCode, key: &str, text: &str, modifiers: ModifiersState) -> Step {
        let key = Key::Character(key.into());
        let (physical, state) = (PhysicalKey::Code(code), ElementState::Pressed);
        prefix.press(Press { physical, key: &key, text: Some(text), modifiers, state, repeat: false }, false)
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
            (KeyCode::IntlBackslash, "<", "<", NONE, Command::MoveLeft), // it has a key of its own in Europe
            (KeyCode::Comma, ",", ",", NONE, Command::NameWindow),
            (KeyCode::Digit4, "4", "$", ModifiersState::SHIFT, Command::NameSession),
            (KeyCode::KeyL, "l", "\u{c}", CONTROL, Command::Panel),
            (KeyCode::KeyS, "s", "s", NONE, Command::Panel),
            (KeyCode::KeyW, "w", "w", NONE, Command::Panel),
            (KeyCode::KeyX, "x", "x", NONE, Command::Sleep),
            (KeyCode::Digit7, "7", "&", ModifiersState::SHIFT, Command::End),
        ] {
            assert_eq!(after_prefix(code, key, text, modifiers), Step::Do(wanted), "{text}");
        }
    }

    #[test]
    fn a_key_that_means_nothing_does_nothing_and_types_nothing() {
        for (code, key, text, modifiers, step) in [
            (KeyCode::KeyQ, "q", "q", NONE, Step::Unknown),
            (KeyCode::Digit0, "0", "0", NONE, Step::Unknown),
            (KeyCode::KeyC, "c", "C", ModifiersState::SHIFT, Step::Unknown),
            (KeyCode::Digit5, "5", "%", ModifiersState::SHIFT, Step::Split),
            (KeyCode::Quote, "'", "\"", ModifiersState::SHIFT, Step::Split),
            (KeyCode::Digit5, "5", "5", CONTROL, Step::Taken),
            (KeyCode::KeyC, "c", "\u{3}", CONTROL, Step::Taken), // whoever gives up has nothing to read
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
            prefix.press(Press { physical: PhysicalKey::Code(code), key, text, modifiers, state, repeat }, false)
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
            let press = Press { physical, key: &key, text: Some("\u{2}"), modifiers: CONTROL, state, repeat: false };
            assert_eq!(prefix.press(press, true), Step::Through);
            assert!(!prefix.is_waiting());
        }
    }
}
