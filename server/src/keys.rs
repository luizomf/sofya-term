//! Turns a key into the bytes that a program expects, with Ghostty's encoder. A program chooses among several
//! encodings, so this belongs beside the terminal.

use libghostty_vt::{
    Terminal,
    error::Result,
    key::{self, Encoder, Event, Mods, OptionAsAlt},
};
use sofya_wire::{Action, Key};

/// Appends to `out` what this key is for the program in `terminal`. `command` tells whether Command was down.
pub fn encode(
    encoder: &mut Encoder<'_>,
    terminal: &Terminal<'_>,
    press: Key,
    command: bool,
    out: &mut Vec<u8>,
) -> Result<()> {
    let mut mods = Mods::empty();
    mods.set(Mods::SHIFT, press.shift);
    mods.set(Mods::CTRL, press.ctrl);
    mods.set(Mods::ALT, press.alt);
    mods.set(Mods::SUPER, command);
    // Shift has done its work when it only chose the character.
    let shifted = press.text.as_deref().is_some_and(|text| press.plain.is_none_or(|plain| !text.starts_with(plain)));
    let mut event = Event::new()?;
    event
        .set_key(named(&press.code))
        .set_action(match press.action {
            Action::Press => key::Action::Press,
            Action::Repeat => key::Action::Repeat,
            Action::Release => key::Action::Release,
        })
        .set_mods(mods)
        .set_consumed_mods(if shifted { mods & Mods::SHIFT } else { Mods::empty() })
        .set_utf8(press.text);
    if let Some(plain) = press.plain {
        event.set_unshifted_codepoint(plain);
    }
    encoder.set_options_from_terminal(terminal).set_macos_option_as_alt(OptionAsAlt::True).encode_to_vec(&event, out)
}

/// Whether the program gets keys with Command: only if it asked for Kitty's protocol. In other encodings such a key
/// would spoil the line at a prompt, and tmux turns it into Alt for the program inside. The terminal doesn't tell which
/// protocol is on, but in that one Escape isn't a single byte.
pub fn takes_command(encoder: &mut Encoder<'_>, terminal: &Terminal<'_>) -> Result<bool> {
    let mut bytes = vec![];
    let mut escape = Event::new()?;
    escape.set_key(key::Key::Escape).set_action(key::Action::Press);
    encoder.set_options_from_terminal(terminal).encode_to_vec(&escape, &mut bytes)?;
    Ok(bytes != b"\x1b")
}

/// Ghostty also names keys after the W3C `code` values, so most names are just the same.
fn named(code: &str) -> key::Key {
    macro_rules! translate {
        ($($same:ident)* $(, $from:ident => $to:ident)*) => {
            match code {
                $(stringify!($same) => key::Key::$same,)*
                $(stringify!($from) => key::Key::$to,)*
                _ => key::Key::Unidentified,
            }
        };
    }
    translate!(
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
        KeyS => S, KeyT => T, KeyU => U, KeyV => V, KeyW => W, KeyX => X, KeyY => Y, KeyZ => Z,
        SuperLeft => MetaLeft, SuperRight => MetaRight
    )
}

/// False for a modifier alone, or a key that goes up. Some programs ask for those too.
pub fn types(key: &Key) -> bool {
    let modifier = ["Shift", "Control", "Alt", "Super", "CapsLock"].iter().any(|name| key.code.starts_with(name));
    key.action != Action::Release && !modifier
}

/// Whether the program gets an Enter that sends something. With Shift, where a program can tell, or with Alt, it does
/// something else.
pub fn gives(key: &Key, bytes: &[u8]) -> bool {
    let plain = !(key.shift || key.ctrl || key.alt);
    key.action != Action::Release
        && (bytes == b"\r"
            || bytes == b"\n"
            || plain && !bytes.is_empty() && ["Enter", "NumpadEnter"].contains(&&*key.code))
}

/// Whether the key alone may answer a question: a letter, a number or Escape.
pub fn chooses(key: &Key) -> bool {
    key.action != Action::Release && (key.text.is_some() || key.code == "Escape" || lets_go(key))
}

/// Whether the key has a program stop what it does: Escape and Control C.
pub fn stops(key: &Key) -> bool {
    let is_escape = key.code == "Escape" && !(key.shift || key.ctrl || key.alt);
    key.action != Action::Release && (is_escape || key.ctrl && key.plain == Some('c'))
}

/// Whether the key drops the line that was being typed: Control C, D and U.
pub fn lets_go(key: &Key) -> bool {
    key.ctrl && key.plain.is_some_and(|plain| ['c', 'd', 'u'].contains(&plain))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn letter(plain: char, text: &str) -> Key {
        let code = format!("Key{}", plain.to_ascii_uppercase());
        Key { plain: Some(plain), text: Some(text.into()), ..named_key(&code) }
    }

    fn named_key(code: &str) -> Key {
        Key { code: code.into(), action: Action::Press, shift: false, ctrl: false, alt: false, plain: None, text: None }
    }

    /// What a program gets for `press` after it has printed `output`.
    fn sent_after(output: &[u8], press: Key) -> Vec<u8> {
        sent_with(false, output, press)
    }

    fn sent_with(command: bool, output: &[u8], press: Key) -> Vec<u8> {
        let mut terminal = Terminal::new(80, 24).unwrap();
        terminal.vt_write(output);
        let mut bytes = vec![];
        encode(&mut Encoder::new().unwrap(), &terminal, press, command, &mut bytes).unwrap();
        bytes
    }

    fn sent(press: Key) -> Vec<u8> {
        sent_after(b"", press)
    }

    #[test]
    fn text_goes_as_it_was_typed() {
        assert_eq!(sent(letter('a', "a")), b"a");
        assert_eq!(sent(Key { shift: true, ..letter('a', "A") }), b"A");
        assert_eq!(sent(Key { alt: true, ..letter('p', "p") }), b"\x1bp");
        assert_eq!(sent(letter('p', "π")), "π".as_bytes());
    }

    #[test]
    fn control_and_a_letter_make_a_control_code() {
        assert_eq!(sent(Key { ctrl: true, ..letter('c', "c") }), b"\x03");
        assert_eq!(sent(Key { ctrl: true, alt: true, ..letter('c', "c") }), b"\x1b\x03");
    }

    #[test]
    fn keys_without_text_have_sequences() {
        assert_eq!(sent(named_key("Enter")), b"\r");
        assert_eq!(sent(named_key("Backspace")), b"\x7f");
        assert_eq!(sent(named_key("ArrowUp")), b"\x1b[A");
        assert_eq!(sent(Key { shift: true, ..named_key("Tab") }), b"\x1b[Z");
        assert_eq!(sent(Key { ctrl: true, ..named_key("ArrowLeft") }), b"\x1b[1;5D");
        assert_eq!(sent(named_key("NoSuchKey")), b"");
    }

    #[test]
    fn a_program_can_ask_for_another_encoding() {
        assert_eq!(sent_after(b"\x1b[?1h", named_key("ArrowUp")), b"\x1bOA");
        assert_eq!(sent_after(b"\x1b[>1u", Key { ctrl: true, ..letter('i', "i") }), b"\x1b[105;5u");
        assert_eq!(sent_after(b"\x1b[>1u", Key { shift: true, ..named_key("Enter") }), b"\x1b[13;2u");
        // Claude Code asks for Shift+Enter in both ways that exist.
        let ask = b"\x1b[>5u\x1b[>4;2m";
        assert_eq!(sent_after(ask, Key { shift: true, ..named_key("Enter") }), b"\x1b[13;2u");
        // What tmux asks for with `extended-keys`.
        assert_eq!(sent_after(b"\x1b[>4;2m", Key { shift: true, ..named_key("Enter") }), b"\x1b[27;2;13~");
        assert_eq!(sent_after(b"\x1b[>4;2m", Key { shift: true, ..named_key("Tab") }), b"\x1b[27;2;9~");
    }

    #[test]
    fn an_enter_gives_something_to_do_unless_it_is_another_thing_there() {
        let gives_after = |output: &[u8], key: Key| gives(&key, &sent_after(output, key.clone()));
        for output in [&b""[..], b"\x1b[>1u", b"\x1b[>31u"] {
            assert!(gives_after(output, named_key("Enter")));
            assert!(!gives_after(output, Key { alt: true, ..named_key("Enter") }));
            assert!(!gives_after(output, letter('a', "a")));
        }
        let shifted = Key { shift: true, ..named_key("Enter") };
        assert!(!gives_after(b"\x1b[>1u", shifted), "a new line, in Claude Code");
        assert!(!gives_after(b"\x1b[>31u", Key { action: Action::Release, ..named_key("Enter") }));
    }

    #[test]
    fn command_is_only_for_the_programs_that_ask_for_it() {
        let takes = |output: &[u8]| {
            let mut terminal = Terminal::new(80, 24).unwrap();
            terminal.vt_write(output);
            takes_command(&mut Encoder::new().unwrap(), &terminal).unwrap()
        };
        for prompt in [&b""[..], b"\x1b[?1h\x1b=", b"\x1b[?2004h", b"\x1b[>4;2m", b"\x1b[>1u\x1b[<u"] {
            assert!(!takes(prompt), "{:?}", String::from_utf8_lossy(prompt));
        }
        assert!(takes(b"\x1b[>1u") && takes(b"\x1b[>31u"));
        assert_eq!(sent_with(true, b"\x1b[>1u", letter('s', "s")), b"\x1b[115;9u");
        assert_eq!(sent_with(true, b"\x1b[>1u", named_key("SuperLeft")), b"");
        assert_eq!(sent_with(true, b"\x1b[>8u", named_key("SuperLeft")), b"\x1b[57444;9u");
    }

    #[test]
    fn letting_go_of_a_key_says_nothing() {
        assert_eq!(sent(Key { action: Action::Release, text: None, ..letter('a', "a") }), b"");
    }
}
