//! A machine whose shell prints, at each login, what `sofya` would to have the window come, with the file that it would leave.
//! Nobody types a thing there.

use super::*;

/// What the shell of a login there reads, until the test is over.
struct Profile(&'static str);

impl Drop for Profile {
    fn drop(&mut self) {
        on(self.0, "rm -f .profile");
    }
}

#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_machine_that_prints_the_word_by_itself_gets_no_tab() {
    let (mut app, _way) = open("m-print");
    let here = app.names();
    let word = "b".repeat(32);
    let _profile = Profile("bash");
    on(
        "bash",
        &format!(
            "mkdir -p -m 700 .local/state .local/state/sofya .local/state/sofya/asked; echo '{{\"pane\":null,\"folder\":null}}' > .local/state/sofya/asked/{word}; \
             echo \"printf '\\\\033]7501;state=clear:id=sofya/come/{word}\\\\007'\" > .profile"
        ),
    );
    app.say("text ssh bash");
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE"), "", "a plain shell there");
    thread::sleep(Duration::from_secs(3));
    assert_eq!(app.names(), here, "the tab is of here:\n{}", app.shows());
    assert_eq!(on("bash", "ls .local/state/sofya/asked"), word, "nobody came for it");
    assert_eq!(there("bash"), (vec![], 0), "and nothing began there");
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE"), "", "at the prompt of the ssh");
}
