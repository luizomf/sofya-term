//! From a key in the window to the bytes a program expects, by way of Ghostty's encoder.

use libghostty_vt::{
    Terminal,
    error::Result,
    key::{Action, Encoder, Event, Key, Mods, OptionAsAlt},
};
use winit::{
    event::{ElementState, KeyEvent},
    keyboard::{Key as Logical, KeyCode as Code, ModifiersState, PhysicalKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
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
    pub fn from_window(event: &KeyEvent, modifiers: ModifiersState) -> Option<Self> {
        let action = match (event.state, event.repeat) {
            (ElementState::Released, _) => Action::Release,
            (ElementState::Pressed, true) => Action::Repeat,
            (ElementState::Pressed, false) => Action::Press,
        };
        Self::new(event.physical_key, &event.key_without_modifiers(), event.text.as_deref(), modifiers, action)
    }

    fn new(
        physical: PhysicalKey,
        logical: &Logical,
        text: Option<&str>,
        modifiers: ModifiersState,
        action: Action,
    ) -> Option<Self> {
        if modifiers.super_key() {
            return None;
        }
        let plain = match logical {
            Logical::Character(text) => text.chars().next(),
            _ => None,
        };
        // The encoder wants the character before Ctrl turned it into a control code.
        let text = text
            .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
            .map(ToOwned::to_owned)
            .or_else(|| plain.filter(|_| modifiers.control_key()).map(String::from));
        let mut mods = Mods::empty();
        mods.set(Mods::SHIFT, modifiers.shift_key());
        mods.set(Mods::CTRL, modifiers.control_key());
        // On a Mac the right Option types symbols, and is spent once it has.
        let symbol = text.as_deref().is_some_and(|text| !text.is_ascii());
        mods.set(Mods::ALT, modifiers.alt_key() && !symbol);
        Some(Self { key: ghostty_key(physical), action, mods, plain, text })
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
    encoder.set_options_from_terminal(terminal).set_macos_option_as_alt(OptionAsAlt::True).encode_to_vec(&event, out)
}

/// Both sides name keys after the W3C `code` values, so most of this is the same word twice.
const fn ghostty_key(physical: PhysicalKey) -> Key {
    macro_rules! translate {
        ($code:ident: $($same:ident)* $(, $from:ident => $to:ident)*) => {
            match $code {
                $(Code::$same => Key::$same,)*
                $(Code::$from => Key::$to,)*
                _ => Key::Unidentified,
            }
        };
    }
    let PhysicalKey::Code(code) = physical else {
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
    use winit::keyboard::NamedKey;

    const NONE: ModifiersState = ModifiersState::empty();
    const SHIFT: ModifiersState = ModifiersState::SHIFT;
    const CTRL: ModifiersState = ModifiersState::CONTROL;
    const ALT: ModifiersState = ModifiersState::ALT;

    fn letter(plain: &str, code: Code, modifiers: ModifiersState, text: &str) -> KeyPress {
        let key = Logical::Character(plain.into());
        KeyPress::new(PhysicalKey::Code(code), &key, Some(text), modifiers, Action::Press).expect("a key for the shell")
    }

    fn named(name: NamedKey, code: Code, modifiers: ModifiersState) -> KeyPress {
        KeyPress::new(PhysicalKey::Code(code), &Logical::Named(name), None, modifiers, Action::Press)
            .expect("a key for the shell")
    }

    /// The bytes `press` sends to a program that first printed `setup`.
    fn sent_after(setup: &[u8], press: &KeyPress) -> Vec<u8> {
        let mut terminal = Terminal::new(80, 24).unwrap();
        terminal.vt_write(setup);
        let mut out = vec![];
        encode(&mut Encoder::new().unwrap(), &terminal, press, &mut out).unwrap();
        out
    }

    fn sent(press: &KeyPress) -> Vec<u8> {
        sent_after(b"", press)
    }

    #[test]
    fn letters_are_what_the_layout_says() {
        assert_eq!(sent(&letter("a", Code::KeyA, NONE, "a")), b"a");
        assert_eq!(sent(&letter("a", Code::KeyA, SHIFT, "A")), b"A");
        assert_eq!(sent(&letter("ç", Code::Semicolon, NONE, "ç")), "ç".as_bytes());
    }

    #[test]
    fn control_makes_control_codes() {
        // macOS sends the control code itself as the text, Linux may send none.
        assert_eq!(sent(&letter("c", Code::KeyC, CTRL, "\x03")), [3]);
        assert_eq!(sent(&letter("d", Code::KeyD, CTRL, "")), [4]);
    }

    #[test]
    fn editing_keys() {
        assert_eq!(sent(&named(NamedKey::Enter, Code::Enter, NONE)), b"\r");
        assert_eq!(sent(&named(NamedKey::Backspace, Code::Backspace, NONE)), [0x7f]);
        assert_eq!(sent(&named(NamedKey::Tab, Code::Tab, SHIFT)), b"\x1b[Z");
        assert_eq!(sent(&named(NamedKey::ArrowUp, Code::ArrowUp, CTRL)), b"\x1b[1;5A");
    }

    #[test]
    fn arrows_follow_the_mode_the_program_asked_for() {
        let up = named(NamedKey::ArrowUp, Code::ArrowUp, NONE);
        assert_eq!(sent(&up), b"\x1b[A");
        assert_eq!(sent_after(b"\x1b[?1h", &up), b"\x1bOA");
    }

    #[test]
    fn releases_are_silent_until_a_program_asks_for_them() {
        let released = KeyPress { action: Action::Release, text: None, ..letter("a", Code::KeyA, NONE, "a") };
        assert_eq!(sent(&released), b"");
        assert_eq!(sent_after(b"\x1b[>11u", &released), b"\x1b[97;1:3u");
    }

    #[test]
    fn command_belongs_to_the_window() {
        let q = Logical::Character("q".into());
        assert_eq!(
            KeyPress::new(PhysicalKey::Code(Code::KeyQ), &q, Some("q"), ModifiersState::SUPER, Action::Press),
            None
        );
    }

    #[test]
    fn alt_is_escape_unless_it_typed_a_symbol() {
        assert_eq!(sent(&letter("b", Code::KeyB, ALT, "b")), b"\x1bb");
        assert_eq!(sent(&letter("p", Code::KeyP, ALT, "π")), "π".as_bytes());
    }
}
