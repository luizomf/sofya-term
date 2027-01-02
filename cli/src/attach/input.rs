//! From the bytes that a terminal sends to what somebody did there: a key, a paste, the mouse. What it answers to our
//! questions comes in the same stream, and late: no such answer is ever taken for something typed.

use std::{
    mem,
    time::{Duration, Instant},
};

use sofya_wire::{Act, Action, Button, Key, Rgb};

/// How long an Escape waits for the rest of a sequence. What a terminal sends at once nearly always comes at once, and nobody
/// notices this in the key alone. A terminal that speaks Kitty's protocol has no such doubt.
const ESCAPE: Duration = Duration::from_millis(25);
/// The same for a sequence that has begun, which nobody types.
const REST: Duration = Duration::from_secs(2);
const BEGIN_PASTE: &[u8] = b"200";
const END_PASTE: &[u8] = b"\x1b[201~";
const ESC: u8 = 0x1b;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Input {
    /// With Command or without.
    Key(Key, bool),
    /// Characters that no key has by itself, as far as we know.
    Text(String),
    Paste(String),
    Mouse(Mouse),
    Focus(bool),
    Answer(Answer),
}

/// By cells, from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Mouse {
    pub act: Act,
    pub at: [u16; 2],
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

/// What the terminal says of itself.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Answer {
    /// It got as far as our question (DSR).
    Here,
    /// The same, by what every terminal answers (DA1).
    Attributes,
    /// Its name and version.
    Name(String),
    /// Of a mode, whether it's on, off, or something else, as the terminal puts it (DECRQM).
    Mode(u32, u32),
    /// It speaks Kitty's keyboard protocol.
    Keyboard,
    Foreground(Rgb),
    Background(Rgb),
    Cursor(Rgb),
    /// One of the 16 that have names.
    Color(usize, Rgb),
    /// The attributes that it has now, as it writes them (DECRQSS).
    Style(String),
    /// Of a cell, in pixels.
    Cell([u16; 2]),
    /// Its user went from dark to light, or back.
    Scheme,
}

/// What the start of some bytes is.
enum Step {
    /// So many of them, which may mean nothing.
    Took(usize, Vec<Input>),
    /// A paste begins after so many.
    Paste(usize),
    /// The rest has yet to come.
    Partial,
}

pub struct Parser {
    held: Vec<u8>,
    /// When the last of it came.
    since: Instant,
    /// What came so far of a paste.
    pasted: Option<Vec<u8>>,
    /// What Backspace sends, by the settings of the terminal. The other one of the two is Control H, or the like.
    erase: u8,
}

impl Parser {
    pub fn new(erase: u8) -> Self {
        Self { held: vec![], since: Instant::now(), pasted: None, erase }
    }

    pub fn feed(&mut self, bytes: &[u8], now: Instant) -> Vec<Input> {
        self.held.extend_from_slice(bytes);
        self.since = now;
        self.parse()
    }

    /// When what's held is to be taken as it is, if nothing more comes.
    pub fn due(&self) -> Option<Instant> {
        let waits = !self.held.is_empty() && self.pasted.is_none();
        waits.then(|| self.since + if self.held.len() <= 2 { ESCAPE } else { REST })
    }

    /// Takes it so, if it's time.
    pub fn expire(&mut self, now: Instant) -> Vec<Input> {
        if self.due().is_none_or(|due| due > now) {
            return vec![];
        }
        match mem::take(&mut self.held).as_slice() {
            [ESC] => vec![named("Escape")],
            [ESC, ESC] => vec![named("Escape"), named("Escape")],
            [ESC, byte] => character(char::from(*byte)).map(with_alt).into_iter().collect(),
            _ => vec![],
        }
    }

    fn parse(&mut self) -> Vec<Input> {
        let mut found = vec![];
        let mut at = 0;
        while at < self.held.len() {
            if let Some(pasted) = &mut self.pasted {
                // Its end may have begun in what came before this.
                let from = pasted.len().saturating_sub(END_PASTE.len());
                pasted.extend(self.held.drain(..).skip(at));
                at = 0;
                let Some(end) = find(&pasted[from..], END_PASTE).map(|end| from + end) else { return found };
                self.held = pasted.split_off(end + END_PASTE.len());
                pasted.truncate(end);
                let text = String::from_utf8_lossy(pasted).replace("\r\n", "\n").replace('\r', "\n");
                self.pasted = None;
                found.push(Input::Paste(text));
                continue;
            }
            match step(&self.held[at..], self.erase) {
                Step::Took(size, input) => {
                    at += size;
                    for one in input {
                        push(&mut found, one);
                    }
                }
                Step::Paste(size) => {
                    at += size;
                    self.pasted = Some(vec![]);
                }
                Step::Partial => break,
            }
        }
        self.held.drain(..at);
        found
    }
}

/// Letters that came together stay together.
fn push(found: &mut Vec<Input>, input: Input) {
    if let (Some(Input::Text(before)), Input::Text(text)) = (found.last_mut(), &input) {
        before.push_str(text);
    } else {
        found.push(input);
    }
}

fn find(bytes: &[u8], wanted: &[u8]) -> Option<usize> {
    bytes.windows(wanted.len()).position(|some| some == wanted)
}

fn step(bytes: &[u8], erase: u8) -> Step {
    let one = |input| Step::Took(1, vec![input]);
    match bytes {
        [] | [ESC] | [ESC, b'O' | ESC] => Step::Partial,
        [ESC, b'[', rest @ ..] => sequence(rest),
        [ESC, b'O', last, ..] => Step::Took(3, letter_key(*last).map(plain).into_iter().collect()),
        [ESC, b']' | b'P' | b'_' | b'^' | b'X', rest @ ..] => string(bytes[1], rest),
        // Only one Escape is the Alt of what follows. More of them are keys, or `step` would call itself once for each.
        [ESC, ESC, ESC, ..] => one(named("Escape")),
        [ESC, rest @ ..] => match step(rest, erase) {
            Step::Partial => Step::Partial,
            Step::Took(size, input) if input.iter().any(|input| matches!(input, Input::Key(..) | Input::Text(_))) => {
                Step::Took(size + 1, input.into_iter().map(with_alt).collect())
            }
            // An answer that came right after Escape has no Alt.
            Step::Took(..) | Step::Paste(_) => one(named("Escape")),
        },
        [byte, ..] if [erase, 0x7f].contains(byte) => one(named("Backspace")),
        [b'\r', ..] => one(named("Enter")),
        [b'\t', ..] => one(named("Tab")),
        [0, ..] => one(with_control(' ')),
        [byte @ 1..=26, ..] => one(with_control(char::from(byte + b'a' - 1))),
        [byte @ 28..=31, ..] => one(with_control(char::from(byte + b'\\' - 28))),
        _ => letter(bytes),
    }
}

/// A character of UTF-8.
fn letter(bytes: &[u8]) -> Step {
    let size = match bytes[0] {
        ..0x80 => 1,
        0xc2..=0xdf => 2,
        0xe0..=0xef => 3,
        0xf0..=0xf4 => 4,
        _ => return Step::Took(1, vec![]),
    };
    let whole = bytes.get(..size);
    // What isn't one can't be the start of one either.
    let is_broken = bytes.iter().take(size).skip(1).any(|byte| byte & 0xc0 != 0x80);
    match whole.map(str::from_utf8) {
        _ if is_broken => Step::Took(1, vec![]),
        None => Step::Partial,
        Some(text) => {
            let found = text.ok().and_then(|text| text.chars().next()).and_then(character);
            Step::Took(size, found.into_iter().collect())
        }
    }
}

/// What a key with this character says, where it's one. None for a control code.
fn character(letter: char) -> Option<Input> {
    if letter.is_control() {
        return None;
    }
    Some(if letter.is_ascii() { Input::Key(typed(letter), false) } else { Input::Text(letter.into()) })
}

/// Which key has a mark is known only for a keyboard that we don't know, and so it's its own.
fn typed(letter: char) -> Key {
    let plain = letter.to_ascii_lowercase();
    Key {
        code: code_of(plain),
        action: Action::Press,
        shift: letter != plain,
        ctrl: false,
        alt: false,
        plain: Some(plain),
        text: Some(letter.into()),
    }
}

fn code_of(plain: char) -> String {
    crate::keys::key(&format!("C-{plain}")).map_or_else(String::new, |key| key.code)
}

fn with_control(plain: char) -> Input {
    Input::Key(Key { ctrl: true, ..typed(plain) }, false)
}

fn key(code: &str) -> Key {
    Key { code: code.into(), action: Action::Press, shift: false, ctrl: false, alt: false, plain: None, text: None }
}

fn plain(code: &str) -> Input {
    Input::Key(key(code), false)
}

fn named(code: &str) -> Input {
    plain(code)
}

fn with_alt(input: Input) -> Input {
    match input {
        Input::Key(key, command) => Input::Key(Key { alt: true, ..key }, command),
        // One with an accent, on a keyboard that has it.
        Input::Text(text) => {
            let plain = text.chars().next();
            Input::Key(Key { alt: true, plain, text: Some(text), ..key("") }, false)
        }
        other => other,
    }
}

/// `ESC [ A`, and with `ESC O` too.
const fn letter_key(last: u8) -> Option<&'static str> {
    Some(match last {
        b'A' => "ArrowUp",
        b'B' => "ArrowDown",
        b'C' => "ArrowRight",
        b'D' => "ArrowLeft",
        b'E' => "Numpad5",
        b'F' => "End",
        b'H' => "Home",
        b'M' => "NumpadEnter",
        b'P' => "F1",
        b'Q' => "F2",
        b'R' => "F3",
        b'S' => "F4",
        _ => return None,
    })
}

/// `ESC [ 5 ~`.
const fn numbered_key(number: u32) -> Option<&'static str> {
    Some(match number {
        1 | 7 => "Home",
        2 => "Insert",
        3 => "Delete",
        4 | 8 => "End",
        5 => "PageUp",
        6 => "PageDown",
        11 => "F1",
        12 => "F2",
        13 => "F3",
        14 => "F4",
        15 => "F5",
        17 => "F6",
        18 => "F7",
        19 => "F8",
        20 => "F9",
        21 => "F10",
        23 => "F11",
        24 => "F12",
        25 => "F13",
        26 => "F14",
        28 => "F15",
        29 => "F16",
        31 => "F17",
        32 => "F18",
        33 => "F19",
        34 => "F20",
        _ => return None,
    })
}

/// Those of Kitty's protocol that have a number of their own and that a program may want.
const KEYPAD: [&str; 28] = [
    "Numpad0",
    "Numpad1",
    "Numpad2",
    "Numpad3",
    "Numpad4",
    "Numpad5",
    "Numpad6",
    "Numpad7",
    "Numpad8",
    "Numpad9",
    "NumpadDecimal",
    "NumpadDivide",
    "NumpadMultiply",
    "NumpadSubtract",
    "NumpadAdd",
    "NumpadEnter",
    "NumpadEqual",
    "NumpadComma",
    "ArrowLeft",
    "ArrowRight",
    "ArrowUp",
    "ArrowDown",
    "PageUp",
    "PageDown",
    "Home",
    "End",
    "Insert",
    "Delete",
];

/// By the number of a character, which other protocols give too.
fn coded_key(code: u32, shifted: Option<u32>, held: u32) -> Option<Key> {
    let index = |from: u32| usize::try_from(code.checked_sub(from)?).ok();
    Some(match code {
        9 => key("Tab"),
        13 => key("Enter"),
        27 => key("Escape"),
        127 => key("Backspace"),
        57376..=57383 => key(&format!("F{}", code - 57376 + 13)),
        57399..=57426 => key(KEYPAD.get(index(57399)?)?),
        57344..=63743 => return None, // nothing that types: a lock, the volume, Shift alone
        _ => {
            let plain = char::from_u32(code).filter(|letter| !letter.is_control())?;
            // Without the other one it's a guess, and only letters are sure.
            let shifted = shifted.and_then(char::from_u32).filter(|letter| !letter.is_control());
            let above = || plain.to_uppercase().next().filter(|_| plain.is_alphabetic()).unwrap_or(plain);
            let text = if held & SHIFT == 0 { plain } else { shifted.unwrap_or_else(above) };
            let lower = plain.to_lowercase().next().unwrap_or(plain);
            Key { plain: Some(lower), text: Some(text.into()), ..key(&code_of(lower)) }
        }
    })
}

const SHIFT: u32 = 1;
const ALT: u32 = 2;
const CONTROL: u32 = 4;
const COMMAND: u32 = 8;

/// `held` is as the terminal says it, one more than the sum.
fn hold(key: Key, held: u32) -> Input {
    let has = |modifier| held & modifier != 0;
    Input::Key(Key { shift: has(SHIFT), alt: has(ALT), ctrl: has(CONTROL), ..key }, has(COMMAND))
}

/// Its numbers, each with those that a colon ties to it.
fn numbers(parameters: &str) -> Vec<Vec<Option<u32>>> {
    parameters.split(';').map(|one| one.split(':').map(|number| number.parse().ok()).collect()).collect()
}

/// What comes after `ESC [`.
fn sequence(bytes: &[u8]) -> Step {
    const START: usize = 2;
    let Some(end) = bytes.iter().position(|byte| !(0x20..0x40).contains(byte)) else { return Step::Partial };
    let took = |more: usize, input: Option<Input>| Step::Took(START + end + 1 + more, input.into_iter().collect());
    let (parameters, last) = (str::from_utf8(&bytes[..end]).unwrap_or_default(), bytes[end]);
    if !(0x40..0x7f).contains(&last) {
        return Step::Took(START + end, vec![]); // cut in the middle, and that's the start of something else
    }
    match (parameters, last) {
        // The console of Linux has these for the first five.
        ("", b'[') => {
            let Some(letter) = bytes.get(end + 1) else { return Step::Partial };
            let number = letter.checked_sub(b'A').filter(|number| *number < 5);
            return took(1, number.map(|number| plain(&format!("F{}", number + 1))));
        }
        // The mouse, of a terminal that knows only the old way.
        ("", b'M') => {
            let Some([button, col, row]) = bytes.get(end + 1..end + 4) else { return Step::Partial };
            let [button, col, row] = [button, col, row].map(|byte| u32::from(byte.saturating_sub(32)));
            return took(3, mouse(button, [col, row], button & 3 != 3));
        }
        (_, b'~') if parameters.as_bytes() == BEGIN_PASTE => return Step::Paste(START + end + 1),
        _ => {}
    }
    let input = match parameters.as_bytes().first() {
        Some(b'<') => pointer(&parameters[1..], last),
        Some(b'?') => answer(&parameters[1..], last).map(Input::Answer),
        Some(b'>' | b'=') => None,
        _ => pressed(parameters, last),
    };
    took(0, input)
}

fn pressed(parameters: &str, last: u8) -> Option<Input> {
    let numbers = numbers(parameters);
    let number = |index: usize| numbers.get(index).and_then(|some| *some.first()?);
    let held = number(1).unwrap_or(1).saturating_sub(1);
    // Kitty's protocol says so of a key that's let go, and nobody asked for it.
    if numbers.get(1).is_some_and(|some| some.get(1) == Some(&Some(3))) {
        return None;
    }
    match last {
        b'I' if parameters.is_empty() => Some(Input::Focus(true)),
        b'O' if parameters.is_empty() => Some(Input::Focus(false)),
        b'n' if parameters == "0" => Some(Input::Answer(Answer::Here)),
        b'Z' => Some(hold(key("Tab"), held | SHIFT)),
        b'u' => {
            let shifted = numbers.first()?.get(1).copied().flatten();
            Some(hold(coded_key(number(0)?, shifted, held)?, held))
        }
        b'~' if number(0) == Some(27) => Some(hold(coded_key(number(2)?, None, held)?, held)),
        b'~' => Some(hold(key(numbered_key(number(0)?)?), held)),
        b't' if number(0) == Some(6) => {
            let size = [number(2)?, number(1)?].map(|size| u16::try_from(size).unwrap_or(0));
            size.iter().all(|size| (1..1000).contains(size)).then_some(Input::Answer(Answer::Cell(size)))
        }
        // This is also where a terminal says where its cursor is, which nobody asks.
        _ => Some(hold(key(letter_key(last)?), held)),
    }
}

fn pointer(parameters: &str, last: u8) -> Option<Input> {
    let mut numbers = parameters.split(';').map(|number| number.parse().ok());
    let (button, col, row) = (numbers.next()??, numbers.next()??, numbers.next()??);
    mouse(button, [col, row], last == b'M')
}

fn mouse(button: u32, at: [u32; 2], is_down: bool) -> Option<Input> {
    let named = match button & 3 {
        0 => Some(Button::Left),
        1 => Some(Button::Middle),
        2 => Some(Button::Right),
        _ => None,
    };
    let act = match (button & 64 != 0, button & 32 != 0) {
        (true, _) => match button & 3 {
            0 => Act::Wheel(-1),
            1 => Act::Wheel(1),
            2 => Act::Sideways(-1),
            _ => Act::Sideways(1),
        },
        _ if button & 128 != 0 => return None, // more buttons than the server knows
        (_, true) => Act::Move,
        _ if is_down => Act::Press(named?),
        // The old way doesn't say which.
        _ => Act::Release(named.unwrap_or(Button::Left)),
    };
    let at = at.map(|place| u16::try_from(place.saturating_sub(1)).unwrap_or(u16::MAX));
    Some(Input::Mouse(Mouse { act, at, shift: button & 4 != 0, alt: button & 8 != 0, ctrl: button & 16 != 0 }))
}

fn answer(parameters: &str, last: u8) -> Option<Answer> {
    match last {
        b'c' => Some(Answer::Attributes),
        b'u' => Some(Answer::Keyboard),
        b'n' if parameters.starts_with("997;") => Some(Answer::Scheme),
        b'y' => {
            let (mode, state) = parameters.trim_end_matches('$').split_once(';')?;
            Some(Answer::Mode(mode.parse().ok()?, state.parse().ok()?))
        }
        _ => None,
    }
}

/// What comes after `ESC ]` and the like, up to its end.
fn string(kind: u8, bytes: &[u8]) -> Step {
    const START: usize = 2;
    let Some(end) = bytes.iter().position(|byte| [ESC, 7].contains(byte)) else { return Step::Partial };
    let more = match (bytes[end], bytes.get(end + 1)) {
        (ESC, None) => return Step::Partial,
        (ESC, Some(b'\\')) => 2,
        (ESC, _) => return Step::Took(START + end, vec![]), // cut in the middle
        _ => 1,
    };
    let text = String::from_utf8_lossy(&bytes[..end]);
    let found = match kind {
        b']' => color(&text),
        b'P' => text
            .strip_prefix(">|")
            .map(|name| Answer::Name(name.into()))
            .or_else(|| text.strip_prefix("1$r").map(|style| Answer::Style(style.into()))),
        _ => None,
    };
    Step::Took(START + end + more, found.map(Input::Answer).into_iter().collect())
}

/// `11;rgb:1e1e/1e1e/2e2e`.
fn color(text: &str) -> Option<Answer> {
    let (what, color) = text.rsplit_once(';')?;
    let color = color.strip_prefix("rgb:").or_else(|| color.strip_prefix("rgba:"))?;
    let mut parts = color.split('/').map(|part| {
        let whole = u32::from_str_radix(part, 16).ok().filter(|_| part.len() <= 4)?;
        let most = 16_u32.pow(u32::try_from(part.len()).ok()?) - 1;
        u8::try_from((whole * 255 + most / 2) / most).ok()
    });
    let color = [parts.next()??, parts.next()??, parts.next()??];
    match what {
        "10" => Some(Answer::Foreground(color)),
        "11" => Some(Answer::Background(color)),
        "12" => Some(Answer::Cursor(color)),
        _ => {
            let index = what.strip_prefix("4;")?.parse().ok().filter(|index| *index < 16)?;
            Some(Answer::Color(index, color))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn came(bytes: &[u8]) -> Vec<Input> {
        Parser::new(0x7f).feed(bytes, Instant::now())
    }

    /// `C-M-KeyA:a`.
    fn say(input: &Input) -> String {
        let Input::Key(key, command) = input else { return format!("{input:?}") };
        let held = [("D-", *command), ("C-", key.ctrl), ("M-", key.alt), ("S-", key.shift)];
        let held: String = held.iter().filter(|(_, held)| *held).map(|(name, _)| *name).collect();
        format!("{held}{}:{}", key.code, key.text.as_deref().unwrap_or_default())
    }

    fn said(bytes: &[u8]) -> String {
        came(bytes).iter().map(say).collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn a_key_is_the_same_however_the_terminal_writes_it() {
        for (bytes, wanted) in [
            (&b"aZ1!"[..], "KeyA:a S-KeyZ:Z Digit1:1 :!"),
            (b"\r\t\x7f\x08", "Enter: Tab: Backspace: C-KeyH:h"),
            (b"\x03\x00\x1f", "C-KeyC:c C-Space:  C-:_"),
            (b"\x1b[A\x1bOB\x1b[1;5C\x1b[H", "ArrowUp: ArrowDown: C-ArrowRight: Home:"),
            (b"\x1b[3~\x1b[5;2~\x1b[15~\x1bOP\x1b[[B", "Delete: S-PageUp: F5: F1: F2:"),
            (b"\x1b[Z\x1b[27u\x1b[13;2u\x1b[27;2;13~", "S-Tab: Escape: S-Enter: S-Enter:"),
            (b"\x1ba\x1b\r\x1b\x7f\x1b\x1b[A\x1b\x01", "M-KeyA:a M-Enter: M-Backspace: M-ArrowUp: C-M-KeyA:a"),
            (b"\x1b[98;5u\x1b[97:65;2u\x1b[115;9u\x1b[97;69u", "C-KeyB:b S-KeyA:A D-KeyS:s C-KeyA:a"),
            (b"\x1b[57414u\x1b[57376u\x1b[57441u\x1b[97;1:3u", "NumpadEnter: F13:"),
        ] {
            assert_eq!(said(bytes), wanted, "{}", bytes.escape_ascii());
        }
        assert_eq!(came("olá 日".as_bytes())[2], Input::Text("á".into()));
        assert_eq!(said("\x1bé".as_bytes()), "M-:é");
        assert_eq!(Parser::new(8).feed(b"\x08", Instant::now()), [named("Backspace")], "some have that for it");
    }

    #[test]
    fn it_comes_out_the_same_in_whatever_pieces_it_came() {
        let bytes = "é日👋a\x1b[<0;3;4M\x1b[1;5A\x1b[200~x\r\ny\x1b[20\x1b[201~z\x1b]11;rgb:ffff/8080/0000\x1b\\\x1b[?1;2c\x1b[M #$q"
            .as_bytes();
        let whole = came(bytes);
        assert!(whole.contains(&Input::Paste("x\ny\u{1b}[20".into())), "{whole:?}");
        assert!(whole.contains(&Input::Answer(Answer::Background([255, 128, 0]))), "{whole:?}");
        for size in 1..bytes.len() {
            let mut parser = Parser::new(0x7f);
            let mut pieces = vec![];
            for piece in bytes.chunks(size) {
                for input in parser.feed(piece, Instant::now()) {
                    push(&mut pieces, input);
                }
            }
            assert_eq!(pieces, whole, "by {size}");
        }
    }

    #[test]
    fn an_escape_alone_waits_a_moment_and_what_was_cut_is_nothing() {
        let after = |bytes: &[u8], wait: Duration| {
            let (mut parser, now) = (Parser::new(0x7f), Instant::now());
            assert_eq!(parser.feed(bytes, now), []);
            parser.expire(now + wait).iter().map(say).collect::<Vec<_>>().join(" ")
        };
        assert_eq!(after(b"\x1b", ESCAPE / 2), "");
        assert_eq!(after(b"\x1b", ESCAPE), "Escape:");
        assert_eq!(after(b"\x1b\x1b", ESCAPE), "Escape: Escape:");
        assert_eq!(after(b"\x1b[", ESCAPE), "M-BracketLeft:[");
        assert_eq!(after(b"\x1b[1;", ESCAPE), "", "the rest may be on its way");
        assert_eq!(after(b"\x1b[1;", REST), "");
    }

    #[test]
    fn no_answer_is_taken_for_something_typed() {
        for bytes in [
            &b"\x1b[0n"[..],
            b"\x1b[?62;22c",
            b"\x1b[>41;380;0c",
            b"\x1b[?2026;2$y",
            b"\x1bP>|tmux 3.8a\x1b\\",
            b"\x1b]4;1;rgb:cd/00/00\x07",
            b"\x1bP1$r0;4:3m\x1b\\",
            b"\x1bP0+r\x1b\\",
            b"\x1b]52;c;aGk=\x07",
            b"\x1b_Gi=1;OK\x1b\\",
            b"\x1b[?997;1n",
            b"\x1b[6;34;15t",
            b"\x1b[?0u",
            b"\x1b[4;5t",
        ] {
            let came = came(bytes);
            assert!(came.iter().all(|input| matches!(input, Input::Answer(_))), "{}: {came:?}", bytes.escape_ascii());
        }
    }

    #[test]
    fn an_escape_right_before_an_answer_or_a_paste_is_not_lost() {
        assert_eq!(came(b"\x1b\x1b[0n"), [named("Escape"), Input::Answer(Answer::Here)]);
        assert_eq!(came(b"\x1b\x1b[200~x\x1b[201~"), [named("Escape"), Input::Paste("x".into())]);
        assert!(matches!(came(b"\x1b\x1b[<0;1;1M").as_slice(), [Input::Key(..), Input::Mouse(_)]));
    }

    #[test]
    fn the_mouse_is_where_it_is() {
        let mouse = |bytes| match came(bytes).as_slice() {
            [Input::Mouse(mouse)] => (mouse.act, mouse.at, mouse.ctrl),
            other => panic!("{other:?}"),
        };
        assert_eq!(mouse(b"\x1b[<0;1;1M"), (Act::Press(Button::Left), [0, 0], false));
        assert_eq!(mouse(b"\x1b[<2;300;9m"), (Act::Release(Button::Right), [299, 8], false));
        assert_eq!(mouse(b"\x1b[<35;5;6M"), (Act::Move, [4, 5], false));
        assert_eq!(mouse(b"\x1b[<80;5;6M"), (Act::Wheel(-1), [4, 5], true));
        assert_eq!(mouse(b"\x1b[<65;5;6M"), (Act::Wheel(1), [4, 5], false));
        assert_eq!(mouse(b"\x1b[M !!"), (Act::Press(Button::Left), [0, 0], false));
        assert_eq!(mouse(b"\x1b[M#!!"), (Act::Release(Button::Left), [0, 0], false));
    }

    /// A paste of megabytes comes in pieces of a few thousand bytes.
    #[test]
    fn a_large_paste_is_whole_and_takes_no_time() {
        let text = "a line of it\n".repeat(400_000);
        let bytes = format!("\x1b[200~{text}\x1b[201~");
        let (mut parser, started) = (Parser::new(0x7f), Instant::now());
        let came: Vec<_> = bytes.as_bytes().chunks(1000).flat_map(|piece| parser.feed(piece, Instant::now())).collect();
        assert_eq!(came, [Input::Paste(text)]);
        assert!(started.elapsed() < Duration::from_secs(3), "{:?}", started.elapsed());
    }

    /// A terminal that sent 25 KB of them ended this program: each was one more call inside the last.
    #[test]
    fn many_escapes_are_keys_and_no_deeper_than_two() {
        let mut parser = Parser::new(0x7f);
        let mut keys = 0;
        for some in vec![ESC; 1_000_000].chunks(4096) {
            let came = parser.feed(some, Instant::now());
            assert!(came.iter().all(|input| *input == named("Escape")));
            keys += came.len();
        }
        assert_eq!((keys, parser.held.len()), (999_998, 2), "the last two may begin something");
        assert_eq!(said(b"\x1b\x1b[A"), "M-ArrowUp:", "as the terminals that send Alt so");
        assert_eq!(came(b"\x1b\x1b\x1b[0n"), [named("Escape"), named("Escape"), Input::Answer(Answer::Here)]);
    }
}
