//! Whether somebody has just typed `sofya` in a pane and sent that line. A program can print a request for anything,
//! and only keys that were pressed here prove that its user wanted it: see `app/come.rs`.

use std::{
    mem,
    path::Path,
    time::{Duration, Instant},
};

use sofya_wire::{Action, Key, Request};

/// The command, whatever the path to it.
const NAME: &str = "sofya";
const ENTERS: [&str; 2] = ["Enter", "NumpadEnter"];
/// What begins another part of a line, for a shell.
const DIVIDERS: &str = ";&|()";
/// The most of a line to keep, in bytes. In a longer one the name was near its beginning, or it doesn't matter.
const LONGEST: usize = 512;
/// How long a request may take to come after the line. A `sofya` at the end of an ssh waits less than this for its
/// window.
const PATIENCE: Duration = Duration::from_secs(20);

/// What was typed since the last Enter, and what that Enter sent.
pub struct Typed {
    /// None if it isn't known, as after an arrow or a paste.
    line: Option<String>,
    /// When a line with the command was last sent, and the process in front at that time, if it's known.
    named: Option<(Instant, Option<u32>)>,
    /// The last key begins or continues something, as a letter does.
    goes_on: bool,
    /// That line only asked for a window, and not for something that only `sofya` can do.
    is_alone: bool,
    /// The quote that the last line left open, which the next one goes on in. Only that one: what looks like a quote
    /// may be an apostrophe for a program that is no shell, and would have no end.
    open: Option<char>,
}

impl Default for Typed {
    fn default() -> Self {
        Self { line: Some(String::new()), named: None, is_alone: false, goes_on: false, open: None }
    }
}

impl Typed {
    /// Notes a request on its way to the program. `front` gives the process in front. Returns whether this sends a line
    /// that runs the command.
    pub fn note(&mut self, request: &Request, now: Instant, front: impl FnOnce() -> Option<u32>) -> bool {
        self.goes_on = goes_on(request).unwrap_or(self.goes_on);
        match request {
            Request::Text(text) if !text.contains(char::is_control) => self.add(text),
            // Any program may have put this into the clipboard.
            Request::Text(_) | Request::Paste(_) | Request::PasteAnyway(_) => self.line = None,
            Request::Key(key) if key.action != Action::Release => return self.press(key, now, front),
            _ => {}
        }
        false
    }

    /// Whether a line that was sent to the process `front` has just run the command. What is typed after it doesn't
    /// matter, since the answer takes a while. A line that went to a local shell doesn't count for an ssh that started
    /// later.
    pub fn named(&self, now: Instant, front: Option<u32>) -> bool {
        self.named.is_some_and(|(when, to)| to == front && now.saturating_duration_since(when) <= PATIENCE)
    }

    pub const fn goes_on(&self) -> bool {
        self.goes_on
    }

    /// Whether the last such line only asked for a window, as `sofya` alone does. A command such as `sofya ls` does
    /// something else, which a machine without Sofya can't do.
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
                // After a line that nobody knows, neither is what was open.
                let before = self.open.take();
                let (parts, open) = line.as_deref().map_or((vec![], None), |line| parts(line, before));
                self.open = open.filter(|_| before.is_none());
                let mut asked = parts.into_iter().filter_map(given).peekable();
                if asked.peek().is_some() {
                    self.is_alone = asked.all(|words| sofya_cli::goes_to_last(&words));
                    self.named = Some((now, front()));
                    return true;
                }
            }
            "KeyC" if key.ctrl => (self.line, self.open) = (Some(String::new()), None),
            "KeyU" if key.ctrl => self.line = Some(String::new()),
            // The line stays: Control L only clears the screen around it, and Control D only ends a shell if the line
            // is empty.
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

/// Whether its user will go on after this. None if it doesn't tell, as a key that completes a word or moves the cursor.
pub fn goes_on(request: &Request) -> Option<bool> {
    match request {
        // Its line breaks are only typed. If the program would run them, Sofya asks first.
        Request::Paste(_) => Some(true),
        Request::Text(text) | Request::PasteAnyway(text) => Some(!text.ends_with(['\r', '\n'])),
        Request::Key(key) if key.action != Action::Release => {
            // With a modifier, agents take Enter for a line break.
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

/// Whether a shell may run something because of this. For a paste that could, Sofya asks first.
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

/// Whether a key does nothing alone.
fn is_held(code: &str) -> bool {
    ["Shift", "Control", "Alt", "Meta", "CapsLock"].iter().any(|held| code.starts_with(held))
}

/// The arguments of the command, if this part of a line runs it. As in a shell, it has to be the first word. One with
/// a `=` gives a variable a value, whatever comes after it.
fn given(part: &str) -> Option<Vec<&str>> {
    let mut words = part.split_whitespace();
    let first = words.next().filter(|first| !first.contains('='))?;
    (Path::new(first).file_name()? == NAME).then(|| words.collect())
}

/// The parts of a line that a shell runs each by itself, and the quote that it leaves open for the next line, after
/// the one that the line before left. What is between quotes or after a `\` divides nothing: the message of a commit may
/// have the name after a bracket, and runs nothing. Neither does the list that a variable gets, nor what comes after a
/// `#`.
fn parts(line: &str, mut quote: Option<char>) -> (Vec<&str>, Option<char>) {
    let (mut parts, mut start, mut is_escaped, mut before) = (vec![], 0, false, ' ');
    for (at, one) in line.char_indices() {
        let after = mem::replace(&mut before, one);
        if mem::take(&mut is_escaped) {
            continue;
        }
        match quote {
            None | Some('"') if one == '\\' => is_escaped = true,
            None if one == '\'' || one == '"' => quote = Some(one),
            None if one == '(' && after == '=' => quote = Some(')'),
            Some(open) if open == one => quote = None,
            None if one == '#' && (after.is_whitespace() || DIVIDERS.contains(after)) => {
                parts.push(line.get(start..at).unwrap_or_default());
                return (parts, None);
            }
            None if DIVIDERS.contains(one) => {
                parts.push(line.get(start..at).unwrap_or_default());
                start = at + one.len_utf8();
            }
            _ => {}
        }
    }
    // Until that quote ends, a shell runs nothing of this line.
    if quote.is_none() {
        parts.push(line.get(start..).unwrap_or_default());
    }
    (if quote.is_none() { parts } else { vec![] }, quote.filter(|quote| *quote != ')'))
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

    /// A line may have the name where a shell runs nothing: inside quotes, after what would divide a line outside them.
    #[test]
    fn a_line_that_only_has_the_name_after_a_bracket_inside_quotes_is_no_request() {
        let enter = || vec![key("Enter", None, false)];
        for line in
            [r#"git commit -m "fix(sofya): a typo""#, r#"echo "see; sofya""#, "grep -r 'a|sofya' .", r"echo a\;sofya"]
        {
            assert!(!named_after(&[letters(line), enter()]), "{line}");
        }
        assert!(named_after(&[letters(r#"echo "a;b"; sofya ls"#), enter()]), "after the quotes it runs");
        for line in ["ls # x; sofya", "echo a;# note; sofya", "a=(sofya b)", "x=/usr/bin/sofya", r#"sofya; echo "and"#]
        {
            assert!(!named_after(&[letters(line), enter()]), "{line}");
        }
        let message = [letters(r#"git commit -m "a title"#), enter(), letters(r#"fix(sofya): a typo""#), enter()];
        assert!(!named_after(&message), "the quote of the first line is still open in the second");
        let after = [letters(r#"echo "a"#), enter(), letters(r#"b"; sofya"#), enter()];
        assert!(named_after(&after), "and once it's closed, a shell runs what comes");
        let gone = [letters(r#"echo "a"#), vec![key("KeyC", None, true)], letters("sofya"), enter()];
        assert!(named_after(&gone), "Control C leaves no quote open");
        let said = [letters("it's fine"), enter(), letters("sofya"), enter()];
        assert!(!named_after(&said), "that may be inside the quote");
        let again = [letters("it's fine"), enter(), letters("sofya"), enter(), letters("sofya"), enter()];
        assert!(named_after(&again), "but an apostrophe for an agent leaves no quote open for good");
    }
}
