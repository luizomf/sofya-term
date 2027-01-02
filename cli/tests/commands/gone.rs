//! Writing to an agent that isn't there any more. The shell that it left would run each word.

use rustix::process::{Pid, Signal, kill_process};

use super::*;

/// An agent, by what it reports. It says which process it is.
const AGENT: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
echo $$ > process
say 'state=idle:app=agent'
while read -r line; do
  [ "$line" = quit ] && exit
  say 'state=working'; sleep 0.4; echo "$line" >> heard; say 'state=done'
done
"#;
const MESSAGE: &str = "Looks good. Now run `touch ran; echo it did` and say what it printed.";

impl Home {
    fn with_an_agent(name: &str) -> Self {
        Self::with_an_agent_and(name, "")
    }

    /// The same, where the shell of the user has this too.
    fn with_an_agent_and(name: &str, more: &str) -> Self {
        let home = Self::new(name);
        fs::write(home.folder.join(".zshrc"), format!("PS1='%% '\nunset HISTFILE\npi() {{ return 1 }}\n{more}"))
            .unwrap();
        fs::write(home.folder.join("agent"), AGENT).unwrap();
        assert_eq!(home.with_zsh(&["new", "-dP", "-F", "#{pane_id}"]), (0, "%1".into()));
        home
    }

    fn type_there(&self, line: &[&str]) -> (i32, String) {
        self.with_zsh(&[&["type", "-t", "%1", "--timeout", "20", "--enter"], line].concat())
    }

    fn begin(&self) {
        assert_eq!(self.type_there(&["sh agent"]), (0, "idle".into()));
    }

    fn end_the_agent(&self) {
        let agent = Pid::from_raw(self.file("process").trim().parse().unwrap()).unwrap();
        kill_process(agent, Signal::KILL).unwrap();
        // On a busy machine it goes on for a moment, and is as idle as it was.
        self.until("the end of the agent", || sofya_kernel::all_ended(agent.as_raw_nonzero().get().unsigned_abs()));
    }

    fn kill_the_agent(&self) {
        self.end_the_agent();
        assert_eq!(self.with_zsh(&["wait-window", "-t", "%1"]), (1, "ended 137".into()));
    }

    /// Both ways, since `--no-wait` once said that it went well.
    fn is_refused(&self, words: &str) {
        for more in [&[MESSAGE][..], &["--no-wait", MESSAGE], &["--anyway", MESSAGE]] {
            let (code, why) = self.type_there(more);
            assert!(code == 1 && why.starts_with("sofya: nothing was typed: ") && why.contains(words), "{code}: {why}");
            assert!(why.contains("--shell"), "with the way out: {why}");
        }
        assert!(!self.folder.join("ran").exists());
    }
}

#[test]
fn nothing_is_said_to_an_agent_that_died_until_it_is_meant_for_the_shell() {
    let home = Home::with_an_agent("gone-died");
    home.begin();
    assert_eq!(home.type_there(&["one"]), (0, "done".into()));
    home.kill_the_agent();
    home.is_refused("isn't in %1 any more. The last command there ended with 137");
    // Somebody else uses that shell meanwhile, and whoever wrote to the agent still doesn't know.
    home.with_zsh(&["send-keys", "-t", "%1", "true", "Enter"]);
    home.is_refused("isn't in %1 any more");
    assert_eq!(home.type_there(&["--shell", "touch meant"]), (0, "ended 0".into()));
    assert_eq!(home.type_there(&["touch meant-too"]), (0, "ended 0".into()), "once is enough");
    assert!(home.folder.join("meant").exists() && home.folder.join("meant-too").exists());
    // Another one took its place.
    home.begin();
    assert_eq!(home.type_there(&["two"]), (0, "done".into()));
    assert_eq!(home.file("heard"), "one\ntwo\n");
}

/// A shell beside another has a server of its own, and whoever writes to it by its place in the window gets the same
/// answer. The shell that shares the window takes what it's given.
#[test]
fn nothing_is_said_to_an_agent_that_died_in_a_shell_beside_another() {
    let home = Home::with_an_agent("gone-beside");
    assert_eq!(home.with_zsh(&["split-window", "-dP", "-F", "#{pane_id}", "-t", "%1"]), (0, "%2".into()));
    let (_, shells) = home.with_zsh(&["list-panes", "-t", "%1", "-F", "#{session_name}:#{window_index}.#{pane_index}"]);
    let shells: Vec<_> = shells.lines().collect();
    assert!(shells.len() == 2 && shells[0].ends_with(":1.1") && shells[1].ends_with(":1.2"), "{shells:?}");
    home.begin();
    assert_eq!(home.type_there(&["one"]), (0, "done".into()));
    home.kill_the_agent();
    for target in ["%1", shells[0]] {
        for more in [&[MESSAGE][..], &["--no-wait", MESSAGE], &["--anyway", MESSAGE]] {
            let (code, why) = home.with_zsh(&[&["type", "-t", target, "--timeout", "20", "--enter"], more].concat());
            assert!(code == 1 && why.contains("isn't in %1 any more") && why.contains("--shell"), "{target}: {why}");
        }
    }
    assert!(!home.folder.join("ran").exists());
    let beside = ["type", "-t", shells[1], "--timeout", "20", "--enter", "touch beside"];
    assert_eq!(home.with_zsh(&beside), (0, "ended 0".into()), "that one is a shell, and always was");
    assert!(home.folder.join("beside").exists());
}

#[test]
fn a_window_that_slept_since_is_not_woken_to_run_a_message() {
    let home = Home::with_an_agent("gone-asleep");
    home.begin();
    assert_eq!(home.type_there(&["one"]), (0, "done".into()));
    home.with_zsh(&["sleep-window", "-t", "%1"]);
    home.is_refused("isn't in %1 any more. It sleeps");
    assert_eq!(home.with_zsh(&["ls"]).1.rsplit(", ").next(), Some("0 awake"));
}

/// Whoever finds a shell at rest there may be seeing the end of something else.
#[test]
fn somebody_elses_command_that_ends_well_is_no_leave_to_type() {
    let home = Home::with_an_agent("gone-other");
    home.begin();
    home.kill_the_agent();
    home.with_zsh(&["send-keys", "-t", "%1", "true", "Enter"]);
    assert_eq!(home.with_zsh(&["wait-window", "-t", "%1"]), (0, "ended 0".into()));
    home.is_refused("isn't in %1 any more");
}

/// Only the kernel says there that it's gone, and that it never came.
#[test]
fn a_shell_that_marks_nothing_gets_no_message_and_takes_a_command() {
    let home = Home::with_an_agent("gone-plain");
    let plain = |line: &[&str]| home.run(&[&["type", "-t", "%2", "--timeout", "3", "--enter"], line].concat());
    home.run(&["new", "-dP", "/bin/sh"]).unwrap();
    plain(&["--no-wait", "--shell", "exec /bin/sh"]).unwrap();
    plain(&["--no-wait", "sh agent"]).unwrap();
    home.until("an agent", || home.run(&["display", "-p", "-t", "%2", "#{pane_status}"]) == Ok("idle".into()));
    assert_eq!(plain(&["one"]), Ok("done".into()));
    home.end_the_agent();
    let (code, why) = plain(&["--no-wait", MESSAGE]).unwrap_err();
    assert!(code == 1 && why.contains("--shell"), "{why}");
    plain(&["--no-wait", "--shell", "touch meant"]).unwrap();
    home.until("a command", || home.folder.join("meant").exists());
    plain(&["--no-wait", "pi --model none"]).unwrap();
    let (code, why) = plain(&["--no-wait", MESSAGE]).unwrap_err();
    assert!(code == 1 && why.contains("Pi isn't in %2"), "{why}");
    assert!(!home.folder.join("ran").exists());
}

/// What an agent says of itself can be in anything that prints: a file, a job in the background, the other end of an
/// `ssh`. Read while a shell is in front, it makes no agent of that shell, which would run each message. The first has
/// a shell inside that marks nothing, as `nix develop` or `sudo -s` start one, and the second began with such a shell.
#[test]
fn what_was_printed_in_a_shell_makes_no_agent_of_it() {
    const SAYS: &str = r"printf '\033]7501;state=idle:app=agent\a'";
    let home = Home::with_an_agent("gone-printed");
    assert_eq!(home.type_there(&["--no-wait", "--shell", "PS1='inside$ ' /bin/sh"]).0, 0);
    home.until_a_command_runs("%1");
    home.run(&["new", "-dP", "/bin/sh"]).unwrap();
    for (number, pane) in [(1, "%1"), (2, "%2")] {
        let there = |line: &[&str]| {
            home.with_zsh(&[&["type", "-t", pane, "--timeout", "20", "--enter", "--no-wait"], line].concat())
        };
        let status = || home.with_zsh(&["display", "-p", "-t", pane, "#{pane_status}"]).1;
        assert_eq!(there(&["--shell", "sh agent"]).0, 0);
        home.until("an agent", || status() == "idle");
        assert_eq!(there(&["one"]).0, 0);
        home.until("its answer", || home.file("heard").ends_with("one\n") && status() == "done");
        home.end_the_agent();
        let (code, why) = there(&[MESSAGE]);
        assert!(code == 1 && why.contains("--shell"), "{pane} before: {code}: {why}");
        assert_eq!(home.with_zsh(&["send-keys", "-t", pane, SAYS, "Enter"]).0, 0);
        home.until("what was printed", || home.list.told(number).ok().flatten().is_some());
        for more in [&[MESSAGE][..], &["--anyway", MESSAGE]] {
            let (code, why) = there(more);
            assert!(code == 1 && why.contains("nothing was typed") && why.contains("--shell"), "{pane}: {code}: {why}");
        }
        assert!(!home.folder.join("ran").exists(), "{pane}");
        // An agent that begins there after that is one, and gets what is written to it.
        assert_eq!(there(&["--shell", "sh agent"]).0, 0);
        home.until("another agent", || there(&["two"]).0 == 0);
        home.until("its answer", || home.file("heard").ends_with("two\n"));
    }
}
/// Its reports were those of the script. The shell that it became would run the message.
#[test]
fn an_agent_that_became_a_shell_gets_no_message() {
    let home = Home::with_an_agent("gone-became");
    fs::write(home.folder.join("rc"), "touch became\n").unwrap();
    let agent = "printf '\\033]7501;state=idle:app=agent\\a'\nread -r _\nENV=$PWD/rc exec /bin/sh\n";
    fs::write(home.folder.join("agent"), agent).unwrap();
    home.begin();
    assert_eq!(home.type_there(&["--no-wait", "go"]).0, 0);
    home.until("its shell", || home.folder.join("became").exists());
    home.is_refused("");
}

/// Nobody may look at a program that its user can't read, as at the shell of another user after `sudo -s`. It may be a
/// shell, so no message is typed for it to run.
#[cfg(target_os = "linux")]
#[test]
fn a_program_that_nobody_can_look_at_gets_no_message() {
    use std::os::unix::fs::PermissionsExt;

    let home = Home::with_an_agent("gone-hidden");
    let [hidden, became] = ["hidden", "became"].map(|name| home.folder.join(name));
    fs::copy("/bin/bash", &hidden).unwrap();
    fs::set_permissions(&hidden, fs::Permissions::from_mode(0o111)).unwrap();
    fs::write(home.folder.join(".bashrc"), "PS1='hidden$ '\ntouch became\n").unwrap();
    let agent = "printf '\\033]7501;state=idle:app=agent\\a'\nread -r _\nexec ./hidden\n";
    fs::write(home.folder.join("agent"), agent).unwrap();
    home.begin();
    assert_eq!(home.type_there(&["--no-wait", "go"]).0, 0);
    home.until("its shell", || became.exists());
    home.is_refused("can't be told from one");
}

/// An agent that didn't begin what is in front is heard as any other: after a launcher that stays, between parentheses,
/// behind a pipe, or under a shell that gives its commands no group of their own. Whether a message is typed for it
/// while it's there or not, none is once it is gone.
#[test]
fn an_agent_that_something_else_began_is_heard_and_gets_nothing_once_it_is_gone() {
    use std::os::unix::fs::PermissionsExt;

    let home = Home::with_an_agent("gone-began");
    let launcher = home.folder.join("launcher");
    fs::write(&launcher, "#!/bin/sh -\nsh agent\ntrue\n").unwrap();
    fs::set_permissions(&launcher, fs::Permissions::from_mode(0o755)).unwrap();
    let forms = [
        "./launcher",
        "(sh agent; true)",
        "true | sh agent < /dev/tty",
        "/usr/bin/env true | sh agent < /dev/tty",
        "setopt nomonitor; sh agent",
    ];
    for (number, form) in (2..).zip(forms) {
        let pane = format!("%{number}");
        assert_eq!(home.with_zsh(&["new", "-dP", "-F", "#{pane_id}"]), (0, pane.clone()));
        let there = |line: &[&str]| {
            home.with_zsh(&[&["type", "-t", &pane, "--timeout", "20", "--enter", "--no-wait"], line].concat())
        };
        let status = || home.with_zsh(&["display", "-p", "-t", &pane, "#{pane_status}"]).1;
        assert_eq!(there(&["--shell", form]).0, 0, "{form}");
        home.until(&format!("an agent after {form}"), || status() == "idle");
        let (code, why) = there(&[&pane]);
        if form == "./launcher" {
            // The launcher is the script of a shell, and what it runs is its own.
            assert_eq!(code, 0, "{form}: {why}");
            home.until("its answer", || home.file("heard").ends_with(&format!("{pane}\n")) && status() == "done");
        } else {
            assert!(code == 0 || why.contains("nothing was typed"), "{form}: {code}: {why}");
        }
        home.end_the_agent();
        let (code, why) = there(&[MESSAGE]);
        assert!(code == 1 && why.contains("nothing was typed") && why.contains("--shell"), "{form}: {code}: {why}");
        thread::sleep(Duration::from_millis(300));
        assert!(!home.folder.join("ran").exists(), "{form}");
    }
}

/// Sofya gives the command of a new window to the shell of the account, which runs it as its script, each in its way.
#[test]
fn an_agent_is_heard_whatever_shell_of_the_account_began_it() {
    let home = Home::with_an_agent("gone-account");
    let has = |shell: &str| fs::exists(shell).unwrap();
    let fish = ["/usr/bin/fish", "/opt/homebrew/bin/fish", "/usr/local/bin/fish"].into_iter().find(|fish| has(fish));
    // Where the tests of Linux run, every shell that an account may have is there.
    assert!(fish.is_some() || cfg!(not(target_os = "linux")), "fish is missing");
    let others = ["/bin/dash", "/bin/ksh"].into_iter().filter(|shell| has(shell));
    let mut pane = 1;
    for shell in ["/bin/zsh", "/bin/bash", "/bin/sh"].into_iter().chain(others).chain(fish) {
        for line in ["sh agent", "sh agent; true"] {
            pane += 1;
            let there = format!("%{pane}");
            let mut new = home.command(None, &["new", "-dP", "-F", "#{pane_id}", line]);
            assert_eq!(String::from_utf8(finish(new.env("SHELL", shell)).stdout).unwrap().trim_end(), there);
            let status = || home.with_zsh(&["display", "-p", "-t", &there, "#{pane_status}"]).1;
            home.until(&format!("an agent of {shell} with {line}"), || status() == "idle");
            assert_eq!(home.with_zsh(&["type", "-t", &there, "--timeout", "20", "--enter", &there]).0, 0, "{shell}");
            assert!(home.file("heard").ends_with(&format!("{there}\n")), "{shell} with {line}");
            assert_eq!(home.with_zsh(&["kill-window", "-t", &there]).0, 0);
        }
    }
}

/// An agent that reads whole lines, as a script with `read` does, and works for as long as the file `busy` is there.
const WORKS: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
echo $$ > process
say 'state=idle:app=agent'
while read -r line; do
  say 'state=working'; echo "$line" >> heard
  while [ -e busy ]; do sleep 0.05; done
  say 'state=done'
done
"#;

impl Home {
    fn with_one_that_works(name: &str) -> Self {
        let home = Self::with_an_agent(name);
        fs::write(home.folder.join("agent"), WORKS).unwrap();
        home.begin();
        home
    }

    /// In each way, and nothing of it is in the terminal for the shell once the agent is killed.
    fn gets_nothing(&self, message: &str, words: &str) {
        for more in [&[message][..], &["--no-wait", message], &["--anyway", message]] {
            let (code, why) = self.type_there(more);
            assert!(code == 1 && why.starts_with("sofya: nothing was typed: ") && why.contains(words), "{code}: {why}");
        }
        self.kill_the_agent();
        assert_eq!(self.type_there(&["--shell", "touch meant"]), (0, "ended 0".into()));
        assert!(self.folder.join("meant").exists() && !self.folder.join("ran").exists());
    }
}

/// One that reads whole lines takes none while it works. A message for it would wait in the terminal as a line, and
/// its shell would be the next to read it. So it isn't typed, and whoever wrote it hears when it can be.
#[test]
fn an_agent_that_reads_whole_lines_gets_no_message_while_it_works() {
    let home = Home::with_one_that_works("gone-at-work");
    let status = || home.with_zsh(&["display", "-p", "-t", "%1", "#{pane_status}"]).1;
    for word in ["first", "second"] {
        fs::write(home.folder.join("busy"), "").unwrap();
        assert_eq!(home.type_there(&["--no-wait", word]).0, 0, "{word}: it rests");
        home.until("its work", || home.file("heard").ends_with(&format!("{word}\n")) && status() == "working");
        let (code, why) = home.type_there(&["--no-wait", "too soon"]);
        assert!(code == 1 && why.contains("reads whole lines and is at work"), "{code}: {why}");
        if word == "first" {
            fs::remove_file(home.folder.join("busy")).unwrap();
            home.until("its rest", || status() == "done");
        }
    }
    home.gets_nothing(MESSAGE, "wait-window waits until it rests");
    assert_eq!(home.file("heard"), "first\nsecond\n");
}

/// Beside another shell it has a server of its own as anywhere, and whoever writes to it by its place in the window
/// gets the same answer. The shell that shares the window takes a line meanwhile.
#[test]
fn an_agent_that_reads_whole_lines_beside_another_shell_gets_no_message_while_it_works() {
    let home = Home::with_an_agent("gone-at-work-beside");
    fs::write(home.folder.join("agent"), WORKS).unwrap();
    assert_eq!(home.with_zsh(&["split-window", "-dP", "-F", "#{pane_id}", "-t", "%1"]), (0, "%2".into()));
    let (_, shells) = home.with_zsh(&["list-panes", "-t", "%1", "-F", "#{session_name}:#{window_index}.#{pane_index}"]);
    let shells: Vec<_> = shells.lines().collect();
    assert!(shells.len() == 2 && shells[0].ends_with(":1.1") && shells[1].ends_with(":1.2"), "{shells:?}");
    home.begin();
    let to = |target: &str, line: &str| home.with_zsh(&["type", "-t", target, "--timeout", "20", "--enter", line]);
    let status = || home.with_zsh(&["display", "-p", "-t", "%1", "#{pane_status}"]).1;
    fs::write(home.folder.join("busy"), "").unwrap();
    assert_eq!(home.type_there(&["--no-wait", "first"]).0, 0, "it rests");
    home.until("its work", || home.file("heard").ends_with("first\n") && status() == "working");
    for target in ["%1", shells[0]] {
        let (code, why) = to(target, "too soon");
        assert!(code == 1 && why.contains("reads whole lines and is at work"), "{target}, {code}: {why}");
    }
    assert_eq!(to(shells[1], "touch beside"), (0, "ended 0".into()), "that one is a shell, and takes its line");
    assert!(home.folder.join("beside").exists());
    home.kill_the_agent();
    assert_eq!(home.file("heard"), "first\n");
}

/// It would take the first line, and the second would wait there while it works.
#[test]
fn an_agent_that_reads_whole_lines_gets_one_line_at_a_time() {
    let home = Home::with_one_that_works("gone-two-lines");
    fs::write(home.folder.join("busy"), "").unwrap();
    home.gets_nothing(&format!("first\n{MESSAGE}"), "one line at a time");
    assert_eq!(home.file("heard"), "");
}

/// It would stay there, and begin the line of whoever types next: its shell, once the agent is gone.
#[test]
fn an_agent_that_reads_whole_lines_gets_no_text_without_its_enter() {
    let home = Home::with_one_that_works("gone-no-enter");
    let (code, why) = home.with_zsh(&["type", "-t", "%1", "--timeout", "20", MESSAGE]);
    assert!(code == 1 && why.contains("nothing was typed") && why.contains("has no Enter"), "{code}: {why}");
    home.kill_the_agent();
    assert_eq!(home.type_there(&["--shell", "touch meant"]), (0, "ended 0".into()));
    assert!(home.folder.join("meant").exists() && !home.folder.join("ran").exists());
}

/// Its first word comes a moment after its brief.
#[test]
fn an_agent_that_is_still_opening_gets_its_message_once_it_is_there() {
    let home = Home::with_an_agent("gone-soon");
    fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\npi() { sleep 1; sh agent }\n").unwrap();
    assert_eq!(home.type_there(&["--no-wait", "pi"]).0, 0);
    assert_eq!(home.type_there(&["one"]), (0, "done".into()));
    assert_eq!(home.file("heard"), "one\n");
}

/// However it was opened, whoever waited for it saw an agent there.
#[test]
fn an_agent_that_died_before_the_first_message_gets_none() {
    let home = Home::with_an_agent("gone-first");
    home.begin();
    home.kill_the_agent();
    home.is_refused("isn't in %1 any more. The last command there ended with 137");
}

/// On a busy machine the shell takes a while to hear of it, and nobody else can say how it ended.
#[test]
fn an_agent_that_just_died_is_not_idle_until_its_shell_says_so() {
    let home = Home::with_an_agent("gone-now");
    home.begin();
    let shell = sofya_kernel::child(home.list.process(1).unwrap().unwrap()).unwrap().unwrap();
    let shell = Pid::from_raw(shell.try_into().unwrap()).unwrap();
    kill_process(shell, Signal::STOP).unwrap();
    home.end_the_agent();
    thread::scope(|scope| {
        let wait = scope.spawn(|| home.with_zsh(&["wait-window", "-t", "%1"]));
        thread::sleep(Duration::from_millis(500));
        kill_process(shell, Signal::CONT).unwrap();
        assert_eq!(wait.join().unwrap(), (1, "ended 137".into()));
    });
}

/// What the user has for each prompt runs before the shell says how the command ended, with the shell in front or
/// whatever that runs.
#[test]
fn nor_is_it_while_its_shell_gets_ready_for_the_prompt() {
    for (name, rest) in [("gone-hooks", "zselect -t 5"), ("gone-programs", "/bin/sleep 0.05")] {
        let hook = format!("zmodload zsh/zselect\nprecmd() {{ while [ -e held ]; do {rest}; done }}\n");
        let home = Home::with_an_agent_and(name, &hook);
        home.begin();
        let held = home.folder.join("held");
        fs::write(&held, "").unwrap();
        home.end_the_agent();
        for _ in 0..3 {
            thread::sleep(Duration::from_millis(100));
            let (code, said) = home.with_zsh(&["wait-window", "-t", "%1", "--timeout", "0.3"]);
            assert_eq!(code, 124, "{rest}: {said}");
        }
        fs::remove_file(held).unwrap();
        assert_eq!(home.with_zsh(&["wait-window", "-t", "%1"]), (1, "ended 137".into()), "{rest}");
    }
}

/// Nobody will ever say how an agent ended in a shell that marks nothing, inside one that does.
#[test]
fn a_shell_that_says_nothing_is_waited_for_once() {
    let home = Home::with_an_agent("gone-unmarked");
    assert_eq!(home.type_there(&["sh -ic 'sh agent; cat'"]), (0, "idle".into()));
    home.end_the_agent();
    let wait = || {
        let start = Instant::now();
        assert_eq!(home.with_zsh(&["wait-window", "-t", "%1", "--timeout", "30"]), (0, "idle".into()));
        start.elapsed()
    };
    let waits = [wait(), wait()];
    assert!(waits[0] > Duration::from_secs(5) && waits[1] < Duration::from_secs(5), "{waits:?}");
}

/// The whole brief of one went to its shell, since nobody had looked.
#[test]
fn an_agent_that_never_opened_gets_no_message_either() {
    let home = Home::with_an_agent("gone-early");
    assert_eq!(home.type_there(&["--no-wait", "pi --model none"]).0, 0);
    home.until("a prompt", || home.with_zsh(&["display", "-p", "-t", "%1", "#{pane_status}"]).1 == "ended 1");
    home.is_refused("Pi isn't in %1 any more. The last command there ended with 1");
}

#[test]
fn a_shell_is_a_shell_again_once_the_agent_was_told_to_leave() {
    let home = Home::with_an_agent("gone-well");
    home.begin();
    assert_eq!(home.type_there(&["one"]), (0, "done".into()));
    assert_eq!(home.type_there(&["quit"]), (0, "ended 0".into()));
    assert_eq!(home.type_there(&["touch next"]), (0, "ended 0".into()));
    assert!(home.folder.join("next").exists());
}
