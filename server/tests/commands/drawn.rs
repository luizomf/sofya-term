//! Programs that draw their own screen and report nothing, as Gemini CLI does.

use super::*;

/// Draws a box at the bottom, and what was said above it, with the cursor always below the box. What it does for a line:
///
/// - `again`: all of that once more, as after a change of its size
/// - `fold`: shows the line neither in the box nor above it
/// - `think`: works for longer than it may be still, and shows that
/// - `hide`: the same, but it reads nothing meanwhile, as a shell at the other end of an ssh
/// - `pause`: the same, and shows nothing of it
/// - `late`: takes that long to draw anything at all
const DRAWS: &str = r#"
stty raw -echo
print -n "\e[?2004h"
all=""
box() { print -rn -- "> $1"; print -n "\r\na line below it\r\nand another\r\n"; }
over() { print -n "\e[3A\r\e[J"; }
say() { over; print -rn -- "$1"; print -n "\r\n"; all+="$1"$'\r\n'; box ""; }
box ""
while true; do
  line=""
  while read -rk 1 key && [[ $key != [$'\r\n'] ]]; do
    line+=$key
    [[ $line == *fold* ]] && shown="a line" || shown=${line//$'\e'/^}
    over; box "$shown"
  done
  [[ $line == *late* ]] && sleep 6
  line=${${line#$'\e[200~'}%$'\e[201~'} # the marks of a paste
  say "you: ${shown//(\^\[20[01]\~)/}"
  sleep 0.3
  case $line in
    again) print -n "\e[2J\e[3J\e[H"; print -rn -- "$all"; box ""; say "drawn" ;;
    think) for step in 1 2 3 4 5 6 7; do over; box "$step"; sleep 1; done; say "thought" ;;
    pause) sleep 7; say "paused" ;;
    hide) print -n "\e[?2004l"; sleep 7; print -n "\e[?2004h"; say "hidden" ;;
    *) say "Hello from nobody" ;;
  esac
done
"#;

fn draws(home: &Home) -> u32 {
    fs::write(home.folder.join("draws"), DRAWS).unwrap();
    let pane = home.open(&["/bin/zsh", "-f", "draws"]);
    home.wait_to_see(pane, "and another");
    pane
}

impl Talk {
    fn only_type(&mut self, line: &str) {
        let typed = self.write(Typing { awaited: false, ..line_of(line) });
        assert!(matches!(typed, Reply::Typed(_)), "{line}: {typed:?}");
    }

    fn type_and_find(&mut self, line: &str, text: &str) -> String {
        self.only_type(line);
        self.ask(&Request::Wait(Until::Text(text.into())));
        let found = self.hear();
        assert!(matches!(found, Reply::Waited { how: How::Appeared, .. }), "{line}: {found:?}");
        self.capture(Part::Rows([None, None]))
    }

    fn is_told_quiet(&mut self) -> String {
        self.ask(&Request::Wait(Until::Stop));
        let how = self.hear();
        assert!(matches!(how, Reply::Waited { how: How::Quiet, .. }), "{how:?}");
        self.capture(Part::Rows([None, None]))
    }

    fn hears_nothing(&mut self, time: Duration) {
        self.stream.set_read_timeout(Some(time)).unwrap();
        assert!(self.inbox.fill(&mut self.stream).is_err());
    }
}

#[test]
fn an_answer_drawn_above_the_cursor_is_found_and_an_older_one_is_not() {
    let home = Home::new("drawn");
    let pane = draws(&home);
    let mut talk = home.talk(pane);
    let count = |screen: &str| screen.matches("Hello from").count();
    for time in 1..=12 {
        let screen = talk.type_and_find("say it", "Hello from");
        assert_eq!(count(&screen), time, "{screen}");
    }
    let screen = talk.type_and_find("say Hello from me", "Hello from");
    assert_eq!(count(&screen), 14, "what was typed is no answer: {screen}");
    let screen = talk.type_and_find("fold Hello from me", "Hello from");
    assert_eq!(count(&screen), 15, "nor is it missed where that isn't shown: {screen}");
    let letter = Typing { steps: vec![Step::Text("x".into())], awaited: false, ..line_of("") };
    assert!(matches!(talk.write(letter), Reply::Typed(_)));
    talk.ask(&Request::Wait(Until::Text("Hello from".into())));
    assert!(matches!(talk.hear(), Reply::Waited { how: How::Appeared, .. }), "since the last Enter, not the last key");
    let mut talk = home.talk(draws(&home));
    talk.type_and_find("say it", "Hello from");
    talk.type_and_find("again", "drawn");
    talk.ask(&Request::Wait(Until::Text("Hello from".into())));
    talk.hears_nothing(Duration::from_millis(500)); // they were only drawn once more
}

#[test]
fn a_program_that_reports_nothing_is_quiet_once_it_draws_nothing_more() {
    let home = Home::new("quiet");
    let quiet = |line: &str, last: &str| {
        let mut talk = home.talk(draws(&home));
        talk.only_type(line);
        let screen = talk.is_told_quiet();
        assert!(screen.contains(last), "{line} wasn't over: {screen}");
    };
    thread::scope(|scope| {
        for (line, last) in [("say it", "Hello from"), ("think", "thought"), ("hide", "hidden"), ("late", "Hello from")]
        {
            let quiet = &quiet;
            scope.spawn(move || quiet(line, last));
        }
        scope.spawn(|| {
            let mut talk = home.talk(draws(&home));
            talk.type_and_find("pause", "paused"); // whoever waits for a text has said what ends it
        });
        scope.spawn(|| {
            let pane = draws(&home);
            let mut older = Talk { stream: home.list.knock(pane).unwrap().unwrap(), inbox: Inbox::default() };
            older.ask(&Request::Hello(QUIET - 1));
            older.only_type("say it");
            older.ask(&Request::Wait(Until::Stop));
            older.hears_nothing(Duration::from_secs(7)); // it wouldn't know what that means
        });
    });
}

/// An ssh or an editor may be open where somebody thinks there's a shell, or a program may ask whether to delete it all.
#[test]
fn a_program_that_reports_nothing_gets_nothing_from_who_may_take_it_for_a_shell() {
    let home = Home::new("quiet-open");
    let pane = draws(&home);
    let mut talk = home.talk(pane);
    let told = talk.write(line_of("say it"));
    assert!(matches!(&told, Reply::Failed(why) if why.contains("--enter --no-wait")), "{told:?}");
    let screen = talk.capture(Part::Rows([None, None]));
    assert!(!screen.contains("you:"), "{screen}");
}

/// Some put the cursor in their box, above the end of what they show.
#[test]
fn what_a_program_shows_below_its_cursor_is_found_too() {
    let home = Home::new("below");
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    talk.type_and_find(r"printf 'one\r\n> \r\ntw''o\033[2A'; sleep 3", "two");
}

/// It reads whole lines, as a `cat` or a question of `git` does, and only the mode of an earlier program is still on.
#[test]
fn one_that_reads_whole_lines_is_not_taken_for_one_that_draws() {
    let home = Home::new("quiet-lines");
    let pane = home.open(&["/bin/sh", "-c", r"printf '\033[?2004hthere'; cat"]);
    home.wait_to_see(pane, "there");
    assert!(matches!(home.talk(pane).write(line_of("say it")), Reply::Failed(_)));
}

#[test]
fn what_a_command_prints_is_found_though_it_cleared_more_of_the_same() {
    let home = Home::new("cleared");
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    assert_eq!(talk.give("echo one; echo one; echo one"), Stop::Ended(0));
    thread::sleep(Duration::from_millis(500)); // until its editor reads the keys one by one
    talk.type_and_find(r"printf '\033[H\033[2J\033[3J'; echo on''e; sleep 3", "one");
}

/// Somebody may wait for the end of an editor, or of an agent, that they opened there.
#[test]
fn a_command_of_a_shell_is_never_quiet() {
    let home = Home::new("never-quiet");
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    assert_eq!(
        talk.give(r"stty raw; printf '\033[?2004h'; /bin/sleep 6; printf '\033[?2004l'; (exit 4)"),
        Stop::Ended(4)
    );
    fs::write(home.folder.join("draws"), DRAWS).unwrap();
    assert!(matches!(talk.write(line_of("zsh -f draws")), Reply::Typed(_)));
    talk.ask(&Request::Wait(Until::Stop));
    home.wait_to_see(pane, "and another");
    let mut other = home.talk(pane);
    other.only_type("say it");
    other.is_told_quiet();
    talk.hears_nothing(Duration::from_secs(1)); // that wasn't its work
}

/// Its editor reads keys as an agent does, but it's no program that went quiet.
#[test]
fn a_shell_that_marks_nothing_says_so_at_once() {
    let home = Home::new("unmarked");
    fs::write(home.folder.join(".profile"), "PS1='\\[\\e[?2004h\\]ready> '\n").unwrap(); // as newer ones ask for
    let pane = home.open_in("/bin/sh", &[], &[]);
    home.wait_to_see(pane, "ready>");
    let mut talk = home.talk(pane);
    let steps = line_of("echo the''re").steps.into_iter();
    let steps = steps.map(|step| if let Step::Paste(text) = step { Step::Text(text) } else { step }).collect();
    assert!(matches!(talk.write(Typing { steps, awaited: false, ..line_of("") }), Reply::Typed(_)));
    home.wait_to_see(pane, "there");
    talk.ask(&Request::Wait(Until::Stop));
    talk.stream.set_read_timeout(Some(Duration::from_secs(4))).unwrap();
    let told = talk.hear();
    assert!(matches!(told, Reply::Failed(_)), "{told:?}");
}
