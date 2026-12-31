//! The output of the last command, which a window copies for its user.

use super::*;

impl Talk {
    fn copy_output(&mut self) -> Result<String, String> {
        self.ask(&Request::Capture(Capture { part: Part::Output, joined: true, colored: false }));
        loop {
            match self.hear() {
                Reply::Captured { text, .. } => return Ok(text),
                Reply::Failed(why) => return Err(why),
                _ => {}
            }
        }
    }
}

/// To the first shell an ssh is one command, and all that was done in it is its output.
#[test]
fn a_shell_inside_that_marks_nothing_has_no_output_to_copy() {
    let home = Home::new("inside");
    let pane = home.open(&[]);
    let (mut talk, mut window) = (home.talk(pane), home.talk(pane));
    window.attach(SIZE);
    assert_eq!(talk.give("echo one; echo two"), Stop::Ended(0));
    assert_eq!(window.copy_output(), Ok("one\ntwo".into()));

    let run = |line: &str| Typing { awaited: false, ..line_of(line) };
    assert!(matches!(talk.write(run("echo so far; cat")), Reply::Typed(_)));
    home.wait_to_see(pane, "\nso far");
    assert_eq!(window.copy_output(), Ok("so far".into()), "it still runs");
    let end = Key { code: "KeyD".into(), ctrl: true, plain: Some('d'), text: Some("d".into()), ..enter() };
    assert!(matches!(talk.write(Typing { steps: vec![Step::Key(end)], ..run("") }), Reply::Typed(_)));
    assert_eq!(talk.stop(), Stop::Ended(0));

    assert!(matches!(talk.write(run("PS1='inside ' bash --norc --noprofile")), Reply::Typed(_)));
    home.wait_to_see(pane, "\ninside");
    let end = Instant::now() + PATIENCE;
    while window.copy_output().is_ok() {
        assert!(Instant::now() < end, "all that was done in there");
    }
    assert!(talk.capture(Part::Output).contains("inside"), "whoever asks from elsewhere knows what runs there");
}

/// Each clears the screen in a way of its own: a `clear` of a Mac, that of others, and one that comes in two reads.
#[test]
fn an_output_that_clears_the_screen_begins_again_at_its_top() {
    let home = Home::new("cleared");
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    let numbers = |from: u32| (from..=40).map(|number| number.to_string()).collect::<Vec<_>>().join("\n");
    for clear in [
        r"printf '\033[H\033[2J\033[3J'",
        r"printf '\033[H\033[J'",
        r"printf '\033[2J\033[H'",
        r"printf '\033[H\033['; sleep 0.2; printf '2J'",
    ] {
        assert_eq!(talk.give("seq 1 9"), Stop::Ended(0));
        assert_eq!(talk.give(&format!("echo gone; {clear}; seq 1 40")), Stop::Ended(0), "{clear}");
        assert_eq!(talk.capture(Part::Output).trim_end(), numbers(1), "{clear}");
        talk.ask(&Request::Wait(Until::Text("1\n2\n3\n".into())));
        let found = talk.hear();
        assert!(matches!(found, Reply::Waited { how: How::Appeared, .. }), "{clear}: {found:?}");
    }
    // What had scrolled away by then is still there, and only a part of the screen is no reason to begin again.
    assert_eq!(talk.give(r"seq 1 30; printf '\033[H\033[2J'; seq 1 40"), Stop::Ended(0));
    let all = talk.capture(Part::Output);
    assert!(all.starts_with("1\n2\n3\n4\n5\n6\n7\n") && all.trim_end().ends_with(&numbers(1)), "{all}");
    assert_eq!(talk.give(r"seq 1 40; printf '\033[J\033[2K'; echo end"), Stop::Ended(0));
    assert_eq!(talk.capture(Part::Output).trim_end(), format!("{}\nend", numbers(1)));
}
