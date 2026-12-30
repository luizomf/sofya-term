//! Somebody's draft in a program that has an input box of its own: what a command types waits for it, and only for it.

use super::*;

/// A program that draws its box as Claude Code does, and writes each message that it's sent to `sent`, with a `|` for a
/// line break. An Enter after a `\` breaks the line, after an `@` it completes a name, and after `/menu` it opens one,
/// which has the keyboard until an Escape. Control S sets the draft aside until the next message is sent.
const BOXED: &str = include_str!("boxed.zsh");

/// A window with that program, and somebody at it.
struct Boxed {
    home: Home,
    pane: u32,
    hand: Talk,
}

impl Boxed {
    fn new(name: &str, app: &str) -> Self {
        let home = Home::new(name);
        let script = BOXED.replace("APP", app).replace("RULE", &"─".repeat(SIZE.cols.into()));
        fs::write(home.folder.join("boxed"), script).unwrap();
        let pane = home.open(&["/bin/zsh", "-f", "boxed"]);
        let mut hand = home.talk(pane);
        hand.attach(SIZE);
        let boxed = Self { home, pane, hand };
        boxed.see("Try something");
        boxed
    }

    fn see(&self, text: &str) {
        self.home.wait_to_see(self.pane, text);
    }

    fn press(&mut self, keys: impl IntoIterator<Item = Key>) {
        keys.into_iter().for_each(|key| self.hand.ask(&Request::Key(key)));
    }

    /// As `type --enter --no-wait`, by somebody who waits this long.
    fn give(&self, text: &str, patience: u64) -> Reply {
        self.home.talk(self.pane).write(typing(text, patience))
    }

    /// It's held for longer than any key takes to show, and nothing is sent.
    fn is_held(&self) {
        let before = self.sent();
        assert_eq!(self.give("an agent's", 2000), Reply::Held);
        assert_eq!(self.sent(), before);
    }

    fn takes(&self, text: &str) {
        let reply = self.give(text, 10_000);
        assert!(matches!(reply, Reply::Typed(_)), "{reply:?}");
        self.wait_for_last(text);
    }

    fn wait_for_last(&self, text: &str) {
        let end = Instant::now() + PATIENCE;
        while self.sent().last().is_none_or(|last| last != text) {
            assert!(Instant::now() < end, "{text} was never sent, only {:?}", self.sent());
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn sent(&self) -> Vec<String> {
        let sent = fs::read_to_string(self.home.folder.join("sent")).unwrap_or_default();
        sent.lines().map(Into::into).collect()
    }
}

fn typing(text: &str, patience: u64) -> Typing {
    Typing { patience: Some(patience), awaited: false, ..line_of(text) }
}

fn letters(text: &str) -> impl Iterator<Item = Key> {
    text.chars().map(|letter| Key { code: String::new(), plain: Some(letter), text: Some(letter.into()), ..enter() })
}

fn named(code: &str) -> Key {
    Key { code: code.into(), ..enter() }
}

fn control(letter: char) -> Key {
    Key { code: format!("Key{}", letter.to_ascii_uppercase()), ctrl: true, plain: Some(letter), ..enter() }
}

/// The program that says who it is shows what's in its box, and in another only the keys tell.
#[test]
fn a_draft_with_a_broken_line_is_never_sent_with_what_a_command_types() {
    for (name, app) in [("broken", "claude-code"), ("keys", "another")] {
        let mut boxed = Boxed::new(name, app);
        boxed.press(letters("half \\").chain([enter()]));
        boxed.see("❯\u{a0}half\n");
        boxed.is_held();
        boxed.press(letters("a").chain([control('j')]));
        boxed.is_held();
        boxed.press(letters("line").chain([enter()]));
        boxed.wait_for_last("half |a|line");
        boxed.takes("an agent's");
        assert_eq!(boxed.sent(), ["half |a|line", "an agent's"], "{app}");
    }
}

#[test]
fn a_draft_is_still_there_after_an_enter_that_only_completed_it() {
    let mut boxed = Boxed::new("complete", "claude-code");
    boxed.press(letters("see @").chain([enter()]));
    boxed.see("see @file");
    boxed.is_held();
    boxed.press([enter()]);
    boxed.wait_for_last("see @file ");
    boxed.takes("an agent's");
}

#[test]
fn a_draft_that_was_erased_holds_nothing() {
    let mut boxed = Boxed::new("erased", "claude-code");
    boxed.press(letters("no"));
    boxed.see("❯\u{a0}no");
    boxed.press([named("Backspace"), named("Backspace")]);
    boxed.see("Try something");
    boxed.takes("an agent's");
    assert_eq!(boxed.sent(), ["an agent's"]);
}

#[test]
fn a_menu_gets_nothing_that_was_for_the_box() {
    let mut boxed = Boxed::new("menu", "claude-code");
    boxed.press(letters("/menu").chain([enter()]));
    boxed.see("Pick one");
    boxed.is_held();
    // As `send-keys 1`, which is for whatever is there.
    let answer = Typing { steps: vec![Step::Text("1".into())], anyway: true, ..typing("", 10_000) };
    assert!(matches!(boxed.home.talk(boxed.pane).write(answer), Reply::Typed(_)));
    boxed.wait_for_last("picked 1");
    boxed.press([named("Escape")]);
    boxed.takes("an agent's");
}

#[test]
fn what_a_command_left_in_the_box_is_for_another_to_go_on_with() {
    let mut boxed = Boxed::new("left-there", "claude-code");
    boxed.press(letters("mine").chain([enter()]));
    boxed.wait_for_last("mine");
    let part = Typing { steps: vec![Step::Paste("one ".into())], ..typing("", 10_000) };
    assert!(matches!(boxed.home.talk(boxed.pane).write(part), Reply::Typed(_)));
    boxed.see("❯\u{a0}one");
    assert!(matches!(boxed.give("two", 10_000), Reply::Typed(_)));
    boxed.wait_for_last("one two");
    boxed.takes("three");
}

#[test]
fn a_draft_that_comes_back_with_no_key_is_nobody_elses() {
    let mut boxed = Boxed::new("aside", "claude-code");
    boxed.press(letters("mine").chain([control('s')]));
    boxed.takes("an agent's");
    boxed.see("❯\u{a0}mine");
    boxed.is_held();
    boxed.press([enter()]);
    boxed.wait_for_last("mine");
    boxed.takes("another's");
}

fn keys(keys: impl IntoIterator<Item = Key>) -> Typing {
    let steps = keys.into_iter().map(Step::Key).collect();
    Typing { steps, patience: None, anyway: true, awaited: false }
}

/// As `send-keys Enter`, which has no text to wait with. It's still what answers a menu, and what sends a text that a command left.
#[test]
fn an_enter_by_itself_sends_no_draft_of_somebody_else() {
    let mut boxed = Boxed::new("enter", "claude-code");
    let presses = |boxed: &Boxed, them: &[Key]| boxed.home.talk(boxed.pane).write(keys(them.iter().cloned()));
    boxed.press(letters("mine"));
    assert_eq!(presses(&boxed, &[enter()]), Reply::Held, "it may have yet to show");
    boxed.see("❯\u{a0}mine");
    thread::sleep(Duration::from_millis(1200));
    for them in [&[enter()][..], &[named("ArrowUp"), enter()]] {
        assert_eq!(presses(&boxed, them), Reply::Held, "{them:?}");
    }
    // One that comes back when an agent's own message is sent is theirs too.
    assert!(matches!(presses(&boxed, &[control('s')]), Reply::Typed(_)));
    boxed.takes("an agent's");
    boxed.see("❯\u{a0}mine");
    assert_eq!(presses(&boxed, &[enter()]), Reply::Held);
    assert_eq!(boxed.sent(), ["an agent's"]);
    boxed.press([enter()]);
    boxed.wait_for_last("mine");

    let part = Typing { steps: vec![Step::Paste("one".into())], ..typing("", 10_000) };
    assert!(matches!(boxed.home.talk(boxed.pane).write(part), Reply::Typed(_)));
    boxed.see("❯\u{a0}one");
    assert!(matches!(presses(&boxed, &[enter()]), Reply::Typed(_)));
    boxed.wait_for_last("one");
    boxed.press(letters("/menu").chain([enter()]));
    boxed.see("Pick one");
    thread::sleep(Duration::from_millis(1200));
    assert!(matches!(presses(&boxed, &[enter()]), Reply::Typed(_)));
    boxed.wait_for_last("picked ");
}

/// Half of what somebody was about to run is no command of theirs.
#[test]
fn an_enter_by_itself_runs_no_line_that_somebody_began() {
    let home = Home::new("enter-shell");
    let pane = home.open(&[]);
    assert_eq!(home.talk(pane).give("true"), Stop::Ended(0));
    home.talk(pane).see_prompt();
    let mut hand = home.talk(pane);
    hand.attach(SIZE);
    hand.ask(&Request::Text("touch half".into()));
    home.wait_to_see(pane, "touch half");
    assert_eq!(home.talk(pane).write(keys([enter()])), Reply::Held);
    assert!(matches!(home.talk(pane).write(keys([control('c')])), Reply::Typed(_)), "which lets go of it");
    assert!(matches!(home.talk(pane).write(keys([enter()])), Reply::Typed(_)));
    assert_eq!(home.talk(pane).give("true"), Stop::Ended(0));
    assert!(!home.folder.join("half").exists());
}

/// Somebody has a line begun in a program that shows nothing of it, under a box that one before it drew.
#[test]
fn a_box_that_a_program_left_behind_says_nothing() {
    let home = Home::new("behind");
    let rule = "─".repeat(SIZE.cols.into());
    let script = format!(
        r#"set -m
        /bin/sh -c 'stty raw -echo; printf "\033]7501;state=idle:app=claude-code\a{rule}\r\n❯\302\240\r\n{rule}\033[A\033[3G"
        dd bs=1 count=1 2> /dev/null > gone'
        /bin/sh -c 'touch ready; cat > got'"#
    );
    let pane = home.open(&["/bin/sh", "-c", &script]);
    let mut hand = home.talk(pane);
    hand.attach(SIZE);
    home.wait_to_see(pane, "❯");
    hand.ask(&Request::Key(enter()));
    let end = Instant::now() + PATIENCE;
    while !home.folder.join("ready").exists() {
        assert!(Instant::now() < end, "the next one never began");
        thread::sleep(Duration::from_millis(10));
    }
    hand.ask(&Request::Text("half".into()));
    assert_eq!(home.talk(pane).write(typing("an agent's", 2000)), Reply::Held);
}

/// As in Python, which reads each key by itself and reports nothing.
#[test]
fn a_control_j_sends_the_line_in_a_program_that_is_no_agent() {
    let home = Home::new("plain-j");
    let pane = home.open(&["/bin/sh", "-c", "stty raw -echo; echo ready; cat"]);
    let mut hand = home.talk(pane);
    hand.attach(SIZE);
    home.wait_to_see(pane, "ready");
    hand.ask(&Request::Text("print".into()));
    assert_eq!(home.talk(pane).write(typing("an agent's", 100)), Reply::Held);
    hand.ask(&Request::Key(control('j')));
    let reply = home.talk(pane).write(typing("an agent's", 10_000));
    assert!(matches!(reply, Reply::Typed(_)), "{reply:?}");
}

/// It may be of a version that draws another box.
#[test]
fn a_program_that_never_showed_the_box_takes_what_is_typed() {
    let home = Home::new("boxless");
    fs::write(home.folder.join("agent"), AGENT.replace("app=agent", "app=claude-code")).unwrap();
    let pane = home.open(&["/bin/sh", "agent"]);
    let mut hand = home.talk(pane);
    hand.attach(SIZE);
    hand.ask(&Request::Text("tea?\r".into()));
    home.wait_to_see(pane, "answer to tea?");
    assert_eq!(home.talk(pane).give("milk"), Stop::Done(String::new()));
}
