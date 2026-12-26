//! Which key was pressed: one of the window's own, or one for the server, in the words it knows.

use sofya_wire::{Action, Key};
use winit::{
    event::{ElementState, KeyEvent},
    keyboard::{Key as Logical, ModifiersState, NamedKey, PhysicalKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
};

/// What the window does by itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shortcut {
    Copy,
    Paste,
    Bigger,
    Smaller,
    OwnSize,
    FullScreen,
    /// Shows the title bar, or hides it.
    Bar,
    /// Opens the list of emoji and symbols.
    Emoji,
    Minimize,
    Open,
    /// The last window that was closed.
    Reopen,
    Close,
    /// Types this, as other terminals on a Mac do: shells know it, and not the key.
    Type(&'static str),
}

pub fn shortcut(event: &KeyEvent, modifiers: ModifiersState) -> Option<Shortcut> {
    find_shortcut(&event.key_without_modifiers(), modifiers)
}

fn find_shortcut(key: &Logical, modifiers: ModifiersState) -> Option<Shortcut> {
    let (command, option) = (modifiers.super_key(), modifiers.alt_key());
    let more = modifiers.control_key() || modifiers.shift_key();
    Some(match key.as_ref() {
        Logical::Character("f") if command && modifiers.control_key() => Shortcut::FullScreen,
        Logical::Named(NamedKey::Space) if command && modifiers.control_key() => Shortcut::Emoji,
        Logical::Character("=" | "+") if command => Shortcut::Bigger,
        Logical::Character("d") if command && modifiers.shift_key() => Shortcut::Bar,
        Logical::Character("t") if command && modifiers.shift_key() => Shortcut::Reopen,
        _ if more || command == option => return None,
        Logical::Named(NamedKey::ArrowLeft) => Shortcut::Type(if command { "\x01" } else { "\x1bb" }),
        Logical::Named(NamedKey::ArrowRight) => Shortcut::Type(if command { "\x05" } else { "\x1bf" }),
        _ if option => return None,
        Logical::Named(NamedKey::Backspace) => Shortcut::Type("\x15"),
        Logical::Named(NamedKey::Enter) => Shortcut::FullScreen,
        Logical::Character("c") => Shortcut::Copy,
        Logical::Character("v") => Shortcut::Paste,
        Logical::Character("-") => Shortcut::Smaller,
        Logical::Character("0") => Shortcut::OwnSize,
        Logical::Character("m") => Shortcut::Minimize,
        Logical::Character("n") => Shortcut::Open,
        Logical::Character("w") => Shortcut::Close,
        _ => return None,
    })
}

/// None for what is not the shell's business: Command belongs to the window.
pub fn translate(event: &KeyEvent, modifiers: ModifiersState) -> Option<Key> {
    let action = match (event.state, event.repeat) {
        (ElementState::Released, _) => Action::Release,
        (ElementState::Pressed, true) => Action::Repeat,
        (ElementState::Pressed, false) => Action::Press,
    };
    describe(event.physical_key, &event.key_without_modifiers(), event.text.as_deref(), modifiers, action)
}

fn describe(
    physical: PhysicalKey,
    logical: &Logical,
    text: Option<&str>,
    modifiers: ModifiersState,
    action: Action,
) -> Option<Key> {
    if modifiers.super_key() {
        return None;
    }
    let plain = match logical {
        Logical::Character(text) => text.chars().next(),
        _ => None,
    };
    // The character before Ctrl turned it into a control code.
    let text = text
        .filter(|text| !text.is_empty() && !text.chars().any(char::is_control))
        .map(ToOwned::to_owned)
        .or_else(|| plain.filter(|_| modifiers.control_key()).map(String::from));
    // On a Mac the right Option types symbols, and is spent once it has.
    let symbol = text.as_deref().is_some_and(|text| !text.is_ascii());
    Some(Key {
        code: match physical {
            // winit names them after the W3C values.
            PhysicalKey::Code(code) => format!("{code:?}"),
            PhysicalKey::Unidentified(_) => String::new(),
        },
        action,
        shift: modifiers.shift_key(),
        ctrl: modifiers.control_key(),
        alt: modifiers.alt_key() && !symbol,
        plain,
        text,
    })
}

#[cfg(test)]
mod tests {
    use winit::keyboard::KeyCode;

    use super::*;

    fn letter(plain: &str, code: KeyCode, text: &str, modifiers: ModifiersState) -> Option<Key> {
        describe(PhysicalKey::Code(code), &Logical::Character(plain.into()), Some(text), modifiers, Action::Press)
    }

    #[test]
    fn a_key_goes_by_its_w3c_name_with_what_it_typed() {
        let key = letter("a", KeyCode::KeyA, "A", ModifiersState::SHIFT).unwrap();
        assert_eq!((key.code.as_str(), key.plain, key.text.as_deref()), ("KeyA", Some('a'), Some("A")));
        assert!(key.shift && !key.ctrl && !key.alt);

        let tab = Logical::Named(NamedKey::Tab);
        let key = describe(PhysicalKey::Code(KeyCode::Tab), &tab, None, ModifiersState::SHIFT, Action::Press).unwrap();
        assert_eq!((key.code.as_str(), key.plain, key.text), ("Tab", None, None));
    }

    #[test]
    fn control_codes_become_the_letter_again() {
        let key = letter("c", KeyCode::KeyC, "\u{3}", ModifiersState::CONTROL).unwrap();
        assert_eq!(key.text.as_deref(), Some("c"));
    }

    #[test]
    fn option_is_alt_unless_it_typed_a_symbol() {
        assert!(letter("b", KeyCode::KeyB, "b", ModifiersState::ALT).unwrap().alt);
        assert!(!letter("p", KeyCode::KeyP, "π", ModifiersState::ALT).unwrap().alt);
    }

    /// Whether the keyboard has a ç or makes it with Option.
    #[test]
    fn a_letter_with_a_cedilla_is_typed_as_it_is_in_each_repeat() {
        for (plain, code, modifiers) in
            [("ç", KeyCode::Semicolon, ModifiersState::empty()), ("c", KeyCode::KeyC, ModifiersState::ALT)]
        {
            for action in [Action::Press, Action::Repeat] {
                let logical = Logical::Character(plain.into());
                let key = describe(PhysicalKey::Code(code), &logical, Some("ç"), modifiers, action).unwrap();
                assert_eq!((key.text.as_deref(), key.alt, key.action), (Some("ç"), false, action));
            }
        }
    }

    #[test]
    fn shortcuts_are_the_ones_of_a_mac() {
        let find = |key: &str, modifiers| find_shortcut(&Logical::Character(key.into()), modifiers);
        let command = ModifiersState::SUPER;
        assert_eq!(find("c", command), Some(Shortcut::Copy));
        assert_eq!(find("c", ModifiersState::CONTROL), None, "which interrupts");
        assert_eq!(find("c", ModifiersState::ALT), None);
        assert_eq!(find("=", command | ModifiersState::SHIFT), Some(Shortcut::Bigger), "typed as a +");
        assert_eq!(find("f", command | ModifiersState::CONTROL), Some(Shortcut::FullScreen));
        assert_eq!(find("d", command | ModifiersState::SHIFT), Some(Shortcut::Bar));
        assert_eq!(find("d", command), None);
        let space = |modifiers| find_shortcut(&Logical::Named(NamedKey::Space), modifiers);
        assert_eq!(space(command | ModifiersState::CONTROL), Some(Shortcut::Emoji));
        assert_eq!(space(ModifiersState::CONTROL), None, "which programs know");
        assert_eq!(find("t", command | ModifiersState::SHIFT), Some(Shortcut::Reopen));
        let left = |modifiers| find_shortcut(&Logical::Named(NamedKey::ArrowLeft), modifiers);
        assert_eq!(left(ModifiersState::ALT), Some(Shortcut::Type("\x1bb")), "a word back");
        assert_eq!(left(command), Some(Shortcut::Type("\x01")), "to the start of the line");
        assert_eq!(left(ModifiersState::empty()), None);
    }

    #[test]
    fn command_belongs_to_the_window() {
        assert_eq!(letter("q", KeyCode::KeyQ, "q", ModifiersState::SUPER), None);
    }
}
