//! The same steps in `tmux attach`, for whoever comes from there: the same keys lead to the same screens.

use std::process::Command as Plain;

use super::{programs::found, *};

/// One tmux of its own, gone with this.
struct Tmux(PathBuf);

impl Tmux {
    fn new(home: &Home, program: &str) -> Self {
        let tmux = Self(home.folder.join("tmux"));
        let mut begin = Plain::new("tmux");
        begin.arg("-S").arg(&tmux.0).args(["-f", "/dev/null", "-u"]);
        // With no row of its own, which is what the other doesn't have. And with no wait for what may follow an Escape.
        begin.args(["start-server", ";", "set", "-g", "status", "off", ";", "set", "-g", "base-index", "1"]);
        begin.args([";", "set", "-g", "renumber-windows", "on", ";", "set", "-s", "escape-time", "0"]);
        begin.args([";", "new-session", "-d", "-s", "a", program]);
        begin.current_dir(&home.folder).env("HOME", &home.folder).env("SHELL", "/bin/sh");
        begin.env_remove("TMUX").env_remove("ENV");
        assert!(begin.status().unwrap().success());
        tmux
    }

    fn says(&self, line: &[&str]) -> String {
        let said = Plain::new("tmux").arg("-S").arg(&self.0).args(line).output().unwrap();
        String::from_utf8(said.stdout).unwrap()
    }
}

impl Drop for Tmux {
    fn drop(&mut self) {
        self.says(&["kill-server"]);
    }
}

#[test]
fn the_steps_of_tmux_lead_to_the_same_screens() {
    let Some(()) = found("tmux") else { return };
    let home = Home::new("tmux");
    fs::write(
        home.folder.join("page"),
        "\x1b[1;31mred\x1b[0m \x1b[7mover\x1b[0m \x1b[4;32mline\x1b[0m ação 日本 👋\r\n",
    )
    .unwrap();
    fs::write(home.folder.join(".profile"), "PS1='$ '").unwrap(); // both begin a shell as a login does
    let program = "cat page; exec cat";
    let tmux = Tmux::new(&home, program);
    home.open("a", &["/bin/sh", "-c", program]);
    let mut theirs =
        home.type_in("tmux", &["-S", tmux.0.to_str().unwrap(), "-u", "attach", "-t", "a"], SIZE, |command| command);
    theirs.see("red over line");
    let mut ours = home.attach("a", SIZE);
    for (keys, wanted) in [
        ("", "red over line"),
        ("typed ção\r", "typed ção\ntyped ção"),
        ("\x02c", "$"),
        ("echo s''econd\r", "second"),
        ("\x02p", "red over"),
        ("\x02n", "second"),
        ("\x02l", "red over"),
        ("\x02c", "$"),
        ("echo t''hird\r", "third"),
        ("\x022", "second"),
        ("\x02l", "third"),
        ("exit\r", "second"),
        ("\x02&y", "red over"),
        ("\x02\x02\r", "^B"),
    ] {
        for outer in [&mut theirs, &mut ours] {
            // It asks the next question once the one before is answered, as somebody's fingers do.
            let (first, answer) = keys.strip_suffix("&y").map_or((keys, ""), |key| (key, "y"));
            outer.say(first.as_bytes());
            if !answer.is_empty() {
                outer.say(b"&");
                outer.until("a question", |outer| {
                    outer.text().contains("kill-window") || outer.text().contains("y ends")
                });
                outer.say(answer.as_bytes());
            }
            outer.see(wanted);
            outer.settle();
        }
        let differences = ours.emulator.see().compare(&theirs.emulator.see());
        assert!(
            differences.is_empty(),
            "{}: {}\n{}\n---\n{}",
            keys.escape_debug(),
            differences.join("\n"),
            ours.text(),
            theirs.text()
        );
    }
    for outer in [&mut theirs, &mut ours] {
        outer.resize([50, 12]);
        outer.settle();
    }
    assert_eq!(ours.text(), theirs.text(), "after another size");
    for outer in [&mut theirs, &mut ours] {
        outer.say(b"\x02d");
        assert_eq!(outer.end(), Some(0));
        outer.check_clean("leaving");
    }
    assert_eq!(tmux.says(&["list-windows", "-F", "#{window_index}"]), "1\n", "both go on, with one window");
    assert_eq!(home.list.read().unwrap().len(), 1);
}
