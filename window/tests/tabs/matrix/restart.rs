//! A machine that restarts, with a tab on it. Its user didn't leave, so the tab waits. Once the machine is back it has the same window, asleep
//! as any other after a restart, and an Enter begins a shell in the same folder.

use super::*;

/// How the machine goes down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fall {
    /// All at once, as with no power.
    Dead,
    /// The shells are told first, and zsh then says that it ended well. The servers are next.
    Told,
}

fn docker(words: &[&str], then: &[&str]) {
    let again = env::var("SOFYA_TEST_AGAIN").unwrap();
    let done = sofya_kernel::output(Command::new("docker").args(words).arg(again).args(then)).unwrap();
    assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stderr));
}

fn turn_off(how: Fall) {
    if how == Fall::Told {
        let ends = "for one in $(pgrep -x sofya-server); do pkill -HUP -P $one; done; sleep 1; pkill -x sofya-server; sleep 0.5";
        docker(&["exec"], &["sh", "-c", ends]);
    }
    docker(&["stop", "-t", "0"], &[]);
}

fn turn_on() {
    docker(&["start"], &[]);
    until("it lets somebody in", || on("again", "echo in") == "in", String::new);
}

/// From here by `--host`, from here by an ssh, and by an ssh in a tab of a second machine, which stays up.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_tab_waits_for_a_machine_that_restarts_however_it_came_there() {
    for (how, way) in [(Fall::Told, "host"), (Fall::Told, "ssh"), (Fall::Told, "through"), (Fall::Dead, "through")] {
        clear("again");
        let (mut app, _way) = open("m-again");
        if way == "through" {
            app.go(false, "bash", "bash");
            until("the second", || app.names().contains(&"home@1".into()), || format!("{:?}", app.names()));
            app.heard("bash", "true");
        }
        app.go(way != "host", "again", "again");
        let slot = if way == "through" { 2 } else { 1 };
        until("a tab there", || app.shown() == Some(far(slot, 1)), || format!("{:?}", app.names()));
        app.heard("again", "true");
        app.say("text cd /usr/lib");
        assert_eq!(app.heard("again", "pwd"), "/usr/lib");
        let tabs = app.names();
        thread::sleep(Duration::from_millis(1500)); // the folder is written down once a second

        turn_off(how);
        thread::sleep(Duration::from_secs(5)); // more than a shell that ended has to leave the list
        assert_eq!((app.names(), app.shown()), (tabs.clone(), Some(far(slot, 1))), "{how:?}, {way}: it waits");
        turn_on();
        assert_eq!(there("again"), (vec!["home".into()], 1), "{how:?}, {way}");
        assert_eq!(app.heard("again", "echo $SOFYA_PANE $PWD"), "%1 /usr/lib", "{how:?}, {way}");
        assert_eq!(app.names(), tabs, "{how:?}, {way}: the same tab");
    }
}
