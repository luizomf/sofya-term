//! An agent that gave another something to do hears how that one stopped, whatever it forgets.

use rustix::process::{Pid, Signal, kill_process};
use sofya_cli::{News, hear};

use super::*;

/// An agent that runs what a message has after `run`, writes down each message, and asks something when told to. As
/// an agent does, it takes each key when it comes, also while it works: one that reads whole lines gets no message then.
/// The `cat` of Alpine would keep the pipe to itself while it waits for a key.
const AGENT: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
ask() { say 'state=blocked:kind=question'; read -r answer <&3; say 'state=working'; }
echo $$ > "process-$1"
stty -icanon min 1 time 0; mkfifo "keys-$1"; dd bs=1 < /dev/tty > "keys-$1" 2> /dev/null & exec 3< "keys-$1"
say 'state=idle:app=agent'
while read -r line <&3; do
  say 'state=working'; echo "$line" >> "heard-$1"
  case "$line" in *"run "*) eval "${line#*run }" ;; esac
  say 'state=done'
done
"#;
/// A program that says it's an agent, takes one message, and then asks the same thing in other words all the time.
const ASKER: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
say 'state=idle:app=agent'
read -r line
i=0
while [ $i -lt 60 ]; do
  i=$((i+1)); say "state=blocked:kind=question:msg=$(printf 'question %s' $i | base64)"; sleep 0.3
done
"#;
/// More than it takes to be told.
const LATE: Duration = Duration::from_secs(14);

impl Home {
    fn agents(name: &str, how_many: u32) -> Self {
        let home = Self::new(name);
        fs::write(home.folder.join("agent"), AGENT).unwrap();
        for number in 1..=how_many {
            let line = format!("SOFYA={} sh agent {number}", env!("CARGO_BIN_EXE_sofya-cli"));
            let pane = home.with_zsh(&["new", "-dP", "-F", "#{pane_id}"]).1;
            assert_eq!(home.with_zsh(&["type", "-t", &pane, "--enter", &line]), (0, "idle".into()));
        }
        home
    }

    /// A person or a script gives this to the first agent.
    fn give(&self, line: &str) {
        self.run(&["type", "-t", "%1", "--enter", "--no-wait", &format!("run {line}")]).unwrap();
    }

    /// What Sofya told this agent.
    fn told(&self, agent: u32) -> Vec<String> {
        let heard = self.file(&format!("heard-{agent}"));
        heard.lines().filter(|line| line.starts_with("[from Sofya, ")).map(str::to_owned).collect()
    }

    fn is_told(&self, agent: u32, words: &str) {
        let end = Instant::now() + LATE + PATIENCE;
        while !self.told(agent).last().is_some_and(|line| line.contains(words)) {
            let how = |pane| self.run(&["display", "-p", "-t", pane, "#{pane_status}"]);
            let state = || (how("%1"), how("%2"), self.file("between/owed-1-2"), self.told(agent));
            assert!(Instant::now() < end, "%{agent} never heard {words:?}: {:?}", state());
            thread::sleep(Duration::from_millis(50));
        }
    }

    fn until_heard(&self, agent: u32, words: &str) {
        self.until(words, || self.file(&format!("heard-{agent}")).contains(words));
    }

    fn kill_agent(&self, agent: u32) {
        let process = self.file(&format!("process-{agent}")).trim().parse().unwrap();
        kill_process(Pid::from_raw(process).unwrap(), Signal::KILL).unwrap();
    }
}

#[test]
fn one_that_ends_its_turn_without_a_word_is_told_of_once() {
    let home = Home::agents("owed", 2);
    home.give("$SOFYA type -t %2 --enter --no-wait hello");
    home.is_told(1, "The agent in %2 ended its turn and wrote nothing to you");
    // Somebody clears up meanwhile, and nobody goes round in circles for that.
    // Who watches may write there at the same time.
    home.until("the folder is gone", || fs::remove_dir_all(home.folder.join("between")).is_ok());
    home.run(&["type", "-t", "%1", "--enter", "--no-wait", "hm"]).unwrap();
    thread::sleep(LATE);
    assert_eq!(home.told(1).len(), 1, "once: {:?}", home.told(1));
    assert_eq!(home.told(2), Vec::<String>::new());
    let left = fs::read_dir(home.folder.join("between")).unwrap().flatten().map(|file| file.file_name());
    assert!(!left.into_iter().any(|name| name.to_string_lossy().starts_with("watch-")), "nobody watches any more");
}

#[test]
fn one_that_answers_or_that_somebody_waited_for_is_nothing_to_tell() {
    let home = Home::agents("owed-well", 3);
    home.give("$SOFYA type -t %2 --enter --no-wait 'run $SOFYA type -t %1 --enter --no-wait thanks'; $SOFYA type -t %3 --enter wait");
    home.until_heard(1, "] thanks");
    thread::sleep(LATE);
    assert_eq!(home.told(1), Vec::<String>::new());
    // The answer was the last word, and whoever wrote it hears that nothing came back.
    home.is_told(2, "The agent in %1 ended its turn and wrote nothing to you");
}

/// The one that wrote first is at work for long after the answer, and neither has to sit through that.
#[test]
fn an_answer_does_not_wait_for_the_other_ones_turn_and_work_that_is_given_does() {
    let home = Home::agents("owed-answer", 3);
    let answer = "run sleep 1; $SOFYA type -t %1 --enter --timeout 20 fine 2> said; echo $? >> said";
    home.give(&format!(
        "$SOFYA type -t %2 --enter --no-wait '{answer}'; $SOFYA type -t %2 --enter --no-wait more 2> busy; sleep 6"
    ));
    home.until_heard(2, "] more");
    let (said, busy) = (home.file("said"), home.file("busy"));
    assert!(
        said.contains("that was typed, so don't type it again. This didn't wait") && said.ends_with("1\n"),
        "{said}"
    );
    assert!(busy.contains("was at work"), "{busy}");
    home.until_heard(1, "] fine");
    home.give("$SOFYA type -t %3 --enter --timeout 20 'run sleep 1' > said 2>&1");
    home.until("the end of work that isn't an answer", || home.file("said") == "done\n");
}

/// It wrote that it begins, and then came nothing more.
#[test]
fn one_that_dies_after_it_wrote_is_told_of_all_the_same() {
    let home = Home::agents("owed-died", 2);
    home.give("$SOFYA type -t %2 --enter --no-wait 'run $SOFYA type -t %1 --enter --no-wait begun; sleep 60'");
    home.until_heard(1, "] begun");
    home.kill_agent(2);
    home.is_told(1, "The agent in %2 is gone: its program ended with 137");
}

/// The message goes in two steps here, as some agents do it.
#[test]
fn one_whose_window_closes_is_told_of() {
    let home = Home::agents("owed-closed", 2);
    home.give("$SOFYA send-keys -t %2 '/model ' opus Enter; $SOFYA send-keys -t %2 Enter");
    home.until_heard(2, "/model opus");
    assert!(!home.folder.join("between/owed-1-2").exists(), "neither is a message");
    home.give("$SOFYA type -t %2 'run sleep 60'; $SOFYA send-keys -t %2 Enter");
    home.until_heard(2, "[from the agent in %1, not from your user] run sleep 60");
    home.until("somebody who watches", || home.folder.join("between/watch-1-2").exists());
    home.run(&["kill-window", "-t", "%2"]).unwrap();
    home.is_told(1, "The agent in %2 has no shell any more");
}

#[test]
fn a_question_is_told_and_then_the_end_too() {
    let home = Home::agents("owed-asks", 2);
    home.give("$SOFYA type -t %2 --enter --no-wait 'run ask'");
    home.is_told(1, "The agent in %2 asks something");
    // The app calls its user if the first one leaves it at that.
    let asked = || {
        let mut relay = home.command(None, &["relay"]);
        let mut relay = sofya_kernel::start(relay.stdin(Stdio::null()).stdout(Stdio::piped())).unwrap();
        let news: News = hear(relay.stdout.as_mut().unwrap()).unwrap();
        relay.kill().unwrap();
        relay.wait().unwrap();
        news.windows
            .into_iter()
            .map(|window| window.asked.iter().map(|one| one.pane).collect::<Vec<_>>())
            .collect::<Vec<_>>()
    };
    home.until("a note of that, which goes to other machines too", || asked() == [vec![2], vec![]]);
    home.run(&["send-keys", "-t", "%2", "yes", "Enter"]).unwrap();
    home.is_told(1, "ended its turn");
    assert!(!home.folder.join("between/asks-2-1").exists());
    assert_eq!(home.told(1).len(), 2, "{:?}", home.told(1));
}

#[test]
fn one_that_waits_hears_of_the_question_too() {
    let home = Home::agents("owed-waits", 2);
    home.give("$SOFYA type -t %2 --enter 'run :'");
    home.until_heard(2, "run :");
    home.until("its end", || !home.folder.join("between/owed-1-2").exists());
    assert!(!home.folder.join("between/asks-1-2").exists(), "that one asked nothing");
    home.give("$SOFYA type -t %2 --enter 'run ask' > said");
    home.until("the question", || home.file("said").starts_with("blocked"));
    assert!(home.folder.join("between/asks-1-2").exists());
}

/// What it says is for the first message, and the second gets nothing.
#[test]
fn an_answer_to_one_message_is_none_to_the_next() {
    let home = Home::agents("owed-next", 2);
    let slow = "run sleep 3; $SOFYA type -t %1 --enter --no-wait first";
    home.give(&format!("$SOFYA type -t %2 --enter --no-wait '{slow}'; $SOFYA type -t %2 --enter --no-wait second"));
    home.until_heard(1, "] first");
    home.is_told(1, "The agent in %2 ended its turn, and may not have answered your last message");
    // Now both get one.
    home.give(&format!(
        "$SOFYA type -t %2 --enter --no-wait '{slow}'; $SOFYA type -t %2 --enter --no-wait 'run $SOFYA type -t %1 --enter --no-wait last'"
    ));
    home.until_heard(1, "] last");
    thread::sleep(LATE);
    assert_eq!(home.told(1).len(), 1, "{:?}", home.told(1));
}

/// The one in the middle was told of the question and did nothing, so the first has to hear of that.
#[test]
fn a_question_at_the_end_of_a_chain_does_not_keep_the_first_waiting() {
    let home = Home::agents("owed-stuck", 3);
    let third = r#"$SOFYA type -t %3 --enter --no-wait "run ask""#;
    home.give(&format!("$SOFYA type -t %2 --enter --no-wait 'run {third}'"));
    home.is_told(2, "The agent in %3 asks something");
    let end = Instant::now() + Duration::from_secs(45);
    while home.told(1).is_empty() {
        assert!(Instant::now() < end, "the first was never told");
        thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn whoever_closes_a_window_knows_that_it_is_gone() {
    let home = Home::agents("owed-own", 3);
    home.give("$SOFYA type -t %2 --enter --no-wait hello; $SOFYA type -t %3 --enter --no-wait hello; $SOFYA kill-window -t %2");
    home.until("the end of it", || home.panes().len() == 2);
    home.is_told(1, "The agent in %3 ended its turn");
    thread::sleep(Duration::from_secs(4));
    assert_eq!(home.told(1).len(), 1, "{:?}", home.told(1));
}

/// Then nobody hears of the other one. The list still says how that is.
#[test]
fn a_shell_gets_no_word_for_the_agent_that_died_there() {
    let home = Home::agents("owed-orphan", 2);
    home.give("$SOFYA type -t %2 --enter --no-wait 'run sleep 3'");
    home.until("somebody who watches", || home.folder.join("between/watch-1-2").exists());
    home.kill_agent(1);
    thread::sleep(LATE);
    home.until("the end of the watch", || !home.folder.join("between/owed-1-2").exists());
    let screen = home.run(&["capture-pane", "-t", "%1"]).unwrap();
    assert!(!screen.contains("from Sofya"), "{screen}");
    let listed = home.run(&["list-windows", "-a"]).unwrap();
    let ends: Vec<_> = listed.lines().filter_map(|line| Some(line.rsplit_once(": ")?.1)).collect();
    assert_eq!(ends, ["ended 137", "done"], "{listed}");
}

/// The second one gave the work on and ended its turn, as it should. The third says nothing, so the second hears of it
/// and tells the first, who never hears of a chain that holds.
#[test]
fn in_a_chain_each_hears_only_of_the_one_it_wrote_to() {
    let home = Home::agents("owed-chain", 3);
    let third = r#"$SOFYA type -t %3 --enter --no-wait "run sleep 14""#;
    home.give(&format!("$SOFYA type -t %2 --enter --no-wait 'run {third}'"));
    home.until_heard(3, "sleep 14");
    let end = Instant::now() + Duration::from_secs(40);
    while home.told(2).is_empty() {
        assert!(Instant::now() < end, "the second was never told");
        assert_eq!(home.told(1), Vec::<String>::new(), "the third still works");
        thread::sleep(Duration::from_millis(100));
    }
    assert!(home.told(2)[0].contains("The agent in %3 ended its turn"), "{:?}", home.told(2));
}

/// The line has none of its words. Other words may be for the next question, so that is told too, but not as often as
/// a program changes them.
#[test]
fn one_that_asks_again_in_other_words_is_told_of_once_and_again_only_later() {
    let home = Home::agents("owed-again", 1);
    fs::write(home.folder.join("asker"), ASKER).unwrap();
    assert_eq!(home.with_zsh(&["new", "-dP", "-F", "#{pane_id}"]), (0, "%2".into()));
    assert_eq!(home.with_zsh(&["type", "-t", "%2", "--enter", "sh asker"]), (0, "idle".into()));
    home.give("$SOFYA type -t %2 --enter --no-wait hello");
    home.is_told(1, "The agent in %2 asks something and waits for the answer");
    thread::sleep(Duration::from_secs(5));
    assert_eq!(home.told(1).len(), 1, "once: {:?}", home.told(1));
    home.until("the next question", || home.told(1).len() == 2);
}
