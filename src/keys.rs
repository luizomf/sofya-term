//! From a key in the window to the bytes a program expects, by way of Ghostty's encoder.

use iced::keyboard::{
    self, Modifiers,
    key::{Code, Physical},
};
use libghostty_vt::{
    Terminal,
    error::Result,
    key::{Action, Encoder, Event, Key, Mods},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct KeyPress {
    pub key: Key,
    pub action: Action,
    pub mods: Mods,
    /// The character on the key by itself, which is what Ctrl and Alt combine with.
    pub plain: Option<char>,
    /// What the key types with Shift and the layout applied.
    pub text: Option<String>,
}

impl KeyPress {
    /// None for what is not the shell's business: Command belongs to the window.
    pub fn from_iced(event: &keyboard::Event) -> Option<Self> {
        let (key, physical, modifiers, text, action) = match event {
            keyboard::Event::KeyPressed { key, physical_key, modifiers, text, repeat, .. } => {
                let action = if *repeat { Action::Repeat } else { Action::Press };
                (key, physical_key, modifiers, text.as_deref(), action)
            }
            keyboard::Event::KeyReleased { key, physical_key, modifiers, .. } => {
                (key, physical_key, modifiers, None, Action::Release)
            }
            keyboard::Event::ModifiersChanged(_) => return None,
        };
        if modifiers.logo() {
            return None;
        }
        let plain = match key {
            keyboard::Key::Character(text) => text.chars().next(),
            _ => None,
        };
        // The encoder wants the character before Ctrl turned it into a control code.
        let text = text
            .filter(|text| !text.chars().any(char::is_control))
            .map(ToOwned::to_owned)
            .or_else(|| plain.filter(|_| modifiers.control()).map(String::from));
        Some(Self { key: ghostty_key(*physical), action, mods: ghostty_mods(*modifiers), plain, text })
    }
}

/// Appends to `out` what `press` means to the program running in `terminal`.
pub fn encode(encoder: &mut Encoder<'_>, terminal: &Terminal<'_>, press: &KeyPress, out: &mut Vec<u8>) -> Result<()> {
    let mut event = Event::new()?;
    // Shift is spent when all it did was choose the character.
    let shifted = press.text.as_deref().is_some_and(|text| press.plain.is_none_or(|plain| !text.starts_with(plain)));
    event
        .set_key(press.key)
        .set_action(press.action)
        .set_mods(press.mods)
        .set_consumed_mods(if shifted { press.mods & Mods::SHIFT } else { Mods::empty() })
        .set_utf8(press.text.clone());
    if let Some(plain) = press.plain {
        event.set_unshifted_codepoint(plain);
    }
    encoder.set_options_from_terminal(terminal).encode_to_vec(&event, out)
}

fn ghostty_mods(modifiers: Modifiers) -> Mods {
    let mut mods = Mods::empty();
    mods.set(Mods::SHIFT, modifiers.shift());
    mods.set(Mods::CTRL, modifiers.control());
    mods.set(Mods::ALT, modifiers.alt());
    mods
}

/// Both sides name keys after the W3C `code` values, so most of this is the same word twice.
const fn ghostty_key(physical: Physical) -> Key {
    macro_rules! translate {
        ($code:ident: $($same:ident)* $(, $from:ident => $to:ident)*) => {
            match $code {
                $(Code::$same => Key::$same,)*
                $(Code::$from => Key::$to,)*
                _ => Key::Unidentified,
            }
        };
    }
    let Physical::Code(code) = physical else {
        return Key::Unidentified;
    };
    translate!(code:
        Backquote Backslash BracketLeft BracketRight Comma Equal IntlBackslash IntlRo IntlYen
        Minus Period Quote Semicolon Slash Backspace Enter Space Tab Escape
        Digit0 Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9
        ArrowDown ArrowLeft ArrowRight ArrowUp Delete End Home Insert PageDown PageUp
        Numpad0 Numpad1 Numpad2 Numpad3 Numpad4 Numpad5 Numpad6 Numpad7 Numpad8 Numpad9
        NumpadAdd NumpadComma NumpadDecimal NumpadDivide NumpadEnter NumpadEqual NumpadMultiply NumpadSubtract
        AltLeft AltRight ControlLeft ControlRight ShiftLeft ShiftRight CapsLock NumLock
        F1 F2 F3 F4 F5 F6 F7 F8 F9 F10 F11 F12 F13 F14 F15 F16 F17 F18 F19 F20,
        KeyA => A, KeyB => B, KeyC => C, KeyD => D, KeyE => E, KeyF => F, KeyG => G, KeyH => H, KeyI => I,
        KeyJ => J, KeyK => K, KeyL => L, KeyM => M, KeyN => N, KeyO => O, KeyP => P, KeyQ => Q, KeyR => R,
        KeyS => S, KeyT => T, KeyU => U, KeyV => V, KeyW => W, KeyX => X, KeyY => Y, KeyZ => Z
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use iced::keyboard::{Location, key::Named};

    fn pressed(key: keyboard::Key, code: Code, modifiers: Modifiers, text: Option<&str>) -> keyboard::Event {
        keyboard::Event::KeyPressed {
            modified_key: key.clone(),
            key,
            physical_key: Physical::Code(code),
            location: Location::Standard,
            modifiers,
            text: text.map(Into::into),
            repeat: false,
        }
    }

    fn letter(plain: &str, code: Code, modifiers: Modifiers, text: &str) -> keyboard::Event {
        pressed(keyboard::Key::Character(plain.into()), code, modifiers, Some(text))
    }

    fn named(name: Named, code: Code, modifiers: Modifiers) -> keyboard::Event {
        pressed(keyboard::Key::Named(name), code, modifiers, None)
    }

    /// The bytes `event` sends to a program that first printed `setup`.
    fn sent_after(setup: &[u8], event: &keyboard::Event) -> Vec<u8> {
        let mut terminal = Terminal::new(80, 24).unwrap();
        terminal.vt_write(setup);
        let mut out = vec![];
        let press = KeyPress::from_iced(event).expect("a key for the shell");
        encode(&mut Encoder::new().unwrap(), &terminal, &press, &mut out).unwrap();
        out
    }

    fn sent(event: &keyboard::Event) -> Vec<u8> {
        sent_after(b"", event)
    }

    #[test]
    fn letters_are_what_the_layout_says() {
        assert_eq!(sent(&letter("a", Code::KeyA, Modifiers::empty(), "a")), b"a");
        assert_eq!(sent(&letter("a", Code::KeyA, Modifiers::SHIFT, "A")), b"A");
        assert_eq!(sent(&letter("ç", Code::Semicolon, Modifiers::empty(), "ç")), "ç".as_bytes());
    }

    #[test]
    fn control_makes_control_codes() {
        // macOS sends the control code itself as the text, Linux may send none.
        assert_eq!(sent(&letter("c", Code::KeyC, Modifiers::CTRL, "\x03")), [3]);
        assert_eq!(sent(&letter("d", Code::KeyD, Modifiers::CTRL, "")), [4]);
    }

    #[test]
    fn editing_keys() {
        assert_eq!(sent(&named(Named::Enter, Code::Enter, Modifiers::empty())), b"\r");
        assert_eq!(sent(&named(Named::Backspace, Code::Backspace, Modifiers::empty())), [0x7f]);
        assert_eq!(sent(&named(Named::Tab, Code::Tab, Modifiers::SHIFT)), b"\x1b[Z");
        assert_eq!(sent(&named(Named::ArrowUp, Code::ArrowUp, Modifiers::CTRL)), b"\x1b[1;5A");
    }

    #[test]
    fn arrows_follow_the_mode_the_program_asked_for() {
        let up = named(Named::ArrowUp, Code::ArrowUp, Modifiers::empty());
        assert_eq!(sent(&up), b"\x1b[A");
        assert_eq!(sent_after(b"\x1b[?1h", &up), b"\x1bOA");
    }

    #[test]
    fn releases_are_silent_until_a_program_asks_for_them() {
        let released = keyboard::Event::KeyReleased {
            key: keyboard::Key::Character("a".into()),
            modified_key: keyboard::Key::Character("a".into()),
            physical_key: Physical::Code(Code::KeyA),
            location: Location::Standard,
            modifiers: Modifiers::empty(),
        };
        assert_eq!(sent(&released), b"");
        assert_eq!(sent_after(b"\x1b[>11u", &released), b"\x1b[97;1:3u");
    }

    #[test]
    fn command_belongs_to_the_window() {
        assert_eq!(KeyPress::from_iced(&letter("q", Code::KeyQ, Modifiers::LOGO, "q")), None);
    }
}
