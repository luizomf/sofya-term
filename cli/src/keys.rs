//! Keys by the names that tmux gives them: `Enter`, `C-c`, `M-Left`, `BSpace`.

use sofya_wire::{Action, Key};

/// With the W3C `code` of each.
const NAMES: [(&str, &str); 25] = [
    ("Enter", "Enter"),
    ("Escape", "Escape"),
    ("Esc", "Escape"),
    ("Tab", "Tab"),
    ("BSpace", "Backspace"),
    ("Backspace", "Backspace"),
    ("Up", "ArrowUp"),
    ("Down", "ArrowDown"),
    ("Left", "ArrowLeft"),
    ("Right", "ArrowRight"),
    ("Home", "Home"),
    ("End", "End"),
    ("PageUp", "PageUp"),
    ("PgUp", "PageUp"),
    ("PPage", "PageUp"),
    ("PageDown", "PageDown"),
    ("PgDn", "PageDown"),
    ("NPage", "PageDown"),
    ("IC", "Insert"),
    ("Insert", "Insert"),
    ("DC", "Delete"),
    ("Delete", "Delete"),
    ("KPEnter", "NumpadEnter"),
    ("Return", "Enter"),
    ("CR", "Enter"),
];

/// Where a US keyboard has the characters that aren't letters or digits.
const MARKS: [(char, &str); 12] = [
    (' ', "Space"),
    ('[', "BracketLeft"),
    (']', "BracketRight"),
    ('\\', "Backslash"),
    ('/', "Slash"),
    ('-', "Minus"),
    ('=', "Equal"),
    (',', "Comma"),
    ('.', "Period"),
    (';', "Semicolon"),
    ('\'', "Quote"),
    ('`', "Backquote"),
];

/// None if it isn't the name of a key, and so is text to type.
pub fn key(word: &str) -> Option<Key> {
    let mut key = Key {
        code: String::new(),
        action: Action::Press,
        shift: false,
        ctrl: false,
        alt: false,
        plain: None,
        text: None,
    };
    let mut rest = word;
    // The last mark is the key itself, as in `C--`.
    while let Some((modifier, more)) = rest.split_at_checked(2).filter(|(_, more)| !more.is_empty()) {
        match modifier {
            "C-" | "c-" => key.ctrl = true,
            "M-" | "m-" => key.alt = true,
            "S-" | "s-" => key.shift = true,
            _ => break,
        }
        rest = more;
    }
    if let Some(letter) = rest.strip_prefix('^').filter(|letter| letter.chars().count() == 1) {
        (key.ctrl, rest) = (true, letter);
    }
    let named = |name: &str| rest.eq_ignore_ascii_case(name);
    if named("BTab") {
        key.shift = true;
        key.code = "Tab".into();
    } else if named("Space") {
        character(&mut key, ' ')?;
    } else if let Some((_, code)) = NAMES.iter().find(|(name, _)| named(name)) {
        key.code = (*code).into();
    } else if is_function_key(rest) {
        key.code = rest.to_ascii_uppercase();
    } else {
        let mut letters = rest.chars();
        let letter = letters.next().filter(|_| letters.next().is_none() && (key.ctrl || key.alt || key.shift))?;
        character(&mut key, letter)?;
    }
    Some(key)
}

fn is_function_key(name: &str) -> bool {
    let number = name.strip_prefix(['F', 'f']).filter(|number| !number.starts_with(['0', '+']));
    number.and_then(|number| number.parse().ok()).is_some_and(|number: u8| (1..=20).contains(&number))
}

fn character(key: &mut Key, letter: char) -> Option<()> {
    let plain = letter.to_ascii_lowercase();
    key.code = match plain {
        'a'..='z' => format!("Key{}", plain.to_ascii_uppercase()),
        '0'..='9' => format!("Digit{plain}"),
        _ => MARKS.iter().find(|(mark, _)| *mark == plain)?.1.into(),
    };
    // With Control, a capital is only another way to write the letter: `C-C` is `C-c`.
    key.shift |= letter != plain && !key.ctrl;
    key.plain = Some(plain);
    let typed = if key.shift { plain.to_ascii_uppercase() } else { plain };
    key.text = Some(typed.into());
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_has_the_name_that_tmux_gives_it() {
        let said = |word: &str| {
            key(word).map(|key| {
                let held = [("C-", key.ctrl), ("M-", key.alt), ("S-", key.shift)];
                let held: String = held.iter().filter(|(_, held)| *held).map(|(name, _)| *name).collect();
                format!("{held}{}", key.code)
            })
        };
        for (word, wanted) in [
            ("Enter", "Enter"),
            ("enter", "Enter"),
            ("C-c", "C-KeyC"),
            ("C-C", "C-KeyC"),
            ("^C", "C-KeyC"),
            ("M-x", "M-KeyX"),
            ("M-X", "M-S-KeyX"),
            ("C-M-Left", "C-M-ArrowLeft"),
            ("S-Up", "S-ArrowUp"),
            ("BTab", "S-Tab"),
            ("BSpace", "Backspace"),
            ("Space", "Space"),
            ("C-Space", "C-Space"),
            ("C--", "C-Minus"),
            ("C-\\", "C-Backslash"),
            ("F12", "F12"),
        ] {
            assert_eq!(said(word).as_deref(), Some(wanted), "{word}");
        }
        for word in ["", "a", "ls", "C-", "C-ab", "F0", "F21", "F+1", "-", "^", "é", "Enter ", "just test"] {
            assert_eq!(said(word), None, "{word:?} is typed as it is");
        }
    }
}
