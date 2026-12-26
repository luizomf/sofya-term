//! Which key was pressed, in the words the server knows.

use toyterm_wire::{Action, Key};
use winit::{
    event::{ElementState, KeyEvent},
    keyboard::{Key as Logical, ModifiersState, PhysicalKey},
    platform::modifier_supplement::KeyEventExtModifierSupplement,
};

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
    use winit::keyboard::{KeyCode, NamedKey};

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

    #[test]
    fn command_belongs_to_the_window() {
        assert_eq!(letter("q", KeyCode::KeyQ, "q", ModifiersState::SUPER), None);
    }
}
