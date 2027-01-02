//! What the commands say when the system has no files left for them.

use sofya_cli::{News, hear};

use super::*;

/// The same command, allowed to open only this many files.
fn with_files(files: u32, command: &Command) -> Command {
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", &format!(r#"ulimit -n {files}; exec "$@""#), "sh"]);
    shell.arg(command.get_program()).args(command.get_args()).current_dir(command.get_current_dir().unwrap());
    for (name, value) in command.get_envs() {
        match value {
            Some(value) => shell.env(name, value),
            None => shell.env_remove(name),
        };
    }
    shell
}

/// Three windows that run something, and one that sleeps.
fn home(name: &str) -> Home {
    let home = Home::new(name);
    for session in ["a", "b", "c"] {
        home.run(&["new", "-d", "-s", session, "sleep 1000"]).unwrap();
    }
    home.run(&["new", "-d", "-s", "d"]).unwrap();
    home
}

#[test]
fn a_window_that_cannot_be_looked_at_neither_sleeps_nor_is_to_be_ended() {
    let home = home("few");
    home.run(&["new", "-d", "-s", "over", "exit 0"]).unwrap();
    home.until("its end", || home.panes().len() == 4);
    let mut right = 0;
    for files in 4..=20 {
        for line in [
            &["list-windows", "-a"][..],
            &["ls"],
            &["kill-session", "-t", "nowhere"],
            &["renamew", "-t", "%4", "e"],
            &["wait-window", "-t", "%5"],
            &["display", "-p", "-t", "%1", "#{pane_asleep}#{window_asleep}"],
        ] {
            let Output { status, stdout, stderr } = finish(&mut with_files(files, &home.command(None, line)));
            let said = String::from_utf8([stdout, stderr].concat()).unwrap();
            assert!(!said.contains("kill-window") && !said.contains("damaged"), "{files}, {line:?}: {said}");
            if line[0] == "wait-window" && status.success() {
                assert_eq!(said, "ended 0\n", "with {files}");
            }
            // The command there ended well, but with no files nobody can know that.
            assert!(line[0] != "wait-window" || status.success() || said.contains("os error"), "{files}: {said}");
            if status.success() && line[0] == "list-windows" {
                assert_eq!(said.lines().filter(|line| line.contains(" awake ")).count(), 3, "with {files}: {said}");
                right += 1;
            }
            assert!(line[0] != "display" || !status.success() || said == "00\n", "with {files}: {said}");
            if status.success() && line[0] == "ls" {
                assert_eq!(said.matches(", 1 awake").count(), 3, "with {files}: {said}");
            }
        }
    }
    assert!(right > 0, "it never had enough");
    assert_eq!(home.panes().len(), 4);
}

#[test]
fn another_machine_never_hears_that_a_window_is_gone_or_asleep_for_want_of_a_file_here() {
    let home = home("relay-few");
    let mut told = 0;
    for files in 4..=24 {
        let mut relay = with_files(files, &home.command(None, &["relay"]));
        let relay = relay.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut relay = sofya_kernel::start(relay).unwrap();
        thread::sleep(Duration::from_millis(150));
        home.list.edit(1, |pane| pane.name = format!("with {files}")).unwrap();
        thread::sleep(Duration::from_millis(250));
        relay.kill().unwrap();
        let said = relay.wait_with_output().unwrap().stdout;
        let mut said = said.as_slice();
        while let Ok(News { windows, gone, .. }) = hear::<News>(&mut said) {
            told += 1;
            assert!(gone.is_empty(), "with {files}: {gone:?}");
            let asleep = windows.iter().filter(|window| !window.awake).map(|window| window.number);
            assert!(asleep.clone().all(|number| number == 4), "with {files}: {:?}", asleep.collect::<Vec<_>>());
        }
    }
    assert!(told > 0, "it never had enough");
}
