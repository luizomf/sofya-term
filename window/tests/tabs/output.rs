//! The key that copies what the last command printed. The clipboard is one of the test's own: see hide.m.

use super::{far::until, going::Frozen, *};

impl App {
    /// Has a file print what a shell that marks its commands does around one that prints this, of one line: more
    /// than that isn't pasted without a question.
    fn print_marked(&mut self, name: &str, text: &str) {
        let file = self.folder.join(name);
        fs::write(&file, format!("\x1b]133;A\x07\x1b]133;C\x07{text}\x1b]133;D;0\x07")).unwrap();
        self.say(&format!("text cat {}", file.display()));
        self.until_the_shell_answers();
    }

    /// Presses the key, and returns what's in the clipboard by the time that it has `wanted`.
    fn until_copied(&mut self, what: &str, wanted: &str) {
        static ASKED: AtomicU32 = AtomicU32::new(0);
        self.press("8 c", "shift+command");
        let file = self.folder.join(format!("pasted-{}", ASKED.fetch_add(1, Ordering::Relaxed)));
        self.say(&format!("text cat > {}", file.display()));
        until(what, || file.exists(), String::new);
        let said = || fs::read_to_string(&file).unwrap();
        until(
            what,
            || {
                self.press("9 v", "command");
                self.say("text ");
                thread::sleep(Duration::from_millis(50));
                said().contains(wanted)
            },
            said,
        );
        self.press("2 d", "control");
        self.until_the_shell_answers();
    }
}

#[test]
fn a_key_copies_what_the_last_command_printed() {
    let mut app = App::open("output");
    app.until("it opens", &[&sofya_panes::name_after(Some(&app.folder))], 1);
    app.until_the_shell_answers();
    app.say("copy before");
    app.until_copied("a shell that marks nothing leaves the clipboard as it was", "before");
    app.print_marked("two", "alpha beta\n");
    app.until_copied("all of it", "alpha beta");
    app.say("copy between");
    app.print_marked("none", "");
    app.until_copied("nothing to put in its place", "between");
}

#[test]
fn a_key_copies_it_from_another_machine_too() {
    let (mut app, machines) = App::with_machines("output-far", &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    assert_eq!(app.place(), machines[0].home());
    app.print_marked("two", "alpha beta\n");
    app.until_copied("all of it", "alpha beta");
}

/// Whoever has gone elsewhere may have copied something there by the time that a slow server answers.
#[test]
fn what_was_to_be_copied_is_not_once_its_user_went_to_another_tab() {
    let mut app = App::open("late");
    let first = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&first], 1);
    app.until_the_shell_answers();
    app.open_tab();
    app.until("two", &[&first, &format!("{first}-2")], 2);
    app.print_marked("late", "late\n");
    app.press("0 a", "command");
    app.say("copy before");
    let frozen = Frozen::new(&app, 2);
    for held in ["command", "shift+command"] {
        app.press("8 c", held);
    }
    app.press("18 1", "command");
    app.until_panes("both are there", &[1, 2]);
    until("in the first", || app.shown() == Some(1), String::new);
    drop(frozen);
    thread::sleep(Duration::from_millis(500));
    app.press("8 c", "command"); // nothing is selected here
    let file = app.write_down("kept");
    app.press("9 v", "command");
    app.say("text ");
    until("what was there is", || fs::read_to_string(&file).unwrap().contains('\n'), String::new);
    assert_eq!(fs::read_to_string(&file).unwrap(), "before\n");
}
