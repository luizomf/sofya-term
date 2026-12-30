//! The end of a shell that its user asked for, and that of one whose machine goes down.

use rustix::process::{Pid, Signal, kill_process};

use super::*;

fn end(process: u32, signal: Signal) {
    kill_process(Pid::from_raw(process.try_into().unwrap()).unwrap(), signal).unwrap();
}

impl Home {
    /// Whether the list still has it once its windows heard that it's over.
    fn is_in_sight_after(&self, talk: &mut Talk) -> bool {
        while talk.next().is_some() {}
        !self.list.read().unwrap().is_empty()
    }

    /// Its machine goes down: the shell is told first, and then the server. Meanwhile it's in the list, and whoever has a window with it hears
    /// nothing: they would come back at once, and be sent away again, for as long as that lasts.
    fn goes_down(&self, pane: u32, talk: &mut Talk) {
        let server = self.list.process(pane).unwrap().unwrap();
        end(sofya_kernel::child(server).unwrap().unwrap(), Signal::HUP);
        let until = Instant::now() + PATIENCE;
        while sofya_kernel::child(server).unwrap().is_some() {
            assert!(Instant::now() < until, "its shell is still there");
            thread::sleep(Duration::from_millis(5));
        }
        let still = Duration::from_millis(700); // of the 3 seconds that the server has
        talk.stream.set_read_timeout(Some(still)).unwrap();
        let since = Instant::now();
        while talk.inbox.fill(&mut talk.stream).is_ok_and(|is_there| {
            assert!(is_there, "it was sent away after {:?}", since.elapsed());
            since.elapsed() < still
        }) {}
        assert_eq!(self.list.read().unwrap().len(), 1, "in sight");
        end(server, Signal::TERM);
        while self.list.process(pane).unwrap().is_some() {
            assert!(Instant::now() < until, "its server is still there");
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(self.list.read().unwrap().len(), 1, "asleep");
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
    home.goes_down(pane, &mut talk);
}

/// As after a `sudo reboot` that never comes back, on a machine that is fast.
#[test]
fn so_does_one_whose_machine_goes_down_by_what_was_just_typed_there() {
    let home = Home::new("reboots");
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    talk.attach(SIZE);
    home.talk(pane).give("true");
    home.talk(pane).see_prompt();
    talk.ask(&Request::Text("/bin/sh -c 'echo down; sleep 100'\r".into()));
    home.wait_to_see(pane, "\ndown");
    thread::sleep(Duration::from_millis(300)); // less than what a key has to end it
    home.goes_down(pane, &mut talk);
}

/// By what its user typed a while ago, or on a machine that is slow. It's only later.
#[test]
fn a_shell_that_ends_long_after_the_last_key_leaves_the_list_too() {
    let home = Home::new("later");
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    talk.attach(SIZE);
    home.talk(pane).give("true");
    home.talk(pane).see_prompt();
    talk.ask(&Request::Text("sleep 2.5; exit\r".into()));
    assert!(!home.is_in_sight_after(&mut talk));
    assert!(!home.list.has(pane).unwrap() && home.list.process(pane).unwrap().is_none(), "nor is its server there");
}

#[test]
fn a_shell_that_its_user_ends_is_gone_at_once() {
    let control_d = Key { code: "KeyD".into(), ctrl: true, plain: Some('d'), ..enter() };
    for keys in [Request::Text("exit\r".into()), Request::Text("\u{4}".into()), Request::Key(control_d)] {
        let home = Home::new("exits");
        let pane = home.open(&[]);
        let mut talk = home.talk(pane);
        talk.attach(SIZE);
        home.talk(pane).give("true");
        home.talk(pane).see_prompt();
        talk.ask(&keys);
        assert!(!home.is_in_sight_after(&mut talk), "{keys:?}");
    }
}
