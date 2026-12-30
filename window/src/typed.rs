//! Whether somebody typed the name of Sofya in a window, on a line that they sent a moment ago. What a program prints can ask for
//! anything, and only keys that were pressed here say that its user wanted it: see `app/come.rs`.

use std::{
    path::Path,
    time::{Duration, Instant},
};

use sofya_wire::{Action, Key, Request};

/// The command, however its file was reached.
const NAME: &str = "sofya";
/// The keys that send a line.
const ENTERS: [&str; 2] = ["Enter", "NumpadEnter"];
/// Of a line, in bytes. One that's longer had the name near its beginning, or it's of no use.
const LONGEST: usize = 512;
/// How long what was asked for by a line may take to come: a `sofya` at the end of an ssh waits less than this for its window.
const PATIENCE: Duration = Duration::from_secs(20);

/// What went to a program from the keyboard since the last Enter, and what that Enter sent.
pub struct Typed {
    /// None when it can't be told, as after an arrow, or a paste.
    line: Option<String>,
    /// When a line with the name on it was last sent, and which program had the keyboard then, where that can be told.
    named: Option<(Instant, Option<u32>)>,
    /// The last key is a part of something longer, as a letter is.
    goes_on: bool,
    /// That line asked for a window there, and for nothing that only a `sofya` can do.
    is_alone: bool,
}

impl Default for Typed {
    fn default() -> Self {
        Self { line: Some(String::new()), named: None, is_alone: false, goes_on: false }
    }
}

impl Typed {
    /// Takes note of what goes to the program, which `front` tells. Whether that sends a line that runs the command.
    pub fn note(&mut self, request: &Request, now: Instant, front: impl FnOnce() -> Option<u32>) -> bool {
        self.goes_on = goes_on(request).unwrap_or(self.goes_on);
        match request {
            Request::Text(text) if !text.contains(char::is_control) => self.add(text),
            // A clipboard has what any program put there.
            Request::Text(_) | Request::Paste(_) | Request::PasteAnyway(_) => self.line = None,
            Request::Key(key) if key.action != Action::Release => return self.press(key, now, front),
            _ => {}
        }
        false
    }

    /// Whether a line that was sent to the program `front` ran the command, a moment ago at most. What's typed after it changes
    /// nothing, as the answer takes its time. What's typed at a prompt of here is for a shell, and not for the ssh that comes later.
    pub fn named(&self, now: Instant, front: Option<u32>) -> bool {
        self.named.is_some_and(|(when, to)| to == front && now.saturating_duration_since(when) <= PATIENCE)
    }

    /// Whether its user is in the middle of something.
    pub const fn goes_on(&self) -> bool {
        self.goes_on
    }

    /// Whether the last of those lines asked for a window there, as `sofya` alone does. The others, such as `sofya ls`, have
    /// something else to do, which one that isn't there does nothing of.
    pub const fn is_alone(&self) -> bool {
        self.is_alone
    }

    fn add(&mut self, text: &str) {
        if let Some(line) = &mut self.line {
            line.push_str(text);
            if line.len() > LONGEST {
                self.line = None;
            }
        }
    }

    fn press(&mut self, key: &Key, now: Instant, front: impl FnOnce() -> Option<u32>) -> bool {
        let is_plain = !key.ctrl && !key.alt;
        match key.code.as_str() {
            "Enter" | "NumpadEnter" => {
                let line = self.line.replace(String::new());
                let mut asked = line.iter().flat_map(|line| given_in(line)).peekable();
                if asked.peek().is_some() {
                    self.is_alone = asked.all(|words| sofya_cli::goes_to_last(&words));
                    self.named = Some((now, front()));
                    return true;
                }
            }
            "KeyC" | "KeyU" if key.ctrl => self.line = Some(String::new()),
            // The line stays as it is: one clears the screen around it, and the other ends a shell only where there's none.
            "KeyL" | "KeyD" if key.ctrl && !key.alt => {}
            "Backspace" if is_plain => {
                self.line.as_mut().and_then(String::pop);
            }
            code if is_held(code) => {}
            _ => match &key.text {
                Some(text) if is_plain && !text.contains(char::is_control) => self.add(text),
                _ => self.line = None, // it may have brought back an older line, or moved in this one
            },
        }
        false
    }
}

/// Whether something comes after this, as far as anyone can tell. None if it says nothing of that: what completes a word, or moves in
/// a line, leaves its user where they were.
pub fn goes_on(request: &Request) -> Option<bool> {
    match request {
        // Its line breaks are only typed: a program that would run them asks first.
        Request::Paste(_) => Some(true),
        Request::Text(text) | Request::PasteAnyway(text) => Some(!text.ends_with(['\r', '\n'])),
        Request::Key(key) if key.action != Action::Release => {
            // With another key down, Enter is a line break for the agents.
            let is_plain = !key.ctrl && !key.alt;
            let ends = is_plain && !key.shift && ENTERS.contains(&key.code.as_str())
                || key.ctrl && ["KeyC", "KeyJ", "KeyM", "KeyU"].contains(&key.code.as_str());
            let is_letter = key.text.as_ref().is_some_and(|text| !text.contains(char::is_control));
            let edits = key.code.starts_with("Arrow") || key.code == "Backspace";
            if ends { Some(false) } else { (is_plain && (is_letter || edits)).then_some(true) }
        }
        _ => None,
    }
}

/// Whether a shell may run something by this. A paste asks first, where it could.
pub fn runs(request: &Request) -> bool {
    match request {
        Request::Text(text) | Request::PasteAnyway(text) => text.contains(['\r', '\n']),
        Request::Key(key) if key.action != Action::Release => {
            let code = key.code.as_str();
            ENTERS.contains(&code) || key.ctrl && ["KeyJ", "KeyM"].contains(&code)
        }
        _ => false,
    }
}

/// One that does nothing alone.
fn is_held(code: &str) -> bool {
    ["Shift", "Control", "Alt", "Meta", "CapsLock"].iter().any(|held| code.starts_with(held))
}

/// The words that a line gives to the command each time that it runs it, as a shell would read it: it's the first word of one of
/// its parts.
fn given_in(line: &str) -> impl Iterator<Item = Vec<&str>> {
    line.split(|one| ";&|()".contains(one)).filter_map(|part| {
        let mut words = part.split_whitespace();
        let name = Path::new(words.next()?).file_name()?;
        (name == NAME).then(|| words.collect())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(code: &str, text: Option<&str>, ctrl: bool) -> Request {
        let (action, text) = (Action::Press, text.map(Into::into));
        Request::Key(Key { code: code.into(), action, shift: false, ctrl, alt: false, plain: None, text })
    }

    fn changed(code: &str, change: impl FnOnce(&mut Key)) -> Request {
        let mut request = key(code, None, false);
        if let Request::Key(key) = &mut request {
            change(key);
        }
        request
    }

    fn letters(word: &str) -> Vec<Request> {
        word.chars().map(|one| key("KeyX", Some(&one.to_string()), false)).collect()
    }

    fn named_after(typed: &[Vec<Request>]) -> bool {
        let (mut all, now) = (Typed::default(), Instant::now());
        for request in typed.iter().flatten() {
            all.note(request, now, || Some(7));
        }
        all.named(now, Some(7))
    }

    #[test]
    fn only_a_line_that_was_typed_here_with_the_name_on_it_says_that_its_user_asked() {
        let enter = || vec![key("Enter", None, false)];
        let text = |text: &str| vec![Request::Text(text.into())];
        for line in
            ["sofya", " sofya ", "sofya attach -t garden", "cd deep; sofya", "cd deep&&sofya", "~/.local/bin/sofya new"]
        {
            assert!(named_after(&[letters(line), enter()]), "{line}");
            assert!(named_after(&[text(line), enter()]), "{line}");
        }
        assert!(named_after(&[letters("sofyaa"), vec![key("Backspace", None, false)], enter()]));
        assert!(named_after(&[letters("ls"), vec![key("KeyC", None, true)], letters("sofya"), enter()]));
        assert!(named_after(&[letters("ls"), enter(), letters("sofya"), enter()]));
        let control = |code: &str| vec![key(code, None, true)];
        assert!(named_after(&[control("KeyD"), letters("sofya"), enter()]), "that ended a shell, in the ssh");
        assert!(named_after(&[letters("so"), control("KeyL"), letters("fya"), enter()]), "the line is as it was");
        assert!(!named_after(&[vec![key("ArrowUp", None, false)], control("KeyL"), enter()]), "known or not");
        assert!(!named_after(&[letters("q"), letters("sofya"), enter()]), "a pager took that key, and only it knows");

        for line in [
            "",
            "ls",
            "sofya-server",
            "cat sofya.txt",
            "echo sofya",
            "printf ']7501;state=clear:id=sofya/come/a1'",
            "echo 'sofya'",
        ] {
            assert!(!named_after(&[letters(line), enter()]), "{line}");
        }
        assert!(!named_after(&[letters("sofya")]), "nobody pressed Enter");
        assert!(
            named_after(&[letters("sofya"), enter(), letters("ls"), enter()]),
            "typed while the answer was on its way"
        );
        assert!(!named_after(&[vec![Request::Paste("sofya".into())], enter()]), "a paste is what some program copied");
        assert!(!named_after(&[vec![Request::Paste("so".into())], letters("sofya"), enter()]));
        assert!(!named_after(&[vec![key("ArrowUp", None, false)], enter()]), "nobody knows which line that was");
        assert!(!named_after(&[letters("fya"), vec![key("Home", None, false)], letters("so"), enter()]));
        assert!(!named_after(&[letters("sofy"), vec![key("KeyA", Some("\u{1}"), true)], enter()]));
        assert!(!named_after(&[vec![Request::Text("a".repeat(LONGEST)), Request::Text(" sofya".into())], enter()]));
    }

    #[test]
    fn a_letter_is_followed_by_others_and_an_enter_ends_what_it_was() {
        let mut typed = Typed::default();
        let mut after = |request: Request| {
            typed.note(&request, Instant::now(), || None);
            typed.goes_on()
        };
        assert!(after(key("KeyA", Some("a"), false)));
        assert!(after(key("ShiftLeft", None, false)), "for the next letter");
        assert!(after(Request::Focus(false)), "which says nothing of it");
        assert!(!after(key("Enter", Some("\r"), false)));
        assert!(after(key("ArrowUp", None, false)), "a line of the history, to change");
        for (code, text, ctrl) in
            [("Tab", None, false), ("Home", None, false), ("Escape", None, false), ("KeyA", Some("a"), true)]
        {
            assert!(after(key(code, text, ctrl)), "{code} is in the middle of a line too");
        }
        assert!(after(changed("ArrowLeft", |key| key.alt = true)), "to the word before");
        assert!(after(changed("Enter", |key| key.shift = true)), "a line break, for an agent");
        assert!(!after(key("KeyC", Some("c"), true)));
        for (code, ctrl) in [("Tab", false), ("KeyF", true)] {
            assert!(!after(key(code, None, ctrl)), "{code} where nothing was typed may be a command of its user");
        }
        assert!(after(Request::Paste("one\n".into())), "which waits at the prompt");
        assert!(!after(Request::PasteAnyway("one\n".into())));
    }

    #[test]
    fn an_enter_runs_what_was_typed_however_it_is_written() {
        for request in [
            key("Enter", None, false),
            changed("Enter", |key| key.shift = true),
            key("NumpadEnter", None, false),
            key("KeyJ", Some("j"), true),
            Request::Text("ls\r".into()),
        ] {
            assert!(runs(&request), "{request:?}");
        }
        let up = changed("Enter", |key| key.action = Action::Release);
        for request in [key("KeyJ", Some("j"), false), Request::Paste("ls\n".into()), up] {
            assert!(!runs(&request), "{request:?}");
        }
    }

    #[test]
    fn a_line_with_something_else_to_do_asks_for_no_window() {
        let is_alone = |line: &str| {
            let mut typed = Typed::default();
            for request in [letters(line), vec![key("Enter", None, false)]].iter().flatten() {
                typed.note(request, Instant::now(), || Some(7));
            }
            typed.is_alone()
        };
        for line in ["sofya", "cd deep; sofya", "~/.local/bin/sofya", "sofya a", "sofya attach"] {
            assert!(is_alone(line), "{line}");
        }
        for line in
            ["sofya ls", "sofya lsw -a", "sofya kill-session -t home", "sofya attach -t notes", "sofya; sofya ls"]
        {
            assert!(!is_alone(line), "{line}");
        }
    }

    #[test]
    fn what_a_line_asked_for_has_to_come_soon_and_from_the_program_that_got_it() {
        let (mut typed, begun) = (Typed::default(), Instant::now());
        for request in [letters("sofya"), vec![key("Enter", None, false)]].iter().flatten() {
            typed.note(request, begun, || Some(7));
        }
        assert!(typed.named(begun + PATIENCE, Some(7)));
        assert!(!typed.named(begun + PATIENCE + Duration::from_millis(1), Some(7)));
        assert!(!typed.named(begun, Some(8)) && !typed.named(begun, None), "it was for a shell, and an ssh came after");
    }
}
