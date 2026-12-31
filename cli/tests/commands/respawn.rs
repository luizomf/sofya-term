//! `respawn-window`: a new shell in the same window.

use super::*;

impl Home {
    fn with_a_shell(name: &str) -> Self {
        let home = Self::new(name);
        fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\n").unwrap();
        fs::create_dir(home.folder.join("work")).unwrap();
        assert_eq!(home.with_zsh(&["new", "-dP", "-s", "a", "-n", "code", "-F", "#{pane_id}"]).1, "%1");
        assert_eq!(home.with_zsh(&["type", "-t", "%1", "--enter", "cd work"]).1, "ended 0");
        home
    }

    /// Waits until the window has another server, with a shell in it.
    fn until_another(&self, before: Option<u32>) {
        let shell = || {
            self.list
                .process(1)
                .unwrap()
                .filter(|now| Some(*now) != before)
                .and_then(|server| sofya_kernel::child(server).unwrap())
        };
        self.until("another shell", || shell().is_some());
        let panes = self.panes();
        assert_eq!((panes.len(), panes[0].number, names(&panes)), (1, 1, vec!["a:code".into()]));
        let work = self.folder.join("work");
        self.until("the same folder", || shell().and_then(sofya_kernel::cwd).as_ref() == Some(&work));
    }
}

#[test]
fn a_window_gets_another_shell_in_its_place() {
    let home = Home::with_a_shell("respawn");
    let before = home.list.process(1).unwrap();
    // A hook before the prompt, as many people have, keeps the shell busy only for a moment.
    assert_eq!(home.with_zsh(&["type", "-t", "%1", "--enter", "precmd() { sleep 0.5 }"]).1, "ended 0");
    assert_eq!(home.with_zsh(&["respawn-window", "-t", "%1"]), (0, String::new()));
    home.until_another(before);
    let before = home.list.process(1).unwrap();
    home.run(&["sleep-window", "-t", "%1"]).unwrap();
    assert_eq!(home.with_zsh(&["respawnp", "-t", "a:code"]), (0, String::new()), "one that sleeps wakes");
    home.until_another(before);
}

#[test]
fn what_runs_in_a_window_holds_it_unless_it_is_told_to_end() {
    let home = Home::with_a_shell("respawn-busy");
    let before = home.list.process(1).unwrap();
    for line in ["sleep 100", "sleep 100 & cat"] {
        home.with_zsh(&["type", "-t", "%1", "--enter", "--no-wait", line]);
        home.until_a_command_runs("%1");
        let (code, why) = home.run(&["respawn-window", "-t", "%1"]).unwrap_err();
        assert!(code == 1 && why.contains("something runs in %1: -k"), "{code}: {why}");
        assert_eq!(home.list.process(1).unwrap(), before);
        home.with_zsh(&["send-keys", "-t", "%1", "C-c"]);
        home.with_zsh(&["wait-window", "-t", "%1"]);
    }
    // The command is over, and what it left in the background still runs.
    let (code, why) = home.run(&["respawn-window", "-t", "%1"]).unwrap_err();
    assert!(code == 1 && why.contains("-k"), "{code}: {why}");
    assert_eq!(home.with_zsh(&["respawn-window", "-k", "-t", "%1"]), (0, String::new()));
    home.until_another(before);
}

/// The command ends with the shell where it was typed, before the new one starts.
#[test]
fn a_window_gets_another_shell_by_what_is_typed_in_it() {
    let home = Home::with_a_shell("respawn-own");
    let sofya = env!("CARGO_BIN_EXE_sofya-cli");
    let types = |line: &str| home.with_zsh(&["type", "-t", "%1", "--enter", "--no-wait", line]);
    let script = home.folder.join("again");
    fs::write(&script, format!("{sofya} respawn-window")).unwrap();
    for line in [format!("{sofya} respawn-window"), format!("zsh -f {}", script.display())] {
        let before = home.list.process(1).unwrap();
        types(&line);
        home.until_another(before);
        home.until("a prompt", || home.with_zsh(&["type", "-t", "%1", "--enter", "true"]).1 == "ended 0");
    }
    // Refused while something runs in the background.
    let before = home.list.process(1).unwrap();
    let said = home.folder.join("said");
    types(&format!("sleep 100 & {sofya} respawn-window 2> {}", said.display()));
    home.until("why not", || home.file("said").contains("something runs in %1"));
    // Refused from inside a program, such as an editor with a text that isn't saved.
    fs::write(&said, "").unwrap();
    home.with_zsh(&["type", "-t", "%1", "--enter", "kill %1; wait"]);
    types(&format!("awk 'BEGIN {{ system(\"{sofya} respawn-window 2> {}\"); print 6 * 7; getline }}'", said.display()));
    // awk ignores Ctrl+C while the command that it runs goes on, so this waits for what it prints after that.
    home.until("why not from there", || home.run(&["capture-pane", "-p", "-t", "%1"]).unwrap().contains("\n42"));
    assert!(home.file("said").contains("something runs in %1"));
    assert_eq!(home.list.process(1).unwrap(), before);
    home.with_zsh(&["send-keys", "-t", "%1", "C-c"]);
    home.with_zsh(&["wait-window", "-t", "%1"]);
    types(&format!("{sofya} respawn-window -k"));
    home.until_another(before);
}
