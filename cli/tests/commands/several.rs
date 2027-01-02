//! Whoever gave work to several windows sees all of them at one look, and hears of whichever ends first.

use super::*;

/// Asks something at its first line, and is done after the second.
const ASKS: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
say 'state=idle:app=agent'
read -r line; say 'state=blocked:kind=question:msg=d2hpY2ggb25l'
read -r line; say 'state=working'; sleep 0.5; say 'state=done'; sleep 60
"#;

impl Home {
    /// As many windows, each with a zsh that marks its commands.
    fn with_windows(name: &str, how_many: usize) -> Self {
        let home = Self::new(name);
        fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\n").unwrap();
        fs::write(home.folder.join("asks"), ASKS).unwrap();
        for _ in 0..how_many {
            home.with_zsh(&["new", "-dP", "-c", "/"]);
        }
        home
    }

    fn give_work(&self, pane: &str, line: &str) {
        let said = self.with_zsh(&["type", "-t", pane, "--enter", "--no-wait", line]);
        assert_eq!(said, (0, String::new()));
    }
}

#[test]
fn a_wait_for_several_ends_with_the_first_and_says_which() {
    let home = Home::with_windows("several", 4);
    home.give_work("%1", "sleep 60");
    home.give_work("%2", "sleep 1; (exit 3)");
    home.give_work("%3", "sleep 60");
    let wait = |panes: &[&str], more: &[&str]| {
        let mut line = vec!["wait-window"];
        line.extend(panes.iter().flat_map(|pane| ["-t", *pane]));
        line.extend_from_slice(more);
        home.with_zsh(&line)
    };
    assert_eq!(wait(&["%1", "%2", "%3"], &[]), (1, "%2 ended 3".into()), "with the exit code of that one");
    // It's still done. Whoever has seen to it leaves it out.
    assert_eq!(wait(&["%1", "%2", "%3"], &[]), (1, "%2 ended 3".into()));
    assert_eq!(wait(&["%1", "%3"], &["--timeout", "0.3"]), (124, "sofya: the time is up".into()));
    // Or it got something else to do.
    home.give_work("%2", "sleep 1");
    assert_eq!(wait(&["%1", "%2", "%3"], &[]), (0, "%2 ended 0".into()));
    home.give_work("%2", "sleep 1; echo it is rea''dy; sleep 60");
    assert_eq!(wait(&["%1", "%2", "%3"], &["--text", "it is ready"]), (0, "%2 found".into()));
    // An agent asks something, and is done after the answer.
    assert_eq!(
        home.with_zsh(&["type", "-t", "%4", "--enter", &format!("sh {}/asks", home.folder.display())]).1,
        "idle"
    );
    home.give_work("%4", "go");
    assert_eq!(wait(&["%1", "%4"], &[]), (1, "%4 blocked question which one".into()));
    home.with_zsh(&["send-keys", "-t", "%4", "this", "Enter"]);
    assert_eq!(wait(&["%1", "%4"], &[]), (0, "%4 done".into()), "never the question of before");
    // A window that closed with its command has ended too.
    let gone = home.with_zsh(&["new", "-dP", "-F", "#{pane_id}", "true"]).1;
    home.until("it's off the list", || home.panes().len() == 4);
    assert_eq!(wait(&["%1", &gone], &[]), (0, format!("{gone} ended 0")));
}

#[test]
fn a_wait_for_several_says_at_once_what_it_can_not_wait_for() {
    let home = Home::with_windows("several-not", 4);
    home.give_work("%1", "sleep 60");
    home.give_work("%2", "sleep 60");
    for (line, code, why) in [
        (&["-t", "%1", "-t", "%77"][..], 1, "%77"),
        (&["-t", "%1", "-t", "%3"], 1, "%3 is asleep"),
        (&["-t", "%1", "-t", "%4"], 1, "waits for itself"),
        (&["-t", "%1", "%2"], 2, "a -t of its own"),
        // Two names of one window. Each wait has a lock, and a second one of the same would never get it.
        (&["-t", "%2", "-t", "%1", "-t", "%2", "--timeout", "0.3"], 124, "the time is up"),
    ] {
        let began = Instant::now();
        let (was, said) = home.run_in(Some(4), &[&["wait-window"], line].concat()).unwrap_err();
        assert!(was == code && said.contains(why), "{line:?}: {was} {said}");
        assert!(began.elapsed() < Duration::from_secs(5), "{line:?}");
    }
}

#[test]
fn the_list_says_how_each_one_is() {
    let home = Home::with_windows("several-list", 4);
    home.give_work("%1", "sleep 60");
    assert_eq!(home.with_zsh(&["type", "-t", "%2", "--enter", "(exit 3)"]).1, "ended 3");
    home.with_zsh(&["rename-window", "-t", "%2", "two words"]);
    home.with_zsh(&["type", "-t", "%4", "--enter", &format!("sh {}/asks", home.folder.display())]);
    assert_eq!(home.with_zsh(&["type", "-t", "%4", "--enter", "go"]), (1, "blocked question which one".into()));
    home.until_a_command_runs("%1");
    let listed = home.run(&["list-windows", "-a"]).unwrap();
    let wanted = [
        (" %1 awake ", ": working"),
        (" %2 awake zsh ", " (two words): ended 3"),
        (" %3 asleep - ", "/"),
        (" %4 awake ", ": blocked question which one"),
    ];
    assert_eq!(listed.lines().count(), 4, "{listed}");
    for (line, (has, end)) in listed.lines().zip(wanted) {
        assert!(line.contains(has) && line.ends_with(end), "{line}");
    }
    assert_eq!(home.run(&["list-panes", "-a"]).unwrap(), listed);

    // A window of several says it of each, or whoever looks would miss one that asks.
    home.with_zsh(&["join-pane", "-s", "%4", "-t", "%2"]);
    home.with_zsh(&["join-pane", "-s", "%3", "-t", "%2"]);
    let listed = home.run(&["list-windows", "-a"]).unwrap();
    let line = listed.lines().nth(1).unwrap();
    assert!(line.contains(" %2 awake zsh "), "{line}");
    assert!(line.ends_with(" (two words) [3 panes]: %2 ended 3, %4 blocked question which one"), "{line}");
}

#[test]
fn the_help_of_a_command_comes_either_way() {
    let home = Home::new("several-help");
    let help = home.run(&["type", "--help"]).unwrap();
    assert!(help.starts_with("sofya type -t WINDOW"));
    assert_eq!(home.run(&["help", "type"]).unwrap(), help);
    assert_eq!(home.run(&["help", "lsw"]), home.run(&["list-windows", "--help"]), "by any of its names");
    assert_eq!(home.run(&["help"]), home.run(&["--help"]));
    let (code, why) = home.run(&["help", "copy-mode"]).unwrap_err();
    assert!(code == 2 && why.contains("there's no copy-mode here"), "{why}");
}
