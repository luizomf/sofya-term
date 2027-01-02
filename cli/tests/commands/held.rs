//! Somebody left an unfinished line where a command wants to type. A person is told at once what it waits for, and an
//! agent always gets an answer that says what to do.

use std::{
    fs::File,
    io::{Read as _, Write as _},
    os::unix::net::UnixStream,
    process::Child,
};

use rustix::process::{Pid, Signal, kill_process};
use sofya_wire::{Colors, Request, Size, VERSIONS, pack};

use super::*;

/// A program with an input box: see the tests of the server.
const BOXED: &str = include_str!("../../../server/tests/commands/boxed.zsh");

struct Hand(UnixStream);

impl Hand {
    fn at(home: &Home, pane: u32) -> Self {
        let mut hand = Self(home.list.knock(pane).unwrap().unwrap());
        hand.ask(&Request::Hello(*VERSIONS.end()));
        let colors = Colors { foreground: [1; 3], background: [2; 3], cursor: [3; 3], palette: [[4; 3]; 16] };
        hand.ask(&Request::Attach { size: Size { cols: 80, rows: 24, cell: [10, 20] }, colors: colors.into() });
        hand
    }

    fn ask(&mut self, request: &Request) {
        let mut bytes = vec![];
        pack(request, &mut bytes).unwrap();
        self.0.write_all(&bytes).unwrap();
    }

    fn types(&mut self, text: &str) {
        self.ask(&Request::Text(text.into()));
    }
}

impl Home {
    fn see(&self, pane: &str, text: &str) {
        self.until(text, || self.run(&["capture-pane", "-t", pane]).is_ok_and(|screen| screen.contains(text)));
    }

    /// Types this without an Enter, and leaves.
    fn leave_a_line(&self, pane: u32, text: &str) -> Hand {
        let mut hand = Hand::at(self, pane);
        hand.types(text);
        self.see(&format!("%{pane}"), text);
        hand
    }

    /// Runs it with a terminal for its messages, and returns that terminal.
    fn in_a_terminal(&self, line: &[&str]) -> (Child, File) {
        let (pty, pts) = sofya_kernel::open_pty().unwrap();
        let errors = pts.as_fd().try_clone_to_owned().unwrap();
        let mut command = self.command(None, line);
        let child = sofya_kernel::start(command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(errors)).unwrap();
        (child, pty.as_fd().try_clone_to_owned().unwrap().into())
    }

    fn has_file(&self, name: &str, text: &str) {
        self.until(text, || self.file(name).contains(text));
    }

    fn open(&self, session: &str, script: &str) -> String {
        fs::write(self.folder.join(session), script).unwrap();
        let sofya = format!("SOFYA={}", env!("CARGO_BIN_EXE_sofya-cli"));
        let line = ["new", "-dP", "-F", "#{pane_id}", "-s", session, "-e", &sofya, "/bin/zsh", "-f", session];
        self.run(&line).unwrap()
    }

    /// A window that repeats each line. It gets one first, since `type` waits while a program may be starting.
    fn cat(&self, session: &str) -> String {
        let pane = self.open(session, "stty -echo; while read -r line; do echo \"got $line\"; done");
        self.run(&["type", "-t", &pane, "--enter", "--no-wait", "the first"]).unwrap();
        self.see(&pane, "got the first");
        pane
    }
}

/// Reads until this text comes, and returns everything up to then.
fn hear(pty: &mut File, text: &str) -> String {
    let mut said = vec![];
    while !String::from_utf8_lossy(&said).contains(text) {
        let mut bytes = [0; 1024];
        let read = pty.read(&mut bytes).unwrap();
        said.extend(&bytes[..read]);
    }
    String::from_utf8(said).unwrap()
}

#[test]
fn a_person_hears_at_once_what_it_waits_for_and_control_c_leaves_nothing_behind() {
    let home = Home::new("held-says");
    for (session, line) in [("type", &["type", "--timeout", "3", "--enter", "--no-wait"][..]), ("keys", &["send-keys"])]
    {
        let pane = home.cat(session);
        let mut hand = Hand::at(&home, pane[1..].parse().unwrap());
        hand.types("mine");
        thread::sleep(Duration::from_millis(300)); // leaves time for a message that must not come
        let began = Instant::now();
        let whole = [&line[..1], &["-t", &pane], &line[1..], &["an agent's"]].concat();
        let (mut child, mut errors) = home.in_a_terminal(&whole);
        let said = hear(&mut errors, "nothing typed");
        assert!(began.elapsed() < Duration::from_secs(2), "{:?}", began.elapsed());
        assert!(said.contains(&format!("begun a line in {pane}")) && said.contains("Control C"), "{said}");
        kill_process(Pid::from_child(&child), Signal::INT).unwrap();
        assert!(!child.wait().unwrap().success());
        // Whoever left the line finishes it, and then the command types.
        hand.types("\r");
        home.see(&pane, "got mine");
        thread::sleep(Duration::from_millis(500));
        let screen = home.run(&["capture-pane", "-t", &pane]).unwrap();
        assert!(!screen.contains("agent"), "{screen}");
    }
}

#[test]
fn it_types_as_soon_as_they_let_go_of_the_line_after_it_said_that_it_waits() {
    let home = Home::new("held-goes");
    let pane = home.cat("cat");
    let mut hand = Hand::at(&home, 1);
    hand.types("mine");
    thread::sleep(Duration::from_millis(300));
    let (mut child, mut errors) = home.in_a_terminal(&["type", "-t", &pane, "--enter", "--no-wait", "another's"]);
    hear(&mut errors, "Control C");
    hand.types("\r");
    assert!(child.wait().unwrap().success());
    home.see(&pane, "got mine\ngot another's");
}

/// Everything typed after it waits too, and none of it forever.
#[test]
fn a_program_that_reads_nothing_holds_nobody_forever() {
    let home = Home::new("held-unread");
    let pane = home.open("deaf", "stty raw -echo; echo ready; exec sleep 100");
    home.see(&pane, "ready");
    home.run(&["type", "-t", &pane, "it has begun by then"]).unwrap();
    let long = "a text that nobody reads ".repeat(4000); // Linux takes no single argument of 128 KB
    let began = Instant::now();
    for text in [&long, "a short one"] {
        let (code, why) = home.run(&["type", "-t", &pane, "--timeout", "1", text]).unwrap_err();
        assert!(code == 124 && why.contains(&format!("{pane} didn't take all of that in 1 s")), "{code}: {why}");
        assert_eq!(why.lines().count(), 2, "what happened, and what to do: {why}");
    }
    assert!(began.elapsed() < PATIENCE, "{:?}", began.elapsed());
    // What the message advises.
    home.run(&["respawn-window", "-k", "-t", &pane]).unwrap();
}

/// An agent that reads the window of another would take the suggestion for a draft of its user. The text is as in tmux.
#[test]
fn whoever_reads_what_an_agent_suggests_is_told_that_nobody_typed_it() {
    let home = Home::new("suggested");
    let pane = home.open("box", &BOXED.replace("APP", "claude-code").replace("RULE", &"─".repeat(80)));
    home.see(&pane, "❯\u{a0}Try something");
    let read = |options: &[&str]| {
        let Output { stdout, stderr, .. } =
            home.type_in(None, &[&["capture-pane", "-p", "-t", &pane], options].concat());
        [stdout, stderr].map(|said| String::from_utf8(said).unwrap())
    };
    let [text, said] = read(&[]);
    assert!(text.contains("❯\u{a0}Try something\n") && !text.contains("nobody"), "{text}");
    assert!(said.starts_with("sofya: nobody typed") && said.lines().count() == 1, "{said}");
    assert_eq!(read(&["-e"])[1], "", "there it's seen to be faint");
    assert_eq!(read(&["-E", "0"])[1], "", "it isn't in the first row");
    let mut hand = home.leave_a_line(1, "half a thought");
    home.see(&pane, "❯\u{a0}half a thought");
    assert_eq!(read(&[])[1], "", "this one is a draft");
    hand.types("\r");
}

/// One agent gives work to another, in whose input box somebody left a draft. With nobody to ask, it only has the
/// answer to go by, and follows it to the letter.
#[test]
fn an_agent_gives_another_its_work_though_somebody_left_a_draft_there_and_the_draft_is_as_it_was() {
    let home = Home::new("held-chain");
    let rule = "─".repeat(80);
    let second = home.open("second", &BOXED.replace("APP", "claude-code").replace("RULE", &rule));
    home.see(&second, "Try something");
    let first = format!(
        r#"say() {{ printf '\033]7501;%s\a' "$1"; }}
        say 'state=idle:app=agent'
        while read -r line; do
          say 'state=working'
          why=$($SOFYA type -t {second} --enter "$line" 2>&1); code=$?
          print -r -- "$code: $why" >> answers
          if (( code == 3 )); then
            aside=${{(M)${{(f)why}}:#*C-s*}}
            aside=${{${{aside#*Claude Code, }}%% sets*}}
            print -r -- "$aside" >> did
            $SOFYA ${{=aside}}
            how=$($SOFYA type -t {second} --enter "$line" 2>&1)
            print -r -- "$?: $how" >> answers
          fi
          say 'state=done'
        done"#
    );
    let first = home.open("first", &first);
    let mut hand = home.leave_a_line(1, "half a thought");
    // Twice, since the draft has to be back after the first.
    for work in ["count the tests", "count them again"] {
        assert_eq!(home.run(&["type", "-t", &first, "--enter", "--timeout", "40", work]), Ok("done".into()));
        home.has_file("sent", &format!("[from the agent in {first}, not from your user] {work}\n"));
        home.see(&second, "❯\u{a0}half a thought");
    }
    let answers = home.file("answers");
    let codes: Vec<_> = answers.lines().filter_map(|line| line.split_once(": ")).map(|(code, _)| code).collect();
    assert_eq!(codes, ["3", "0", "3", "0"], "{answers}");
    assert_eq!(home.file("did"), format!("send-keys -t {second} C-s\n").repeat(2));
    // The person comes back and finishes the draft.
    hand.types(" and the rest\r");
    home.has_file("sent", "the rest");
    let tag = format!("[from the agent in {first}, not from your user]");
    let sent = format!("{tag} count the tests\n{tag} count them again\nhalf a thought and the rest\n");
    assert_eq!(home.file("sent"), sent);
}

/// The same with a line in a shell, which can't be set aside.
#[test]
fn an_agent_works_in_another_window_when_a_line_was_left_in_the_first() {
    let home = Home::new("held-shell");
    let zsh = |line: &[&str]| home.with_zsh(line);
    fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\n").unwrap();
    assert_eq!(zsh(&["new", "-dP", "-F", "#{pane_id}", "-s", "a"]), (0, "%1".into()));
    assert_eq!(zsh(&["type", "-t", "%1", "--enter", "true"]), (0, "ended 0".into()));
    let mut hand = home.leave_a_line(1, "echo mi");
    let (code, why) = zsh(&["type", "-t", "%1", "--enter", "--timeout", "1", "touch theirs"]);
    assert!(code == 3 && why.contains("new-window -dP opens a window to work in"), "{code}: {why}");
    assert_eq!(why.lines().count(), 2, "{why}");
    let (code, why) = zsh(&["send-keys", "-t", "%1", "Enter"]);
    assert!(
        code == 3 && why.contains("%1: somebody has begun a line there, and this Enter would send it"),
        "{code}: {why}"
    );
    let (_, other) = zsh(&["new-window", "-dP", "-t", "a", "-F", "#{pane_id}"]);
    assert_eq!(zsh(&["type", "-t", &other, "--enter", "touch theirs"]), (0, "ended 0".into()));
    assert!(home.folder.join("theirs").exists());
    hand.types("ne\r");
    home.see("%1", "\nmine\n");
}

/// An agent that reads each key. At the first letter of what it's told it asks for a permission, as one does that was at
/// work when the message came. It notes an Enter that it gets while it asks.
const ASKS_AT_ONCE: &str = r#"
say() { printf '\033]7501;%s\a' "$1"; }
key() { dd bs=1 count=1 2>/dev/null | od -An -tx1 | tr -d ' \n'; }
stty -icanon -echo min 1 time 0
say 'state=idle:app=agent'
first=$(key)
say 'state=blocked:kind=permission:msg=cm0gLXJmIGJ1aWxk'
echo "it asks" >> log
while :; do
  byte=$(key)
  [ "$byte" = 0d ] || [ "$byte" = 0a ] && { echo "an Enter answered" >> log; break; }
done
say 'state=working'
sleep 120
"#;

/// The Enter of a message waits until the agent has read the text. A question that came meanwhile isn't answered by it.
#[test]
fn the_enter_of_a_message_answers_no_question_that_came_after_its_text() {
    let home = Home::with_one_that_asks("held-asks");
    home.gets_no_enter_for_its_question("%1");
}

/// The shell beside another has a server of its own, and holds the Enter the same for whoever writes to it by its place
/// in the window.
#[test]
fn nor_does_it_in_a_shell_beside_another() {
    let home = Home::with_one_that_asks("held-asks-beside");
    assert_eq!(home.with_zsh(&["split-window", "-dP", "-F", "#{pane_id}", "-t", "%1"]), (0, "%2".into()));
    let (_, shells) = home.with_zsh(&["list-panes", "-t", "%1", "-F", "#{session_name}:#{window_index}.#{pane_index}"]);
    let place = shells.lines().nth(1).unwrap();
    assert!(place.ends_with(":1.2"), "{shells}");
    home.gets_no_enter_for_its_question(place);
    assert_eq!(home.with_zsh(&["type", "-t", "%1", "--enter", "touch beside"]), (0, "ended 0".into()));
    assert!(home.folder.join("beside").exists(), "the shell that shares the window takes its line");
}

impl Home {
    fn with_one_that_asks(name: &str) -> Self {
        let home = Self::new(name);
        fs::write(home.folder.join(".zshrc"), "PS1='%% '\nunset HISTFILE\n").unwrap();
        fs::write(home.folder.join("asks"), ASKS_AT_ONCE).unwrap();
        assert_eq!(home.with_zsh(&["new", "-dP", "-F", "#{pane_id}"]), (0, "%1".into()));
        home
    }

    fn gets_no_enter_for_its_question(&self, target: &str) {
        let there = ["type", "-t", target, "--timeout", "20", "--enter"];
        assert_eq!(self.with_zsh(&[there.as_slice(), &["sh asks"]].concat()), (0, "idle".into()));
        let (code, said) = self.with_zsh(&[there.as_slice(), &["--no-wait", "hello"]].concat());
        assert!(code == 1 && said.contains("with no Enter"), "{code}: {said}");
        thread::sleep(Duration::from_secs(2));
        assert_eq!(self.file("log"), "it asks\n", "no Enter came");
        // Whoever saw the question may still answer it.
        assert_eq!(self.with_zsh(&[there.as_slice(), &["--no-wait", "--anyway", ""]].concat()).0, 0);
        self.until("the answer", || self.file("log").contains("an Enter answered"));
    }
}
