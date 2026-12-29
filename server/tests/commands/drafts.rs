//! Somebody's draft in a program that has an input box of its own: what a command types waits for it, and only for it.

use super::*;

/// A program that draws its box as Claude Code does, and writes each message that it's sent to `sent`, with a `|` for a
/// line break. An Enter after a `\` breaks the line, after an `@` it completes a name, and after `/menu` it opens one,
/// which has the keyboard until an Escape. Control S sets the draft aside until the next message is sent.
const BOXED: &str = r#"
stty raw -echo
printf '\033[?2004h\033]7501;state=idle:app=APP\a\033]7501;state=done\a'
draft= menu= pastes= aside=
show() {
  local rows=${draft//$'\n'/$'\r\n  '}
  printf '\033[?2026h\033[H\033[J'
  if [[ -n $menu ]]; then
    printf 'RULE\r\n  Pick one\r\n  ❯ 1. This\033[?25l'
  elif [[ -n $draft ]]; then
    printf 'RULE\r\n❯\302\240%s\r\nRULE\033[A\033[%dG\033[?25h' $rows $(( ${#${draft##*$'\n'}} + 3 ))
  else
    printf 'RULE\r\n❯\302\240\033[2mTry something\033[m\r\nRULE\033[A\033[3G\033[?25h'
  fi
  printf '\033[?2026l'
}
show
while read -rsk 1 key; do
  if [[ $key == $'\033' ]]; then
    rest=
    while read -rsk 1 -t 0.05 key; do
      rest+=$key
      [[ $key == [a-zA-Z~] ]] && break
    done
    case $rest in
      '[200~') pastes=1 ;;
      '[201~') pastes= ;;
      '') menu= ;;
    esac
  elif [[ -n $menu ]]; then
    print -r -- "picked $key" >> sent
  elif [[ $key == $'\177' ]]; then
    draft=${draft%?}
  elif [[ $key == $'\023' ]]; then
    aside=$draft draft=
  elif [[ $key == $'\r' && -z $pastes ]]; then
    case $draft in
      *\\) draft=${draft%?}$'\n' ;;
      *@) draft+='file ' ;;
      /menu) menu=1 draft= ;;
      ?*) print -r -- ${draft//$'\n'/|} >> sent; draft=$aside aside= ;;
    esac
  else
    draft+=$key
  fi
  show
done
"#;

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
