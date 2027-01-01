//! The end of a shell that its user asked for, and of one whose machine goes down.

use rustix::process::{Pid, Signal, kill_process};

use super::*;

fn end(process: u32, signal: Signal) {
    kill_process(Pid::from_raw(process.try_into().unwrap()).unwrap(), signal).unwrap();
}

impl Home {
    fn is_in_sight_after(&self, talk: &mut Talk) -> bool {
        while talk.next().is_some() {}
        !self.list.read().unwrap().is_empty()
    }

    /// Ends the shell and then the server, as a machine does that goes down. Meanwhile the pane is in the list, and its
    /// windows hear nothing, or they would connect again and be sent away without end.
    fn goes_down(&self, pane: u32, talk: &mut Talk) {
        let server = self.list.process(pane).unwrap().unwrap();
        end(sofya_kernel::child(server).unwrap().unwrap(), Signal::HUP);
        self.stays(pane, server, talk);
    }

    fn stays(&self, pane: u32, server: u32, talk: &mut Talk) {
        let until = Instant::now() + PATIENCE;
        while sofya_kernel::child(server).unwrap().is_some() {
            assert!(Instant::now() < until, "its shell is still there");
            thread::sleep(Duration::from_millis(5));
        }
        let still = Duration::from_millis(700); // the server has 3 seconds
        // A Mac refuses it on a connection that has ended.
        assert!(talk.stream.set_read_timeout(Some(still)).is_ok(), "it was sent away at once");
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

/// zsh gives the code of success when it's told to hang up. A tab on another machine, which follows the list, would
/// close. A `reboot` that somebody typed gives the prompt back before that.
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

/// A `sudo reboot` on a fast machine never gives the prompt back.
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
    thread::sleep(Duration::from_millis(300)); // less than a key has to end it
    home.goes_down(pane, &mut talk);
}

/// zsh takes the terminal back from what it ran, and may have more to do before it ends.
#[test]
fn so_does_one_whose_shell_is_in_front_again_as_it_ends() {
    let home = Home::new("last");
    let slow = "PS1='%% '\nunset HISTFILE\nzmodload zsh/zselect\nzshexit() { zselect -t 60 }\n";
    fs::write(home.folder.join(".zshrc"), slow).unwrap();
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    talk.attach(SIZE);
    home.talk(pane).give("true");
    home.talk(pane).see_prompt();
    talk.ask(&Request::Text("/bin/sh -c 'echo down; sleep 100'\r".into()));
    home.wait_to_see(pane, "\ndown");
    thread::sleep(Duration::from_millis(300)); // the server looks now and then who is in front
    home.goes_down(pane, &mut talk);
}

/// Somebody presses Enter again since nothing happens, and the server is too busy to have seen the end of the shell.
fn a_key_comes_after_the_end(name: &str, runs: bool) {
    let home = Home::new(name);
    // It takes the terminal back, as some do anyway, so it's in front while the kernel clears it away.
    let slow = "PS1='%% '\nunset HISTFILE\nzmodload zsh/zselect\nzshexit() { zselect -t 10 }\n";
    fs::write(home.folder.join(".zshrc"), slow).unwrap();
    let pane = home.open(&[]);
    let mut talk = home.talk(pane);
    talk.attach(SIZE);
    home.talk(pane).give("true");
    home.talk(pane).see_prompt();
    if runs {
        talk.ask(&Request::Text("/bin/sh -c 'echo down; sleep 100'\r".into()));
        home.wait_to_see(pane, "\ndown");
        thread::sleep(Duration::from_millis(300)); // as above
    } else {
        thread::sleep(Duration::from_millis(2500)); // the last key that it read was a while ago
    }
    let server = home.list.process(pane).unwrap().unwrap();
    let shell = sofya_kernel::child(server).unwrap().unwrap();
    end(server, Signal::STOP);
    end(shell, Signal::HUP);
    let until = Instant::now() + PATIENCE;
    while sofya_kernel::program(shell).is_some() {
        assert!(Instant::now() < until, "the shell is still there");
        thread::sleep(Duration::from_millis(5));
    }
    talk.ask(&Request::Key(enter()));
    end(server, Signal::CONT);
    home.stays(pane, server, &mut talk);
}

#[test]
fn a_key_that_comes_after_the_end_of_a_shell_has_not_ended_it() {
    a_key_comes_after_the_end("after", true);
}

#[test]
fn nor_has_it_ended_one_that_only_waited_at_its_prompt() {
    a_key_comes_after_the_end("after-prompt", false);
}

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
