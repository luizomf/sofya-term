//! What a window gets of the last command, for its user's clipboard.

use super::*;

impl Talk {
    /// What a window that shows it is told, among the screens.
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

/// To the shell that was opened, an ssh is a command like any other, and all that was done there is what it printed.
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
