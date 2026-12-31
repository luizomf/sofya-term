//! What is meant for an agent goes to an agent or nowhere. The shell that one leaves behind would run it.

use rustix::process::{Pid, Signal, kill_process};

use super::*;

/// Report as an agent does, and say which process they are. One reads nothing, and the other all.
const DEAF: &str = r"stty raw -echo; printf '\033]7501;state=idle:app=agent\a'; echo $$ > process; exec sleep 60";
const READS: &str =
    r"stty raw -echo; printf '\033]7501;state=idle:app=agent\a'; echo $$ > process; exec cat > /dev/null";

fn tell(text: &str) -> Request {
    Request::Tell(Box::new(Typing { awaited: false, ..line_of(text) }))
}

fn kill_the_agent(home: &Home) {
    let end = Instant::now() + PATIENCE;
    let process = || fs::read_to_string(home.folder.join("process")).ok()?.trim().parse().ok();
    let agent = loop {
        if let Some(agent) = process().and_then(Pid::from_raw) {
            break agent;
        }
        assert!(Instant::now() < end, "it never began");
        thread::sleep(Duration::from_millis(10));
    };
    thread::sleep(Duration::from_millis(200)); // until it's the last program of the script
    kill_process(agent, Signal::KILL).unwrap();
}

fn begin(home: &Home, pane: u32, script: &str) -> Talk {
    fs::write(home.folder.join("agent"), script).unwrap();
    let mut talk = home.talk(pane);
    assert!(matches!(talk.write(Typing { awaited: false, ..line_of("/bin/sh agent") }), Reply::Typed(_)));
    talk.ask(&Request::Follow);
    talk.details("an agent", |details| details.activity == Activity::Stopped(Stop::Idle));
    talk
}

fn wait_for_the_shell(home: &Home, pane: u32) {
    let mut talk = home.talk(pane);
    talk.ask(&Request::Follow);
    talk.details("a shell again", |details| {
        matches!(details.activity, Activity::Untold | Activity::Stopped(Stop::Ended(4)))
    });
    home.talk(pane).write(Typing { awaited: false, ..line_of("touch left") });
    let end = Instant::now() + PATIENCE;
    while !home.folder.join("left").exists() {
        assert!(Instant::now() < end, "the shell never came back");
        thread::sleep(Duration::from_millis(10));
    }
    thread::sleep(Duration::from_millis(200)); // until its prompt is there, which this one doesn't tell
}

/// The second shell doesn't mark its commands, so only the kernel says that the agent is gone. The third is inside
/// another.
#[test]
fn a_shell_never_gets_what_an_agent_was_told() {
    for (name, shell, inside) in
        [("tell", "/bin/zsh", ""), ("tell-sh", "/bin/sh", ""), ("tell-in", "/bin/sh", "/bin/sh")]
    {
        let home = Home::new(name);
        let pane = home.open_in(shell, &[], &[]);
        if !inside.is_empty() {
            home.talk(pane).write(Typing { awaited: false, ..line_of(inside) });
        }
        let mut talk = home.talk(pane);
        talk.ask(&tell("touch ran"));
        assert!(matches!(talk.hear(), Reply::Failed(why) if why.contains("--shell")), "{name}: there was none yet");
        begin(&home, pane, AGENT);
        talk.ask(&tell("one"));
        assert!(matches!(talk.hear(), Reply::Typed(_)), "{name}");
        home.wait_to_see(pane, "answer to one");
        talk.write(Typing { awaited: false, ..line_of("quit") });
        // Until the shell reads again, or the next line would lie there unread, which the deaf one leaves so.
        wait_for_the_shell(&home, pane);
        begin(&home, pane, DEAF);
        kill_the_agent(&home);
        let end = Instant::now() + PATIENCE;
        // Until the shell has its place, the dead one may still seem to be there, and nobody runs a thing.
        loop {
            talk.ask(&tell("touch ran"));
            match talk.hear() {
                Reply::Failed(why) if why.contains("--shell") => break,
                other => assert!(Instant::now() < end, "{name}: {other:?}"),
            }
        }
        // The shell may have read a first letter before the server took the rest away.
        talk.write(Typing { awaited: false, ..line_of(": ; touch over") });
        while !home.folder.join("over").exists() {
            let screen = || home.talk(pane).capture(Part::Rows([None, None]));
            assert!(Instant::now() < end, "{name}: the shell is not itself again: {}", screen());
            thread::sleep(Duration::from_millis(10));
        }
        assert!(!home.folder.join("ran").exists(), "{name}");
    }
}

/// It hangs, and somebody ends it a while later. Whoever told it something may have given up by then.
#[test]
fn a_deaf_agent_gets_no_enter_and_its_shell_nothing_at_all() {
    let home = Home::new("tell-deaf");
    let pane = home.open(&[]);
    begin(&home, pane, DEAF);
    let mut talk = home.talk(pane);
    talk.ask(&tell("touch ran"));
    thread::sleep(Duration::from_millis(1500));
    drop(talk);
    kill_the_agent(&home);
    assert_eq!(home.talk(pane).give("touch over"), Stop::Ended(0));
    assert!(home.folder.join("over").exists() && !home.folder.join("ran").exists());
    // Somebody's keys don't wait behind that.
    fs::remove_file(home.folder.join("process")).unwrap();
    begin(&home, pane, DEAF);
    let mut talk = home.talk(pane);
    talk.ask(&tell("touch ran"));
    thread::sleep(Duration::from_millis(1500));
    let mut keys = home.talk(pane);
    let steps = vec![Step::Key(enter())];
    keys.ask(&Request::Type(Box::new(Typing { steps, patience: None, anyway: true, awaited: false })));
    assert!(matches!(keys.hear(), Reply::Typed(_)));
    assert!(matches!(talk.hear(), Reply::Failed(why) if why.contains("doesn't read")));
}

/// It dies while the text waits for somebody's line there, or with the text read by nobody and the Enter on its way.
#[test]
fn an_agent_that_dies_while_it_is_told_leaves_nothing_to_its_shell() {
    let home = Home::new("tell-late");
    for has_line in [true, false] {
        let _ = fs::remove_file(home.folder.join("process"));
        let pane = home.open(&[]);
        begin(&home, pane, if has_line { READS } else { DEAF });
        let mut window = home.talk(pane);
        if has_line {
            window.attach(SIZE);
            window.ask(&Request::Text("mine".into()));
            thread::sleep(Duration::from_millis(100));
        }
        let mut talk = home.talk(pane);
        talk.ask(&tell("touch ran"));
        if has_line {
            thread::sleep(Duration::from_millis(300));
        }
        kill_the_agent(&home);
        let said = talk.hear();
        assert!(matches!(said, Reply::Failed(_)), "{has_line}: {said:?}");
        assert_eq!(home.talk(pane).give("touch over"), Stop::Ended(0), "{has_line}");
        assert!(home.folder.join("over").exists() && !home.folder.join("ran").exists(), "{has_line}");
        assert!(!home.folder.join("rantouch").exists(), "{has_line}: nor was it left on the line");
    }
}

/// As for an editor. Somebody may be waiting for that agent, and a message for it isn't for that shell.
#[test]
fn an_agent_that_starts_a_shell_in_front_is_still_there() {
    let home = Home::new("tell-inner");
    let pane = home.open_in("/bin/sh", &[], &[]);
    // With `set -m` it has a group of its own, but the report has to be read before that one is in front.
    fs::write(home.folder.join("inner"), "echo more; sleep 1; touch said; read -r line; echo $line > got").unwrap();
    begin(&home, pane, r"printf '\033]7501;state=idle:app=agent\a'; sleep 1; set -m; /bin/sh inner; sleep 60");
    let end = Instant::now() + PATIENCE;
    while !home.folder.join("said").exists() {
        assert!(Instant::now() < end, "it never began");
        thread::sleep(Duration::from_millis(10));
    }
    let mut talk = home.talk(pane);
    talk.ask(&tell("touch ran"));
    let said = talk.hear();
    assert!(matches!(said, Reply::Failed(_)), "{said:?}");
    talk.ask(&Request::Follow);
    talk.details("the agent", |details| details.activity == Activity::Stopped(Stop::Idle));
    assert!(!home.folder.join("got").exists());
}

/// It takes more than the 10 seconds after which an agent that reads nothing counts as one that hangs.
#[test]
fn an_agent_that_reads_slowly_gets_all_of_its_message() {
    let home = Home::new("tell-slow");
    let pane = home.open(&[]);
    let script = r"stty raw -echo; printf '\033]7501;state=idle:app=agent\a'
while dd bs=64 count=1 2>/dev/null >> got; do sleep 0.1; done";
    begin(&home, pane, script);
    let mut talk = home.talk(pane);
    let text = format!("{}\nand the end", "a long brief ".repeat(600));
    talk.ask(&tell(&text));
    assert!(matches!(talk.hear(), Reply::Typed(_)));
    let end = Instant::now() + PATIENCE;
    let got = || fs::read_to_string(home.folder.join("got")).unwrap();
    while !got().ends_with("and the end\r") {
        assert!(Instant::now() < end, "{} of {}", got().len(), text.len());
        thread::sleep(Duration::from_millis(50));
    }
    assert_eq!(got().len(), text.len() + 1);
}

/// Such a shell reads whatever lies there as soon as it's in front, before anybody could take that away. And once an
/// agent has read nothing for long, nothing lies there any more.
#[test]
fn what_a_dead_agent_never_read_is_on_no_line_of_a_shell_that_marks_nothing() {
    for (name, shell, inside) in [("tell-line", "/bin/sh", ""), ("tell-line-in", "/bin/zsh", "/bin/sh")] {
        let home = Home::new(name);
        let pane = home.open_in(shell, &[], &[]);
        if !inside.is_empty() {
            home.talk(pane).write(Typing { awaited: false, ..line_of(inside) });
        }
        for hangs_for_long in [false, true] {
            let _ = fs::remove_file(home.folder.join("process"));
            begin(&home, pane, DEAF);
            let mut talk = home.talk(pane);
            talk.ask(&tell("touch ran\ntouch ran; "));
            if hangs_for_long {
                let said = talk.hear();
                assert!(matches!(&said, Reply::Failed(why) if why.contains("doesn't read")), "{name}: {said:?}");
            } else {
                thread::sleep(Duration::from_millis(1500));
            }
            kill_the_agent(&home);
            thread::sleep(Duration::from_millis(500)); // nobody types, so only the server can see to it
            let over = home.folder.join("over");
            home.talk(pane).write(Typing { awaited: false, ..line_of("touch over") });
            let end = Instant::now() + PATIENCE;
            while !over.exists() {
                let screen = || home.talk(pane).capture(Part::Rows([None, None]));
                assert!(Instant::now() < end, "{name}, {hangs_for_long}: {}", screen());
                thread::sleep(Duration::from_millis(10));
            }
            assert!(!home.folder.join("ran").exists(), "{name}, {hangs_for_long}: it was left on the line");
            fs::remove_file(over).unwrap();
        }
    }
}

/// Its Enter may come from somebody else, or later.
#[test]
fn a_message_with_no_enter_is_on_no_line_either() {
    for (name, shell) in [("tell-bare", "/bin/zsh"), ("tell-bare-sh", "/bin/sh")] {
        let home = Home::new(name);
        let pane = home.open_in(shell, &[], &[]);
        for wait in [300, 2000] {
            let _ = fs::remove_file(home.folder.join("process"));
            begin(&home, pane, DEAF);
            let mut talk = home.talk(pane);
            let steps = vec![Step::Paste("touch ran; ".into())];
            talk.ask(&Request::Tell(Box::new(Typing { steps, patience: None, anyway: false, awaited: false })));
            thread::sleep(Duration::from_millis(wait));
            kill_the_agent(&home);
            thread::sleep(Duration::from_millis(500));
            home.talk(pane).write(Typing { awaited: false, ..line_of("touch over") });
            let over = home.folder.join("over");
            let end = Instant::now() + PATIENCE;
            while !over.exists() {
                assert!(Instant::now() < end, "{name}, {wait}");
                thread::sleep(Duration::from_millis(10));
            }
            assert!(!home.folder.join("ran").exists(), "{name}, {wait}: it was left on the line");
            fs::remove_file(over).unwrap();
        }
    }
}
