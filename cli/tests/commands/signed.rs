//! An agent that gets a message has to know that it isn't from its user, who may allow what no agent can.

use rustix::process::{Pid, Signal, kill_process};

use super::*;

/// An agent that writes down what it's told, and asks something when told to. As an agent does, it takes each key when
/// it comes: one that reads whole lines gets no text without its Enter.
const AGENT: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
stty -icanon min 1 time 0
say 'state=idle:app=agent'
while read -r line; do
  say 'state=working'; echo "$line" >> heard
  case "$line" in *ask) say 'state=blocked:kind=question' ;; *) say 'state=done' ;; esac
done
"#;
const TAG: &str = "[from the agent in %1, not from your user] ";

#[test]
fn only_what_an_agent_says_to_an_agent_has_its_name() {
    let home = Home::new("signed");
    fs::write(home.folder.join("agent"), AGENT).unwrap();
    for line in ["sh agent", "sh agent", "sleep 60"] {
        let pane = home.run(&["new", "-dP", "-F", "#{pane_id}", line]).unwrap();
        if line != "sleep 60" {
            home.until("an agent", || home.run(&["display", "-p", "-t", &pane, "#{pane_status}"]) == Ok("idle".into()));
        }
    }
    let say = |from: Option<u32>, line: &[&str]| {
        let _ = home.run_in(from, &[&["type", "-t", "%2", "--timeout", "20", "--enter"], line].concat());
        home.file("heard").lines().last().unwrap_or_default().to_owned()
    };
    assert_eq!(say(Some(1), &["fine by me"]), format!("{TAG}fine by me"));
    assert_eq!(say(Some(1), &["--untagged", "exit"]), "exit");
    // One that thinks that it has sent this would wait for good.
    let (code, why) = home.run_in(Some(1), &["type", "-t", "%2", "--no-wait", "over to you"]).unwrap_err();
    assert!(code == 2 && why.contains("--enter"), "{why}");
    let unsent = String::from_utf8(home.type_in(Some(1), &["type", "-t", "%2", "over to you"]).stderr).unwrap();
    assert!(unsent.contains("not sent yet: send-keys -t %2 Enter"), "{unsent}");
    home.run_in(Some(1), &["send-keys", "-t", "%2", "Enter"]).unwrap();
    home.until("the message", || home.file("heard").ends_with(&format!("{TAG}over to you\n")));
    // It would be no command after anything else.
    assert_eq!(say(Some(1), &["/clear"]), "/clear");
    assert_eq!(say(Some(1), &["/tmp/log has it"]), format!("{TAG}/tmp/log has it"));
    // Neither a shell nor whoever types outside of Sofya is an agent.
    assert_eq!(say(Some(3), &["from a shell"]), "from a shell");
    assert_eq!(say(None, &["from outside"]), "from outside");
    // Its own window hangs, and says nothing of it.
    let server = Pid::from_raw(home.list.process(1).unwrap().unwrap().try_into().unwrap()).unwrap();
    kill_process(server, Signal::STOP).unwrap();
    let said = say(Some(1), &["--no-wait", "are you there"]);
    let is_there = || home.file("heard").ends_with(&format!("{TAG}are you there\n"));
    let end = Instant::now() + PATIENCE;
    while !is_there() && Instant::now() < end {
        thread::sleep(Duration::from_millis(10));
    }
    kill_process(server, Signal::CONT).unwrap(); // even if a check failed
    assert!(is_there(), "{said}");
    // The answer to a question is a key or a word that it knows.
    assert_eq!(say(Some(1), &["ask"]), format!("{TAG}ask"));
    assert_eq!(say(Some(1), &["--anyway", "yes"]), "yes");
}

#[test]
fn a_command_for_a_shell_has_no_name_in_front() {
    let home = Home::new("signed-shell");
    fs::write(home.folder.join("agent"), AGENT).unwrap();
    fs::write(home.folder.join(".zshrc"), "unset HISTFILE\n").unwrap();
    home.with_zsh(&["new", "-d", "sh agent"]);
    home.with_zsh(&["new", "-d"]);
    home.until("an agent", || home.run(&["display", "-p", "-t", "%1", "#{pane_status}"]) == Ok("idle".into()));
    let mut command = home.command(Some(1), &["type", "-t", "%2", "--enter", "--timeout", "20", "echo hi > said"]);
    let Output { stdout, stderr, .. } = finish(command.env("SHELL", "/bin/zsh"));
    assert_eq!(stdout, b"ended 0\n", "{}", String::from_utf8_lossy(&stderr));
    assert_eq!(home.file("said"), "hi\n");
}
