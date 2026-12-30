//! The end of a shell that its user asked for, and that of one whose machine goes down.

use rustix::process::{Pid, Signal, kill_process};

use super::*;

impl Home {
    /// Whether the list still has it once its windows heard that it's over.
    fn is_in_sight_after(&self, talk: &mut Talk) -> bool {
        while talk.next().is_some() {}
        !self.list.read().unwrap().is_empty()
    }
}

/// A zsh says that it ended well when it's told to hang up. Who follows the list from another machine doesn't take it for gone, or a tab
/// there would close. As after a `reboot` that somebody has just typed in it, which gives the prompt back.
#[test]
fn a_shell_that_is_told_to_end_at_its_prompt_stays_in_sight_and_then_sleeps() {
    let home = Home::new("downs");
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    talk.attach(SIZE);
    assert_eq!(home.talk(pane).give("true"), Stop::Ended(0));
    home.talk(pane).see_prompt();
    let server = home.list.process(pane).unwrap().unwrap();
    let end = |process: u32, signal| kill_process(Pid::from_raw(process.try_into().unwrap()).unwrap(), signal).unwrap();
    end(sofya_kernel::child(server).unwrap().unwrap(), Signal::HUP);
    assert!(home.is_in_sight_after(&mut talk));
    end(server, Signal::TERM);
    let until = Instant::now() + PATIENCE;
    while home.list.process(pane).unwrap().is_some() {
        assert!(Instant::now() < until, "its server is still there");
        thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(home.list.read().unwrap().len(), 1, "asleep");
}

#[test]
fn a_shell_that_its_user_ends_is_gone_at_once() {
    for keys in ["exit\r", "\u{4}"] {
        let home = Home::new("exits");
        let pane = home.open(&[]);
        let mut talk = home.talk(pane);
        talk.attach(SIZE);
        home.talk(pane).give("true");
        home.talk(pane).see_prompt();
        talk.ask(&Request::Text(keys.into()));
        assert!(!home.is_in_sight_after(&mut talk), "{keys:?}");
    }
}
