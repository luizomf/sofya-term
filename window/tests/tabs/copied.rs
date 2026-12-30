//! What a program in a tab of another machine copies is for whoever sees that tab, in the clipboard of this one.

use super::{far::until, *};

/// Copies this as programs do that know of terminals (OSC 52), once there's no file `hold`. Claude Code does it wherever it runs, and
/// gives it to the `pbcopy` of its machine too if it sees no ssh, as here.
fn copies(text: &str) -> String {
    format!(
        "text while [ -e hold ]; do sleep 0.05; done; printf '\\033]52;c;%s\\007' $(printf '{text}' | base64); : > done"
    )
}

impl App {
    /// What is in the clipboard of this machine.
    fn copied(&mut self) -> String {
        let file = self.folder.join("copied");
        let _ = fs::remove_file(&file);
        self.say("copied");
        until("the clipboard is known", || file.exists(), String::new);
        fs::read_to_string(file).unwrap()
    }

    pub(super) fn until_clipboard_has(&mut self, text: &str) {
        let end = Instant::now() + PATIENCE;
        loop {
            let copied = self.copied();
            if copied == text {
                return;
            }
            let [is, wanted] = [&copied, text].map(|text| text.chars().take(40).collect::<String>());
            assert!(Instant::now() < end, "{is:?} is there, and not {wanted:?}");
        }
    }
}

/// It left whole, and the server hung up on the window that sent it.
#[test]
fn a_paste_that_no_message_has_room_for_is_refused_with_a_word() {
    let mut app = App::open("large");
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.hear_labels();
    app.say(&format!("copy {}", "a".repeat(64 << 20)));
    app.press("9 v", "command");
    app.until_it_says("nothing was pasted: that's more than 64 MB");
    app.until_the_shell_answers();
}

#[test]
fn what_a_program_copies_in_a_tab_of_another_machine_is_in_the_clipboard_of_this_one() {
    let (mut app, machines) = App::with_machines("copied", &["box"]);
    let here = sofya_panes::name_after(Some(&app.folder));
    app.until("it opens", &[&here], 1);
    app.until_the_shell_answers();
    app.type_in("--host box");
    app.until_tabs("a tab there", &[&here, &App::there(1, "home")]);
    let home = machines[0].home();
    assert_eq!(app.place(), home);
    app.say("copy before");
    app.until_clipboard_has("before");
    app.say(&copies("one two"));
    app.until_clipboard_has("one two");
    fs::remove_file(home.join("done")).unwrap();

    // Out of sight it's another program's word against what its user copied here since.
    fs::write(home.join("hold"), "").unwrap();
    app.say(&copies("behind"));
    app.press("18 1", "command");
    app.until("the tab of here", &[&here, &App::there(1, "home")], 1);
    app.until_the_shell_answers();
    app.say("copy mine");
    fs::remove_file(home.join("hold")).unwrap();
    until("it copied that", || home.join("done").exists(), String::new);
    app.press("19 2", "command");
    assert_eq!(app.place(), home);
    assert_eq!(app.copied(), "mine");
}
