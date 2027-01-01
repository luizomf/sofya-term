//! Windows with several shells on another machine, each with a stream of its own in the connection.

use super::{
    restart::{Fall, turn_off, turn_on},
    *,
};

/// More than the ten streams that an sshd lets through one connection, if its settings don't say otherwise.
const MANY: u32 = 12;

/// Has these show together there, in columns of four. With none, each is a window of its own again.
fn join(panes: &[u32]) {
    let two = |how: &str, share: f64, first: String, second: String| {
        format!(r#"{{"{how}":{share},"first":{first},"second":{second}}}"#)
    };
    let all = |how: &str, shapes: Vec<String>| {
        let mut shapes = shapes.into_iter().rev();
        let last = shapes.next().unwrap();
        (2..).zip(shapes).fold(last, |rest, (count, shape)| two(how, 1.0 / f64::from(count), shape, rest))
    };
    let column = |panes: &[u32]| all("down", panes.iter().map(ToString::to_string).collect());
    let windows = if panes.is_empty() {
        String::new()
    } else {
        format!(r#"{{"shape":{}}}"#, all("across", panes.chunks(4).map(column).collect()))
    };
    let folder = ".local/state/sofya/panes";
    on("bash", &format!("echo '{{\"windows\":[{windows}]}}' > {folder}/new; mv {folder}/new {folder}/splits"));
}

fn relays() -> usize {
    running("bash", "[s]ofya relay %")
}

#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn more_shells_than_a_connection_has_room_for_show_together_and_come_back_after_a_cut() {
    let (mut app, way) = open("m-many");
    on("bash", "sofya new -d -s many; for one in $(seq 2 12); do sofya new-window -d -t many; done");
    let panes: Vec<_> = (1..=MANY).collect();
    join(&panes);
    let began = Instant::now();
    app.go(false, "bash", "bash");
    until("all of them show", || relays() == panes.len(), || format!("{}\n{}", relays(), app.shows()));
    println!("{MANY} shells there after {:.1?}", began.elapsed());
    let first = app.heard("bash", "echo $SOFYA_PANE $$");
    let columns = |app: &mut App| app.heard("bash", "stty size < /dev/tty | cut -d ' ' -f 2");
    let columns = |app: &mut App| columns(app).parse::<u32>().unwrap();
    let narrow = columns(&mut app);
    thread::sleep(Duration::from_secs(3));
    assert_eq!(relays(), panes.len(), "and they stay");

    way.cut(Cut::Closed);
    until("the machine knows", || relays() == 0, || relays().to_string());
    way.mend();
    let mended = Instant::now();
    until("they all come back", || relays() == panes.len(), || format!("{}\n{}", relays(), app.shows()));
    println!("{MANY} shells back after {:.1?}", mended.elapsed());
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE $$"), first, "with the same keyboard");

    // Meanwhile somebody there takes them apart.
    way.cut(Cut::Closed);
    until("the machine knows", || relays() == 0, || relays().to_string());
    join(&[]);
    way.mend();
    assert_eq!(app.heard("bash", "echo $SOFYA_PANE $$"), first, "the one that had the keyboard");
    assert!(columns(&mut app) > 2 * narrow, "which has all the room");
}

/// The app quits, and another one finds the shells of the tab as they were. Then the machine restarts.
#[test]
#[ignore = "only a real ssh has a link: just test-far"]
fn a_split_tab_is_as_it_was_after_the_app_and_then_the_machine_began_again() {
    clear("again");
    let (mut app, _way) = open("m-split-again");
    app.go(false, "again", "again");
    until("a tab there", || app.shown() == Some(far(1, 1)), || format!("{:?}", app.names()));
    app.heard("again", "true");
    app.say("text cd /usr/lib");
    assert_eq!(app.heard("again", "pwd"), "/usr/lib");
    app.press("2 d", "command");
    until("another beside it", || app.shown() == Some(far(1, 2)), || format!("{:?}", app.names()));
    let second = app.heard("again", "echo $SOFYA_PANE $PWD $$");
    assert!(second.starts_with("%2 /usr/lib "), "{second}");
    app.say("text cd /usr/bin");
    let columns = |app: &mut App| app.heard("again", "stty size < /dev/tty");
    let narrow = columns(&mut app);
    let shape = || on("again", "cat .local/state/sofya/panes/splits");
    let (tabs, split) = (app.names(), shape());
    assert!(split.contains("across"), "{split}");

    app.quit();
    app.process = App::start(&app.folder);
    until("the same tabs", || app.names() == tabs, || format!("{:?}", app.names()));
    until("and the same in front", || app.shown() == Some(far(1, 2)), || format!("{:?}", app.shown()));
    assert_eq!(app.heard("again", "echo $SOFYA_PANE /usr/lib $$"), second, "the same shell");
    assert_eq!((columns(&mut app), shape()), (narrow.clone(), split.clone()));
    app.press("123 \u{f702}", "option+command");
    assert_eq!(app.heard("again", "echo $SOFYA_PANE $PWD"), "%1 /usr/lib", "and the other is beside it");
    app.press("124 \u{f703}", "option+command");
    thread::sleep(Duration::from_millis(1500)); // the folder is saved once a second

    turn_off(Fall::Dead);
    thread::sleep(Duration::from_secs(5)); // longer than a shell that ended takes to leave the list
    assert_eq!((app.names(), app.shown()), (tabs.clone(), Some(far(1, 2))), "it waits");
    turn_on();
    assert_eq!(app.heard("again", "echo $SOFYA_PANE $PWD"), "%2 /usr/bin", "another shell in its place");
    app.press("123 \u{f702}", "option+command");
    assert_eq!(app.heard("again", "echo $SOFYA_PANE $PWD"), "%1 /usr/lib");
    assert_eq!((columns(&mut app), shape(), app.names()), (narrow, split, tabs), "side by side as before");
}
