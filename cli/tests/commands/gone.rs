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
